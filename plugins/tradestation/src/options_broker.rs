//! `TsOptionsBroker` -- [`ExecutionOps`] over TradeStation WebAPI v3 for
//! MULTI-LEG index options.
//!
//! # Relationship to [`crate::futures_broker`]
//!
//! A sibling, not a subclass, and deliberately so. The two adapters share
//! every decode helper in [`crate::orders`] -- status normalisation, leg
//! extraction, position parsing, the read-back resolver -- and share nothing
//! else: a generic core would couple two live money paths, so a change to one
//! adapter's request shape or timing could silently move the other. The
//! structural similarity between the two files is the price of that.
//!
//! # What is measured here, and what is inherited
//!
//! Everything specific to placing a SPREAD was measured against the real
//! endpoint:
//!
//! | Property | Where it is enforced |
//! |---|---|
//! | every leg in `Legs[]`, no top-level `Symbol`/`Quantity`/`TradeAction` -- the other reading SILENTLY DROPS a leg | [`crate::orders::TsMultiLegOrderRequest`], which cannot express the dropping shape |
//! | a net CREDIT is a NEGATIVE `LimitPrice`, and the venue never checks | [`crate::orders::net_limit_price`] |
//! | a refused order is HTTP 200 with `Orders[0].Error` (or, documented, an `Errors[]` member), carrying a real `OrderID` | [`crate::orders::placement_rejection`], consulted before any id is trusted |
//! | `REJ` is terminal and is its own state | [`crate::orders::STATUS_TABLE`] |
//! | no ECHOED ref exists on v3 (`OrderConfirmID` is honoured as a DEDUPE key but never echoed) | [`ExecutionOps::expected_ref`] returns `None`; see the next section |
//!
//! What is INHERITED from the futures adapter -- same helper, and in the last
//! two rows a severity decision re-argued from options evidence rather than
//! copied:
//!
//! | Property | Where it is enforced |
//! |---|---|
//! | the 730-day `historicalorders` lookback cap | [`clamp_since_to_vendor_cap`], shared |
//! | `NextToken` cursor-following on both order reads | [`crate::orders::collect_pages`], shared; armed by [`crate::orders::ORDER_PAGE_SIZE`] |
//! | a terminal PARTIAL fill is refused on the placement path and REPORTED on the reconcile path | [`crate::orders::fill_completeness`] + [`crate::orders::SnapshotPurpose`], shared |
//! | a MISMATCHED `Route` echo is fatal, with the acked id preserved in the error | `TsOptionsBroker::check_route_echo` |
//! | an ABSENT `Route` echo is a warning | `TsOptionsBroker::check_route_echo` -- the futures justification ("no futures route to be misrouted to") is FALSE for options, where 20 of the venue's 36 routes accept `INDEXOPTION`; the same disposition is reached on three grounds of its own (two measured, one a cost argument), stated there |
//!
//! # `OrderConfirmID`: honoured as a dedupe key; one POST per place
//!
//! Measured on `sim-api`: the same body placed twice under one
//! `OrderConfirmID` is REFUSED the second time -- `RejectReason: "duplicate
//! order [100000034]"`, naming the original `OrderID` -- while two DISTINCT ids
//! land both. The field is honoured but **not echoed**.
//!
//! **`place_submit` sends the placement `POST` exactly once.** A transport
//! failure after the request left is an uncertain placement, read back by
//! attributes ([`TsOptionsBroker::readback_after_uncertain_placement`]); nothing
//! re-sends it. The dedupe is measured on SIM with this options body only, not
//! on the live host or for a futures body, so no resend relies on it.
//!
//! The value is never echoed on any `/orders` row, so
//! [`ExecutionOps::expected_ref`] has nothing to compare against and stays
//! `None`; the attribute read-back is the recovery path for every uncertain
//! outcome that is NOT a duplicate refusal.
//!
//! # Duplicate-refusal ADOPTION, not merely detection
//!
//! A refusal whose rejected-attempt row's `RejectReason` names an original
//! order (`orders::duplicate_order_id`) is not reported as
//! `OrderRejected` outright: [`TsOptionsBroker::place_resolve`] dispatches to
//! [`TsOptionsBroker::resolve_duplicate_refusal`], which locates that
//! ORIGINAL order and returns ITS snapshot -- exactly as if the venue had
//! acked it directly. A refused attempt still leaves its own `REJ` row at the venue, consuming
//! an `OrderID` -- expected, not a leak, and visible to any `ForeignActivity`
//! scan the same way any other terminal row is.
//!
//! # Bounding an OPERATION, not a request
//!
//! [`crate::futures_broker::ORDER_CLIENT_TIMEOUT`] (~10s) bounds ONE HTTP
//! request. It does NOT bound an operation, and specifically not the token mint:
//! `post_json`/`get_json` await `TsClient::token()` first, and a refresh there
//! POSTs on [`crate::auth::TokenStore`]'s own caller-supplied `reqwest::Client`
//! (`TokenStore::refresh` in `auth.rs` sends on `self.http`, the caller-supplied
//! client), which this module never sees and cannot
//! bound. So EVERY [`ExecutionOps`] method here is additionally wrapped in a
//! total-operation budget -- [`READ_OP_BUDGET`], [`CANCEL_OP_BUDGET`], and, for
//! `place_order`, two [`PLACE_PHASE_BUDGET`]s on two
//! independent clocks. Unbounded, a 15:58 ET stop whose cancel needs a token
//! refresh, against an OAuth endpoint that accepts the connection and never
//! answers, would block stadium's sequential actor with no timeout and no halt,
//! and a 0DTE spread would ride into settlement unmanaged.
//!
//! # The consequence of `expected_ref() == None`
//!
//! Inherited from the futures adapter's analysis, and it binds identically
//! here: with no echoable ref, stadium's ack-time forgery guard never fires
//! and reconcile Phase A can never adopt a lost ack. A placement whose
//! response never arrives therefore cannot be resolved by identity, only by
//! ATTRIBUTE -- see [`TsOptionsBroker::readback_after_uncertain_placement`],
//! which is a QUERY, never a retry. TradeStation has no client-order-id, so a
//! re-POST places a second spread.
//!
//! # The OCC root is a rule
//!
//! Nothing in an option [`OrderKind::Spread`] carries the root, so every leg is
//! spelled under `taji_plugin::vendor::brokerage::intent::occ_root(underlying)`: a standard
//! option's root is its underlying, `SPX` alone trades as `SPXW`, and an
//! adjusted or mini root is refused rather than spelled against a guess.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::{
    AssetCapability, BrokerageError, CapabilityMatrix, ConstraintWord, Exec, ExecutionOps,
    InstrumentPosition, OrderCoverage, OrderIntent, OrderKind, OrderPreview, OrderSnapshot,
    PositionIntentEffect, Tif, TifWord,
};
use taji_plugin::vendor::brokerage::{
    DirectionScope, NativeBracket, ProtectionCapability, ProtectionMatrix, ProtectiveScope,
    RestingProtective, SessionSet, StructureScope, Tri,
    intent::{Instrument, Leg, occ_root},
};

use crate::auth::TokenStore;
use crate::error::TsError;
use crate::futures_broker::{
    CANCEL_OP_BUDGET, ORDER_CLIENT_TIMEOUT, PLACE_PHASE_BUDGET, VENDOR_MAX_LOOKBACK_DAYS,
    clamp_since_to_vendor_cap, historical_since_param, map_err, map_place_err, map_unsent_err,
};
use crate::http::{Env, TsClient};
use crate::orders::{
    self, ReadbackOutcome, TsMultiLegOrderRequest, TsOrder, TsRequestLeg, TsTimeInForce,
};
use crate::ratelimit::RateLimits;

/// Stable broker tag on every stadium `OrderAcked`/`LegFilled` event.
///
/// Never `"sim"`: that is stadium's reserved marker, and returning it silently
/// disables three boot guards (`ExecutionOps::broker_id`'s own doc). Distinct
/// from the futures adapter's tag because they are distinct venues-of-record
/// from stadium's point of view -- one account each, different asset classes,
/// and a journal that mixed them under one name could not tell which adapter
/// wrote a row.
const BROKER_ID: &str = "tradestation_options";

/// Total-operation budget for the read methods (`order_status`, `orders_since`,
/// `positions`). Each is at most two GETs, so 25s is the 20s worst case plus a
/// token mint.
///
/// A SIBLING of [`crate::futures_broker::READ_OP_BUDGET`], not an import of it,
/// for the reason the module doc's "Relationship to `crate::futures_broker`"
/// section gives: the two
/// adapters are scoped to different accounts and different asset classes, and a
/// future change to one adapter's request count must not silently re-time the
/// other. The DERIVATION is what is shared, and it is identical -- this
/// adapter's reads are the same two GETs
/// ([`TsOptionsBroker::fetch_open_and_historical`]) against the same endpoints
/// under the same [`ORDER_CLIENT_TIMEOUT`] client -- so the value is too.
pub const READ_OP_BUDGET: Duration = Duration::from_secs(25);

/// How far back the attribute read-back looks for an order that may have
/// landed. Generous relative to the submit budget so a slow accept is still
/// found, bounded so it cannot sweep in a prior session's spread.
const READBACK_LOOKBACK: jiff::SignedDuration = jiff::SignedDuration::from_mins(10);

/// How many EXTRA times [`TsOptionsBroker::resolve_duplicate_refusal`]
/// re-asks for a refused attempt's or its original's row, which may not be
/// visible yet, and the pause between attempts. GETs, so safe to retry.
const LOCATE_AFTER_PLACE_ATTEMPTS: u32 = 3;
const LOCATE_AFTER_PLACE_DELAY: Duration = Duration::from_millis(300);

/// The pause [`TsOptionsBroker::readback_after_uncertain_placement`] takes
/// before its first query, mirroring
/// [`crate::futures_broker::TsFuturesBroker`]'s. The read-back is the LAST
/// mechanism that can identify an order this adapter cannot name; giving the
/// venue a second of propagation before concluding "zero matches" is cheap
/// against a 4s budget and is the difference between a resolved placement and
/// one left to reconcile.
const READBACK_GRACE: Duration = Duration::from_secs(1);

/// The 730-day clamp's WARN fires once per process: `orders_since` runs on every
/// reconcile tick, and the condition is PERMANENT by construction (callers pass
/// the Unix epoch as a fixed anchor), so a per-tick WARN would drown the log it
/// exists to inform. Every occurrence is still at DEBUG.
static LOOKBACK_CLAMP_WARNED: Once = Once::new();

/// What [`TsOptionsBroker::place_submit`] learned, which is not always "it
/// worked". Resolution is a separate phase on a separate budget.
struct UncertainPlacement {
    /// The legs as SENT -- the read-back matches on these, since there is no
    /// ref to match on.
    legs: Vec<TsRequestLeg>,
    /// The signed net `LimitPrice` as SENT. Carried because the legs alone do
    /// NOT identify a placement: every rung of a limit-price entry walk sends
    /// the same four legs and differs only here. See
    /// [`TsOptionsBroker::matches_placement`].
    limit_price: String,
    t_pre: jiff::Timestamp,
    /// `Some` only when the venue answered with a locatable id AND did not
    /// refuse. `None` covers every other "may have landed" case.
    order_id: Option<String>,
    /// `Some` only when the venue REFUSED this placement at HTTP 2xx
    /// (`orders::placement_rejection`) and the refusal itself carried a
    /// locatable id -- the REJECTED ATTEMPT's own id, never treated as this
    /// crate's live order directly (never both `Some` alongside `order_id`
    /// above). [`TsOptionsBroker::place_resolve`] dispatches to
    /// [`TsOptionsBroker::resolve_duplicate_refusal`] when this is `Some`,
    /// which looks the rejected row up and checks whether its `RejectReason`
    /// names an ORIGINAL order this `OrderConfirmID` already placed.
    refused_order_id: Option<String>,
    /// The raw `"{Error}: {Message}"` refusal text, `Some` iff
    /// `refused_order_id` is. Reused as the final `Err`'s message if the
    /// refusal is not an adoptable duplicate.
    refusal_reason: Option<String>,
    /// The human-readable reason resolution is necessary at all. Carried
    /// through so a resolve-phase [`PLACE_PHASE_BUDGET`] expiry can still say WHY it was
    /// resolving rather than reporting a bare "outcome unknown".
    cause: String,
}

/// How far [`TsOptionsBroker::place_submit`] had got when ITS budget
/// ([`PLACE_PHASE_BUDGET`]) expired -- the same as
/// [`crate::futures_broker`]'s marker of the same name.
///
/// # Why a bare `Elapsed` is not enough
///
/// "The placement POST exceeded its budget" cannot distinguish a token
/// mint that stalled before anything left the process -- **nothing was sent,
/// resend freely** -- from a `POST` the venue has already accepted -- **a
/// spread is live, do NOT resend, TradeStation places a second one**. Those
/// demand opposite responses.
///
/// The variants carry `t_pre` (and the acked id, when there is one) because
/// [`TsOptionsBroker::place_order_with_budgets`]'s timeout arm needs exactly
/// those to synthesize an [`UncertainPlacement`] and RUN the read-back, the
/// compensating control for `expected_ref() == None`, on the one path where it
/// matters most.
#[derive(Debug, Clone, PartialEq)]
enum PlaceProgress {
    /// Nothing has left the process: local validation, request construction, or
    /// the token mint. See [`TsOptionsBroker::place_submit`]'s pre-mint line for
    /// the residual that keeps this from being an absolute guarantee.
    ///
    /// **Honestly UNTESTED, and reachable only one way.** In production this
    /// arm requires a token mint that genuinely SUSPENDS -- a real refresh
    /// against a stalled OAuth endpoint, which is precisely the scenario
    /// [`PLACE_PHASE_BUDGET`] exists for and which no unit test can produce
    /// without a network seam this crate does not have. It is NOT reachable from
    /// a cached token: `tokio::time::timeout` polls its future once before
    /// checking the deadline, and with a warm token that single poll runs
    /// straight through to `reqwest`'s `send()`. The marker therefore errs toward
    /// [`PlaceProgress::PostSent`] -- over-warning rather than under-warning,
    /// which is the only safe direction here, since over-warning costs a
    /// reconciliation nobody needed and under-warning costs a second spread.
    NotSent,
    /// The `POST` was handed to `reqwest` and its outcome is not yet known.
    PostSent { t_pre: jiff::Timestamp },
    /// The venue returned 2xx, did not refuse, and this id was read out of the
    /// body. Reachable within submission's own budget only in the narrow
    /// synchronous window between reading the id and returning.
    Acked {
        t_pre: jiff::Timestamp,
        order_id: String,
    },
}

/// Set the shared progress marker. Never holds the guard across an `await`
/// (`clippy::await_holding_lock`); poison-tolerant because the only writer is
/// this function and it cannot panic while holding.
fn set_progress(progress: &Mutex<PlaceProgress>, value: PlaceProgress) {
    *progress
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// One intent leg as a TradeStation contract symbol, under its own series root.
///
/// [`crate::occ::spell`] behind the order path's refusals, free rather than a method on the
/// broker because the QUOTE planes spell a leg too
/// (`crate::source`).
///
/// # Errors
///
/// [`BrokerageError::Unsupported`] on a root with no OCC series ([`spelled_root`]),
/// [`BrokerageError::OrderRejected`] on any [`crate::occ::OccError`] the spelling refuses.
pub fn leg_symbol(option: &Instrument) -> Result<String, BrokerageError> {
    if let Instrument::Option { root, .. } = option {
        spelled_root(root)?;
    }
    crate::occ::spell(option).map_err(|e| {
        BrokerageError::OrderRejected(format!(
            "could not spell {} for TradeStation: {e}",
            option.id()
        ))
    })
}

/// `Ok` for an option; anything else is not this adapter's.
fn an_option(instrument: &Instrument) -> Result<(), BrokerageError> {
    match instrument {
        Instrument::Option { .. } => Ok(()),
        other => Err(BrokerageError::Unsupported(format!(
            "TsOptionsBroker trades options; {} is not one",
            other.id()
        ))),
    }
}

/// `underlying`'s OCC series root, or a refusal naming it.
fn spelled_root(underlying: &str) -> Result<&str, BrokerageError> {
    occ_root(underlying).ok_or_else(|| {
        BrokerageError::Unsupported(format!(
            "TradeStation order names underlying {underlying:?}, which has no OCC series root (a \
             digit marks an adjusted or mini contract); refusing rather than guessing"
        ))
    })
}

pub struct TsOptionsBroker {
    client: TsClient,
    account: String,
    placed: orders::Placed,
    history: orders::HistoryHeld,
    skip_warned: orders::SkipWarned,
}

impl TsOptionsBroker {
    /// Build the adapter AND the `reqwest::Client` underneath it.
    ///
    /// Takes the credential store and target [`Env`] rather than an assembled
    /// [`TsClient`], for the reason the futures adapter's constructor
    /// documents at length: the order path's safety properties
    /// (`redirect::Policy::none()`, an explicit total timeout) are properties
    /// of the `reqwest::Client`, and `reqwest` exposes no way to read them
    /// back off one. Accepting a caller's client would make the unsafe
    /// composition representable and unverifiable at the same time.
    ///
    /// # Errors
    ///
    /// Only if `reqwest`'s builder itself fails (TLS backend init).
    pub fn new(
        caller: impl Into<String>,
        env: Env,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
        account: impl Into<String>,
    ) -> Result<Self, TsError> {
        let http =
            taji_plugin::vendor::brokerage::http::order_client(ORDER_CLIENT_TIMEOUT).build()?;
        let client = TsClient::with_http_and_env(caller, env, http, tokens, limits);
        Ok(Self {
            client,
            account: account.into(),
            placed: orders::Placed::default(),
            history: orders::HistoryHeld::default(),
            skip_warned: orders::SkipWarned::default(),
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

    fn orders_url(&self) -> String {
        self.client.v3_url("orderexecution/orders")
    }

    /// `DELETE /v3/orderexecution/orders/{id}`. Same provenance caveat the
    /// futures adapter records: an ANALOGY from the prior API generation's
    /// cancellation path plus this crate's own v3 path family, never
    /// vendor-confirmed, and never exercised against a resting multi-leg
    /// order (that needs an open market).
    fn cancel_url(&self, order_id: &str) -> String {
        self.client
            .v3_url(&format!("orderexecution/orders/{order_id}"))
    }

    /// `pageSize` is sent to ARM the `NextToken` truncation guard, not to tune
    /// anything -- see [`crate::orders::ORDER_PAGE_SIZE`].
    fn open_orders_url(&self) -> String {
        format!(
            "{}?pageSize={}",
            self.client
                .v3_url(&format!("brokerage/accounts/{}/orders", self.account)),
            crate::orders::ORDER_PAGE_SIZE
        )
    }

    /// `None` when the window lies inside today, which `/orders` already covers
    /// in full -- see
    /// [`historical_since_param`](crate::futures_broker::historical_since_param).
    /// Carries `pageSize` for the same reason [`Self::open_orders_url`] does.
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
                    self.account
                )),
                crate::orders::ORDER_PAGE_SIZE
            )
        })
    }

    fn positions_url(&self) -> String {
        self.client
            .v3_url(&format!("brokerage/accounts/{}/positions", self.account))
    }

    /// `GET /v3/brokerage/accounts/{a}/orders/{ids}` -- "GetOrdersByOrderID".
    /// Sibling of
    /// [`crate::futures_broker::TsFuturesBroker::orders_by_id_url`]. `ids`
    /// must be 1-50 comma-separated order ids per the vendor's documented
    /// contract; every call site in this crate today sends exactly one.
    fn orders_by_id_url(&self, ids: &[&str]) -> String {
        self.client.v3_url(&format!(
            "brokerage/accounts/{}/orders/{}",
            self.account,
            ids.join(",")
        ))
    }

    /// A single-id [`Self::orders_by_id_url`] fast path for [`Self::locate_order`].
    /// Sibling of
    /// [`crate::futures_broker::TsFuturesBroker::locate_order_by_id_fast_path`];
    /// see that method's doc for the full argument this one shares verbatim:
    /// why every failure mode here falls through to the unchanged scan below
    /// (never narrower), what remains UNMEASURED about the endpoint's own
    /// lookback boundary, and -- the part the wording "only ever faster" got
    /// wrong -- the whole resolve budget this pre-check can cost
    /// against a HUNG venue. The coverage claim is
    /// unconditional; the latency one is not.
    async fn locate_order_by_id_fast_path(&self, order_id: &str) -> Option<TsOrder> {
        let resp = self
            .client
            .get_json(&self.orders_by_id_url(&[order_id]))
            .await
            .ok()?;
        let orders = orders::parse_orders_by_id(&resp).ok()?;
        orders.into_iter().find(|o| o.order_id == order_id)
    }

    /// `PUT /v3/orderexecution/orders/{order_id}` -- ReplaceOrder. Re-prices a
    /// RESTING spread in place instead of cancel-and-replace, preserving the
    /// `OrderID`.
    ///
    /// # Measured
    ///
    /// `PUT {"LimitPrice": "-39"}` on a resting 4-leg SPXW spread returned
    /// `200 {"Message":"Cancel/Replace order sent.","OrderID":"100000042"}`
    /// -- the SAME id as before the replace -- and a subsequent read-back
    /// showed `LimitPrice "-39"` on that same id. Only the raw `PUT` verb and
    /// the id-preservation property were measured, by a hand-built body; this
    /// typed wrapper's composition is exercised by the wiremock tests in this
    /// module only.
    ///
    /// # `OrderConfirmID` does not apply here
    ///
    /// ReplaceOrder is a `PUT`, not `POST /v3/orderexecution/orders`, and the
    /// measured response carries no `OrderConfirmID` field at all (the
    /// response above is `{"Message","OrderID"}` only) -- the dedupe key
    /// `place_submit` relies on has no analog on this path. A lost ack on
    /// a replace is therefore exactly as unresolvable as a lost ack on a
    /// cancel: [`crate::http::TsClient::put_json`] never retries, for the
    /// identical reason [`crate::http::TsClient::delete_json`] never does.
    ///
    /// # Why id preservation is checked here, not merely assumed
    ///
    /// A check that reads `/Orders/0/OrderID` on a response shaped
    /// `{"Message","OrderID"}`, with no `Orders[]` array, silently finds
    /// nothing. This method reads the echoed id via
    /// [`orders::find_order_id`] (which searches both `Orders[0].OrderID` AND
    /// a bare `OrderID` key -- the measured response is the bare-key shape)
    /// and treats a MISMATCH as fatal, on the same reasoning
    /// [`Self::check_route_echo`] already applies to a route mismatch: the
    /// entire justification for preferring replace over cancel-and-replace is
    /// that the id is preserved, so an id that comes back different means
    /// this crate no longer knows which order is live.
    ///
    /// # Errors
    ///
    /// Whatever [`crate::http::TsClient::put_json`] returns, mapped through
    /// [`map_err`] -- a non-2xx is a real vendor refusal, a transport failure
    /// means the replace MAY have landed and the caller must resolve it by
    /// reading the order back (`order_status`), never by resending. Also
    /// `Err` if the response echoes no id, or echoes a DIFFERENT one than
    /// `order_id`.
    pub async fn replace_order(
        &self,
        order_id: &str,
        new_limit_price: &str,
    ) -> Result<(), BrokerageError> {
        let body = serde_json::json!({ "LimitPrice": new_limit_price });
        let resp = self
            .client
            .put_json(
                &self
                    .client
                    .v3_url(&format!("orderexecution/orders/{order_id}")),
                &body,
            )
            .await
            .map_err(map_err)?;
        match orders::find_order_id(&resp) {
            Some(echoed) if echoed == order_id => Ok(()),
            Some(echoed) => Err(BrokerageError::Provider(format!(
                "ReplaceOrder for {order_id} echoed a DIFFERENT OrderID ({echoed}) -- the entire \
                 justification for replace-over-cancel-and-replace is that the id is preserved; an id \
                 mismatch means this crate no longer knows which order is live. The PUT itself \
                 returned 2xx, so a replace or a new order may exist at the venue under EITHER id. \
                 reconcile will settle it. Raw response: {resp}"
            ))),
            None => Err(BrokerageError::Provider(format!(
                "ReplaceOrder for {order_id} returned 2xx with no locatable OrderID at \
                 Orders[0].OrderID or a bare OrderID key -- cannot confirm the replace targeted the \
                 order this crate expected. Raw response: {resp}"
            ))),
        }
    }

    /// Refuse a call scoped to a different account rather than silently
    /// querying one of them.
    fn check_account(&self, account: &str) -> Result<(), BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "TsOptionsBroker is scoped to account {:?} at construction; refusing a call for \
                 {account:?} rather than silently querying a different account",
                self.account
            )));
        }
        Ok(())
    }

    /// Turn a validated option spread's legs into the wire legs.
    fn build_request_legs(legs: &[Leg], qty: Decimal) -> Result<Vec<TsRequestLeg>, BrokerageError> {
        legs.iter()
            .map(|leg| {
                let quantity = orders::whole_contract_quantity(qty * Decimal::from(leg.ratio))
                    .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
                Ok(TsRequestLeg {
                    symbol: leg_symbol(&leg.instrument)?,
                    quantity,
                    trade_action: orders::option_trade_action(
                        leg.side,
                        leg.effect.unwrap_or(PositionIntentEffect::Open)
                            == PositionIntentEffect::Open,
                    ),
                })
            })
            .collect()
    }

    /// Build the whole outbound body from an intent, refusing anything this
    /// adapter must not send.
    fn build_request(
        &self,
        intent: &OrderIntent,
    ) -> Result<TsMultiLegOrderRequest, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        let OrderKind::Spread {
            legs,
            qty,
            net,
            tif,
            session,
            constraints,
            chase: _,
            exits: _,
        } = &intent.kind
        else {
            return Err(BrokerageError::Unsupported(
                "TsOptionsBroker::place_order requires an option spread".to_string(),
            ));
        };
        an_option(intent.kind.instrument())?;
        if !session.is_regular() {
            return Err(BrokerageError::unsent(
                BROKER_ID,
                &format!("option session {}", session.wire()),
            ));
        }
        // DAY and GTC are measured (GTC single-leg 2026-09-29, multi-leg
        // 2026-10-10); IOC/FOK/GTD are not, so they are refused, never
        // silently substituted.
        let duration = match tif {
            Tif::Day => "DAY",
            Tif::Gtc => "GTC",
            other => {
                return Err(BrokerageError::Unsupported(format!(
                    "TsOptionsBroker sends Duration DAY or GTC; refusing {other:?}, unmeasured \
                     on this venue, rather than substituting a different duration"
                )));
            }
        };
        Ok(TsMultiLegOrderRequest {
            account_id: self.account.clone(),
            // Limit only. A spread's net price IS the order; there is no
            // market-order form of "collect 1.40 of credit".
            order_type: "Limit",
            time_in_force: TsTimeInForce {
                duration: duration.to_string(),
            },
            route: constraints
                .as_ref()
                .and_then(|c| c.route.clone())
                .unwrap_or_else(|| orders::ROUTE.to_string()),
            limit_price: orders::net_limit_price(net),
            legs: Self::build_request_legs(legs, *qty)?,
            advanced_options: constraints
                .as_ref()
                .filter(|c| c.all_or_none)
                .map(|_| serde_json::json!({"AllOrNone": true})),
            // Deterministic in `intent.intent_id`: `orders::order_confirm_id`'s
            // doc has the derivation and the collision-resistance argument.
            order_confirm_id: orders::order_confirm_id(*intent.intent_id.as_bytes()),
        })
    }

    /// The `riskreward` body for the legs `intent` would send, priced at the
    /// signed `LimitPrice` its order would carry.
    fn risk_reward_body(&self, intent: &OrderIntent) -> Result<serde_json::Value, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        if intent.kind.class() != taji_plugin::vendor::brokerage::InstrumentClass::Option {
            return Err(BrokerageError::Unsupported(
                "riskreward previews an option order only".to_string(),
            ));
        }
        let (legs, qty, price): (
            Vec<(&Instrument, taji_plugin::vendor::brokerage::Side, u32)>,
            _,
            _,
        ) = match &intent.kind {
            OrderKind::Spread { legs, qty, net, .. } => (
                legs.iter()
                    .map(|leg| (&leg.instrument, leg.side, leg.ratio))
                    .collect(),
                qty,
                orders::net_limit_price(net),
            ),
            OrderKind::Order {
                instrument,
                side,
                qty,
                entry,
                ..
            } => {
                let Some(Exec::Limit(px) | Exec::StopLimit { limit: px, .. }) = entry else {
                    return Err(BrokerageError::Unsupported(
                        "riskreward needs a limit".to_string(),
                    ));
                };
                (
                    vec![(instrument, *side, 1)],
                    qty,
                    px.normalize().to_string(),
                )
            }
        };
        an_option(intent.kind.instrument())?;
        let expiry = |i: &Instrument| match i {
            Instrument::Option { expiry, .. } => Some(*expiry),
            _ => None,
        };
        if legs.iter().any(|l| expiry(l.0) != expiry(legs[0].0)) {
            return Err(BrokerageError::Unsupported(
                "riskreward: one expiry".to_string(),
            ));
        }
        let legs = legs
            .iter()
            .map(|(instrument, side, ratio)| {
                let contracts = (*qty * Decimal::from(*ratio)).trunc();
                let contracts = i64::try_from(contracts)
                    .map_err(|_| BrokerageError::OrderRejected(format!("{contracts} contracts")))?;
                let action = match side {
                    taji_plugin::vendor::brokerage::Side::Buy => "BUY",
                    taji_plugin::vendor::brokerage::Side::Sell => "SELL",
                };
                Ok((leg_symbol(instrument)?, contracts, action))
            })
            .collect::<Result<Vec<_>, BrokerageError>>()?;
        crate::riskreward::body(&price, &legs).map_err(map_err)
    }

    async fn fetch_open_and_historical(
        &self,
        since: jiff::Timestamp,
    ) -> Result<(Vec<TsOrder>, Vec<TsOrder>), BrokerageError> {
        // `/orders` is never optional: a spread placed moments ago may already be
        // closed, and this is the endpoint that carries the current trade date in
        // every state -- filled, rejected and cancelled included.
        //
        // Both halves read through `orders::collect_pages`, which follows the
        // vendor's `NextToken` cursor to exhaustion: at 45-75 orders per session,
        // an active account's history crosses the vendor's 600-row page in 8-13
        // sessions.
        let open = orders::collect_pages(&self.open_orders_url(), |u| async move {
            self.client.get_json(&u).await
        })
        .await
        .map_err(map_err)?;
        // The historical half is SKIPPED for a window inside today, because the
        // venue refuses a same-day `since` (400 "Date is out of range") and
        // `/orders` above already answers it. Erring if it is queried and fails
        // stays: a half-answered reconcile window is the fail-open shape.
        let now = taji_plugin::clock::now();
        let held = self.history.remembered(since, now, &open);
        let hist = match (self.historical_orders_url(since, now), held) {
            (None, _) => Vec::new(),
            (Some(_), Some(rows)) => rows,
            (Some(url), None) => {
                let rows =
                    orders::collect_pages(&url, |u| async move { self.client.get_json(&u).await })
                        .await
                        .map_err(map_err)?;
                self.history.remember(since, now, &rows, &open);
                rows
            }
        };
        Ok((open, hist))
    }

    /// Look `order_id` up in `/orders` + `/historicalorders`, re-asking
    /// `attempts` extra times with [`LOCATE_AFTER_PLACE_DELAY`] between.
    ///
    /// `attempts = 0` is a single lookup -- what `order_status` uses.
    /// `attempts > 0` is for [`Self::resolve_duplicate_refusal`], where a
    /// just-refused attempt may not be visible yet.
    async fn locate_order(&self, order_id: &str, attempts: u32) -> Result<TsOrder, BrokerageError> {
        // Fast path: tried once, and only ever ADDS a chance of an
        // early return -- see `locate_order_by_id_fast_path`'s own doc.
        if let Some(order) = self.locate_order_by_id_fast_path(order_id).await {
            return Ok(order);
        }
        let since = taji_plugin::clock::now() - READBACK_LOOKBACK;
        for attempt in 0..=attempts {
            let (open, hist) = self.fetch_open_and_historical(since).await?;
            if let Some(order) = open
                .into_iter()
                .chain(hist)
                .find(|o| o.order_id == order_id)
            {
                return Ok(order);
            }
            if attempt < attempts {
                tokio::time::sleep(LOCATE_AFTER_PLACE_DELAY).await;
            }
        }
        Err(BrokerageError::NotFound(format!(
            "order {order_id} not found in /orders or /historicalorders since {since} after \
             {} lookup(s)",
            attempts + 1
        )))
    }

    /// Decode failures name the ROW that caused them.
    ///
    /// # Why the row identity is load-bearing, and why leniency is wrong
    ///
    /// [`Self::orders_impl`] `.collect()`s over `Result`, so ONE undecodable row
    /// fails the whole `orders_since` pass. That is DELIBERATE and must stay
    /// that way. `orders_since` is fail-closed by contract
    /// (`taji_plugin::vendor::brokerage::ExecutionOps::orders_since`/`positions`): an `Ok(vec)`
    /// is stadium's licence to believe that vec is the account's complete order
    /// history for the window. Dropping a row this crate could not decode --
    /// per-row leniency -- silently deletes an order
    /// from stadium's reconcile view, and this adapter CANNOT tell which orders
    /// are "ours": TradeStation echoes no client-order-id
    /// ([`ExecutionOps::expected_ref`] is `None`), so the row dropped could be
    /// the live spread nobody then owns. A loud refusal stalls reconcile; a
    /// silent drop fabricates a flat book. Only one of those is recoverable.
    ///
    /// The refusal names the row: `normalize_state` names the `Status` string
    /// but not the `OrderID` (`orders.rs`), so this decorator adds the
    /// `OrderID` and the row's own shape. The response is one step: look the
    /// order up, decide, and -- if the code is real -- add it to
    /// [`crate::orders::STATUS_TABLE`], which covers all 37 codes in the
    /// vendor's v3 `Status`/`HistoricalStatus` enum. If the volume of unknown
    /// codes is the problem, the answer is completing `STATUS_TABLE`, not
    /// suppressing the rows it cannot classify.
    ///
    /// # What this argument does NOT cover
    ///
    /// Everything above is about a row this crate CANNOT DECODE. A terminal
    /// PARTIAL fill decodes perfectly, and there the composition inverts: an
    /// unknown `Status` has a remedy (add it to `STATUS_TABLE`), a partial fill
    /// has none, and the row is immutable history sitting in
    /// `/historicalorders` for 729 days, so a whole-pass refusal would repeat
    /// forever and the node would never boot. See
    /// [`crate::orders::fill_completeness`]'s two-question table:
    /// `orders_since` REPORTS a partial
    /// ([`crate::orders::normalize_state_for_reconcile`]) while the
    /// placement/tracking path still refuses it. That is declining to refuse a row this crate
    /// understands completely, not leniency toward an undecodable one.
    fn row_err(order: &TsOrder, e: TsError) -> BrokerageError {
        let ctx = format!(
            "order {} (Status {:?}, {} leg(s), OpenedDateTime {:?})",
            order.order_id,
            order.status,
            order.legs.len(),
            order.opened_date_time
        );
        // Route through `map_err` first so recoverability classification is not
        // re-derived here, then re-wrap the two message-carrying variants it can
        // produce on this path. `Auth` is passed through unchanged: it is about
        // the CREDENTIAL, not about any row.
        match map_err(e) {
            BrokerageError::Provider(m) => BrokerageError::Provider(format!("{ctx}: {m}")),
            BrokerageError::Network(m) => BrokerageError::Network(format!("{ctx}: {m}")),
            other => other,
        }
    }

    /// One `/orders` or `/historicalorders` row -> the neutral snapshot stadium
    /// consumes. Every decode refusal is decorated by [`Self::row_err`] so it
    /// names the row.
    ///
    /// `purpose` decides what a terminal PARTIAL fill becomes: refused on the
    /// placement/tracking path, reported on the reconcile read path
    /// ([`crate::orders::normalize_state_for_reconcile`]). On a
    /// 4-leg iron condor that distinction is the difference between journaling
    /// a complete iron condor and journaling a naked spread, which is why the
    /// refusal survives where it does -- see
    /// [`crate::orders::fill_completeness`]'s two-question table, and
    /// `row_err`'s doc above for why the reconcile path reports instead.
    ///
    /// # Leg order and the execution id
    ///
    /// [`Self::matches_placement`] states that nothing measured guarantees the
    /// venue preserves the order legs were sent in. But the `execution_id` on
    /// every leg below is minted by [`crate::orders::build_legs`] as
    /// `{order_id}:{leg_index}`, from the 0-based index into `Legs[]`: if leg
    /// ORDER is not stable, an index-keyed execution id is not stable either,
    /// and the journal's `(broker, execution_id)` dedupe is keyed on something
    /// that can move. Keying on the leg SYMBOL, unique within a spread, would
    /// remove that dependence.
    fn snapshot_from_order(
        &self,
        order: &TsOrder,
        purpose: orders::SnapshotPurpose,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let state =
            orders::normalize_state_for(order, purpose).map_err(|e| Self::row_err(order, e))?;
        let legs = orders::build_legs(order, orders::ExecutionSynthesis::for_state(&state))
            .map_err(|e| Self::row_err(order, e))?;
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
            // No ECHOED ref exists: `OrderConfirmID` is honoured as a DEDUPE key
            // but is absent from every `/orders` row
            // (measured), so there is nothing here for stadium's forgery guard to
            // compare against. See `ExecutionOps::expected_ref` below.
            ref_id: None,
            state,
            cancelable: !terminal,
            legs,
            // `Asked` is the equity ask; an options row cannot say it.
            asked: None,
            why: None,
        })
    }

    /// Verify a placement response's `Route` echo.
    ///
    /// # Mismatch is FATAL, exactly as it is for futures
    ///
    /// Route values are silently coerced server-side: `Route: "CME"` is accepted
    /// at HTTP 200 and comes back `"Intelligent"` (measured, 9/9 cells). So an
    /// echo that is not what was sent means this crate no longer knows where a
    /// 4-leg spread routed, and that is the one thing this check exists to
    /// catch. The acked `OrderID` goes INTO the error text rather than being
    /// lost with it.
    ///
    /// This is not a hair-trigger: every captured options row echoes
    /// `"Routing": "Intelligent"` -- the value SENT, not a resolved exchange --
    /// on both a resting and a filled SPXW spread (`order.Routing`).
    ///
    /// # Absent is a WARNING -- and the futures argument for that is FALSE here
    ///
    /// The futures adapter downgrades an absent echo on the grounds that "the
    /// venue lists no futures route to be misrouted to". **That does not
    /// transfer.** `GET /v3/orderexecution/routes` lists 36 routes and **20 of
    /// them are `["STOCKOPTION","INDEXOPTION"]`** -- `CBOE`, `ISE`, `MIAX`,
    /// `BOX`, `PHLX`, `C2`, ... (measured, byte-identical sim vs live). An
    /// `INDEXOPTION` order has 20 real candidates to be misrouted to, so a
    /// missing echo genuinely withholds something here.
    ///
    /// Absent is nevertheless a warning, on three grounds of its own:
    ///
    /// 1. **A successful placement response is EXPECTED to carry no route at
    ///    all.** The only real options placement response ever captured is a
    ///    REFUSAL (`{"Orders":[{"Error":"FAILED","Message":"...","OrderID":"100000017"}]}`)
    ///    -- no route key -- and the DOCUMENTED success body is
    ///    `{"Orders":[{"Message":"...","OrderID":"1000000009"}]}`
    ///    (`place_order_response.json`), also with no route key anywhere.
    ///    Making absent fatal would refuse essentially EVERY successful
    ///    placement, an outage caused by a guard rather than by a defect.
    /// 2. **The cost of refusing is worse for options than for futures.** A
    ///    live order orphaned with no `OrderAcked` and no Phase A adoption is
    ///    four legs of open index-option exposure rather than one futures
    ///    contract.
    /// 3. **The route is on the row that actually carries it.** `Routing` lives
    ///    on the `/orders` row, measured on both a resting and a filled spread.
    ///
    /// Nothing compares a listed row's `Routing` against [`orders::ROUTE`].
    /// Adding that check to `snapshot_from_order` would be wrong -- it runs
    /// over rows Taji did not place too, and a differently-routed one would
    /// then fail an `orders_since` pass. It belongs on a read scoped to the
    /// order this adapter just placed, and no such read exists since a place
    /// answers from its POST.
    fn check_route_echo(
        resp: &serde_json::Value,
        sent: &str,
        order_id: Option<&str>,
    ) -> Result<(), BrokerageError> {
        match orders::route_echo(resp, sent) {
            orders::RouteEcho::Matches => {}
            orders::RouteEcho::Mismatch { location, got } => {
                return Err(BrokerageError::Provider(format!(
                    "placement response echoed Route {got:?} at {location}, expected {:?} -- Route \
                     values are known to be silently coerced server-side, \
                     and 20 of the venue's 36 routes accept INDEXOPTION orders, so an echo that \
                     isn't exactly what was sent means this crate no longer knows where this \
                     condor routed. The POST returned 2xx: this order is LIVE at the venue as \
                     OrderID {order_id:?} and stadium journals no OrderAcked for it; reconcile will settle it.",
                    sent
                )));
            }
            orders::RouteEcho::Absent => {
                log::warn!(
                    "tradestation options placement response carried NO Route echo at any of the \
                     five locations orders::echoed_routes searches (Confirmations[0].Route, \
                     Orders[0].Routing, Orders[0].Route, Routing, Route) -- proceeding with OrderID \
                     {order_id:?}. This is the EXPECTED shape: no captured or documented placement \
                     success body carries a route key at all, and the echo lives on the /orders \
                     read-back row instead. Unlike futures, 20 of the venue's 36 routes accept \
                     INDEXOPTION orders, so this genuinely leaves the route unverified until that \
                     read-back -- see TsOptionsBroker::check_route_echo for why it is still a \
                     warning."
                );
            }
        }
        Ok(())
    }

    /// Submit phase: the ATTEMPT. Exactly one POST, never retried.
    ///
    /// The venue DOES honour `OrderConfirmID` as a dedupe key, but its
    /// lifetime is unmeasured beyond ~8 minutes, so this adapter behaves
    /// exactly as if it did not -- module doc, "`OrderConfirmID`". A re-POST
    /// here places a second spread.
    ///
    /// Returns `Err` only for a definite NON-placement: an unsupported kind /
    /// TIF / underlying (rejected by [`Self::build_request`] before this is
    /// called), a real 4xx, or an explicit venue refusal. Every other outcome is
    /// `Ok(UncertainPlacement)` -- "may have landed" becomes a confirmed
    /// snapshot only once phase 2 says so.
    ///
    /// Takes the already-built request rather than the intent so that
    /// [`Self::place_order_with_budgets`]'s submit-timeout arm holds the legs it
    /// sent, which is what lets the read-back run on a timeout.
    async fn place_submit(
        &self,
        req: &TsMultiLegOrderRequest,
        progress: &Mutex<PlaceProgress>,
    ) -> Result<UncertainPlacement, BrokerageError> {
        let legs = req.legs.clone();
        let limit_price = req.limit_price.clone();
        let body = serde_json::to_value(req).map_err(|e| {
            BrokerageError::Provider(format!("could not serialize the order request: {e}"))
        })?;

        // Pull the token into the store's cache BEFORE the marker moves to
        // `PostSent`. `post_json` awaits `TsClient::token()` itself and a refresh
        // there POSTs on `TokenStore`'s own unbounded client
        // (`TokenStore::refresh`'s `self.http.post(..).form(..).send()` in `auth.rs`)
        // -- so without this line a hang in the MINT would be reported as
        // truth and the more dangerous direction to be wrong in. One extra call,
        // not one extra refresh: `token()` returns the cached value unless it is
        // already inside the refresh margin. RESIDUAL, stated rather than
        // papered over: `post_json` re-awaits `token()` and could, in a narrow
        // race, refresh there anyway, so `NotSent` is "nothing left the process"
        // to the same confidence the sibling adapter claims, not an absolute.
        self.client.token().await.map_err(map_unsent_err)?;

        let t_pre = taji_plugin::clock::now();
        set_progress(progress, PlaceProgress::PostSent { t_pre });

        // The ONE placement send: a transport failure is read back, never re-sent
        // (module doc, "`OrderConfirmID`").
        let send_result = self.client.post_json(&self.orders_url(), &body).await;

        let resp = match send_result {
            Ok(v) => v,
            // The write left this process, or may have. Maybe it landed.
            Err(TsError::Transport(e)) => {
                return Ok(UncertainPlacement {
                    legs,
                    limit_price,
                    t_pre,
                    order_id: None,
                    refused_order_id: None,
                    refusal_reason: None,
                    cause: format!("the placement POST failed at the transport layer ({e})"),
                });
            }
            Err(TsError::Lost(e)) => {
                return Ok(UncertainPlacement {
                    legs,
                    limit_price,
                    t_pre,
                    order_id: None,
                    refused_order_id: None,
                    refusal_reason: None,
                    cause: format!("the placement POST failed at the transport layer ({e})"),
                });
            }
            // A 2xx whose body would not decode: `post_json` checks 2xx before
            // parsing, so the vendor ACCEPTED and this crate could not read
            // the receipt.
            Err(TsError::Json(e)) => {
                return Ok(UncertainPlacement {
                    legs,
                    limit_price,
                    t_pre,
                    order_id: None,
                    refused_order_id: None,
                    refusal_reason: None,
                    cause: format!(
                        "the vendor returned 2xx but the body did not decode ({e}) -- the order \
                         WAS accepted"
                    ),
                });
            }
            // A 5xx, 408 or 429 is not the venue saying no; it is the venue
            // not saying anything, so it reaches `place_resolve`, the read-back this
            // module's own doc calls the only in-adapter recovery for
            // `expected_ref() == None`. See
            // `orders::placement_outcome_unknown` for where the line is drawn.
            Err(TsError::Api { status, message }) if orders::placement_outcome_unknown(status) => {
                return Ok(UncertainPlacement {
                    legs,
                    limit_price,
                    t_pre,
                    order_id: None,
                    refused_order_id: None,
                    refusal_reason: None,
                    cause: format!(
                        "the placement POST came back HTTP {status} ({message}) -- a server-side \
                         or throttle status is not the venue refusing the order, it is the venue \
                         declining to say, and the write is sent exactly once, so the order MAY BE \
                         LIVE"
                    ),
                });
            }
            // Everything left is a DEFINITE non-placement: a 4xx or 3xx (the
            // venue answered, and the answer was no or not-here), an auth
            // failure, or a local guard refusal.
            Err(other) => return Err(map_place_err(other)),
        };

        // A 2xx is NOT an acceptance. A well-formed order the venue refuses
        // comes back 200 with `Orders[0].Error` and a real OrderID; trusting
        // the id would hand stadium an ack for an order that never existed.
        // Checked BEFORE the id is read, so the refusal cannot be mistaken for
        // one.
        //
        // A refusal is not an immediate `Err` here: the refused attempt's own
        // id is captured into `refused_order_id`, and resolution
        // (`place_resolve` -> `resolve_duplicate_refusal`) checks whether it
        // names a DUPLICATE of an order this same `OrderConfirmID` already
        // placed before concluding this is a genuine rejection. See
        // `UncertainPlacement::refused_order_id`'s doc.
        if let Some((refused_order_id, reason)) = orders::placement_rejection(&resp) {
            let refused_order_id = refused_order_id.map(str::to_string);
            return Ok(UncertainPlacement {
                legs,
                limit_price,
                t_pre,
                order_id: None,
                refused_order_id,
                refusal_reason: Some(reason.clone()),
                cause: format!("TradeStation refused the order at HTTP 2xx: {reason}"),
            });
        }

        // The id is captured and journaled to `progress` FIRST, before the route
        // check below can refuse, as in the futures adapter. A refusal that
        // discards a live 4-leg spread's
        // id leaves an orphan at the venue with no `OrderAcked` and nothing
        // reconcile Phase A can adopt (`expected_ref()` is `None` here too).
        let order_id = orders::find_order_id(&resp).map(str::to_string);
        if let Some(id) = order_id.as_deref() {
            set_progress(
                progress,
                PlaceProgress::Acked {
                    t_pre,
                    order_id: id.to_string(),
                },
            );
        }
        Self::check_route_echo(&resp, &req.route, order_id.as_deref())?;

        Ok(match order_id {
            Some(id) => UncertainPlacement {
                legs,
                limit_price,
                t_pre,
                order_id: Some(id.clone()),
                refused_order_id: None,
                refusal_reason: None,
                cause: format!("the venue acked OrderID {id}"),
            },
            None => UncertainPlacement {
                legs,
                limit_price,
                t_pre,
                order_id: None,
                refused_order_id: None,
                refusal_reason: None,
                cause: format!(
                    "the vendor returned 2xx with no Error and no locatable OrderID -- the order \
                     WAS accepted; raw response: {resp}"
                ),
            },
        })
    }

    /// The whole two-phase `place_order` operation with the budgets as EXPLICIT
    /// parameters. [`ExecutionOps::place_order`] calls this with the production
    /// [`PLACE_PHASE_BUDGET`]; the tests call it
    /// directly with millisecond budgets so the timeout behaviour is exercised
    /// deterministically and fast. A test seam, not a second public API.
    ///
    /// # Two independent clocks, and a timeout that still resolves
    ///
    /// Submission and resolution run under SEPARATE `tokio::time::timeout`
    /// wraps, so however long submission took is not time resolution loses.
    ///
    /// The submit-timeout arm reads [`PlaceProgress`] rather than reporting a
    /// bare budget expiry, because the read-back -- the compensating control
    /// for `expected_ref() == None` -- must run on the one path where it
    /// matters most:
    ///
    /// | Reached | Meaning | Action |
    /// |---|---|---|
    /// | [`PlaceProgress::NotSent`] | nothing left the process (validation or the token mint) | `Err`, "NO ORDER WAS PLACED" -- and NO read-back: querying for an order that was never sent invites adopting somebody else's |
    /// | [`PlaceProgress::PostSent`] | the `POST` was handed to `reqwest` | run the read-back on its own budget; the order MAY be live |
    /// | [`PlaceProgress::Acked`] | the venue returned an `OrderID` | run resolution on its own budget; the order IS live |
    ///
    /// A read-back that then SUCCEEDS returns `Ok`: the order is real, confirmed,
    /// and stadium journals a proper `OrderAcked` for it -- strictly better than
    /// an error, and the entire reason the arm runs it. Neither branch issues a
    /// second `POST`: [`Self::place_submit`] is the only function in this module
    /// that POSTs, and it is called from exactly one site (below).
    async fn place_order_with_budgets(
        &self,
        intent: &OrderIntent,
        submit_budget: Duration,
        resolve_budget: Duration,
    ) -> Result<OrderSnapshot, BrokerageError> {
        // Validation and request construction are hoisted OUT of the submit
        // budget: they touch no network, and holding the built legs here is what
        // lets the timeout arm below synthesize an `UncertainPlacement` and run
        // the read-back at all.
        let req = self.build_request(intent)?;
        let progress = Mutex::new(PlaceProgress::NotSent);
        let uncertain = match tokio::time::timeout(
            submit_budget,
            self.place_submit(&req, &progress),
        )
        .await
        {
            Ok(Ok(u)) => u,
            Ok(Err(e)) => return Err(e),
            Err(_elapsed) => {
                let secs = submit_budget.as_secs_f64();
                let reached = progress
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                match reached {
                    PlaceProgress::NotSent => {
                        return Err(BrokerageError::NotSent(format!(
                            "tradestation place_order exceeded its {secs}s placement-submit budget \
                             BEFORE the POST left this process (local serialization or a token \
                             mint, which rides TokenStore's own caller-supplied client and is not \
                             bounded by the order client's {}s per-request timeout) -- NO ORDER \
                             WAS PLACED",
                            ORDER_CLIENT_TIMEOUT.as_secs()
                        )));
                    }
                    PlaceProgress::PostSent { t_pre } => UncertainPlacement {
                        legs: req.legs.clone(),
                        limit_price: req.limit_price.clone(),
                        t_pre,
                        order_id: None,
                        refused_order_id: None,
                        refusal_reason: None,
                        cause: format!(
                            "the placement POST was sent and the {secs}s placement-submit budget \
                             expired before any response was interpreted -- the write is sent \
                             exactly once and never re-sent once a budget expiry is \
                             reached, so the order MAY BE LIVE"
                        ),
                    },
                    PlaceProgress::Acked { t_pre, order_id } => UncertainPlacement {
                        legs: req.legs.clone(),
                        limit_price: req.limit_price.clone(),
                        t_pre,
                        order_id: Some(order_id.clone()),
                        refused_order_id: None,
                        refusal_reason: None,
                        cause: format!(
                            "the venue acked OrderID {order_id} and the {secs}s placement-submit \
                             budget then expired before submission returned -- the order IS LIVE"
                        ),
                    },
                }
            }
        };
        // The resolve phase starts its OWN clock here, fresh, however much of the submit
        // budget phase 1 used -- including the case where phase 1 used all of it.
        match tokio::time::timeout(resolve_budget, self.place_resolve(&uncertain)).await {
            Ok(result) => result.inspect(|order| self.placed.add(&order.order_id)),
            Err(_elapsed) => {
                let secs = resolve_budget.as_secs_f64();
                Err(BrokerageError::AckedUnconfirmed(
                    match &uncertain.order_id {
                        Some(id) => format!(
                            "tradestation place_order: {} (OrderID {id}), and confirming it via /orders \
                         and /historicalorders (including the attribute read-back) exceeded its own \
                         {secs}s resolution budget -- the order IS LIVE and stadium journaled no \
                         OrderAcked for it. Do NOT resend; reconcile will settle it.",
                            uncertain.cause
                        ),
                        None => format!(
                            "tradestation place_order: {} -- the attribute read-back that resolves this \
                         by matching the {} legs sent was ATTEMPTED but exceeded its own {secs}s \
                         resolution budget before concluding; outcome UNKNOWN. Do NOT resend: a \
                         resend under a FRESH OrderConfirmID is NOT deduped by the venue and \
                         places a genuine second condor; reconcile will settle it.",
                            uncertain.cause,
                            uncertain.legs.len()
                        ),
                    },
                ))
            }
        }
    }

    /// Resolve phase: RESOLVE. An acked `OrderID` is the answer: the refresh pass
    /// reads the order's state. Only a refusal or a placement with no id in hand
    /// reads anything, and never POSTs again.
    async fn place_resolve(&self, u: &UncertainPlacement) -> Result<OrderSnapshot, BrokerageError> {
        if let Some(id) = &u.order_id {
            return Ok(OrderSnapshot {
                order_id: id.clone(),
                native_id: Some(id.clone()),
                ref_id: None,
                state: orders::normalize_state("ACK", rust_decimal::Decimal::ZERO)
                    .map_err(map_err)?,
                cancelable: true,
                legs: Vec::new(),
                asked: None,
                why: None,
            });
        }
        // The venue REFUSED this placement, but the refusal might name a
        // duplicate of an order this SAME `OrderConfirmID` already placed --
        // see `resolve_duplicate_refusal`'s doc.
        // Routed on `refusal_reason`, NOT `refused_order_id` -- see the futures
        // sibling for why.
        if u.refusal_reason.is_some() {
            return self
                .resolve_duplicate_refusal(u, u.refused_order_id.as_deref())
                .await;
        }
        self.readback_after_uncertain_placement(u, &u.cause).await
    }

    /// Recover from a venue refusal that MIGHT be a duplicate-`OrderConfirmID`
    /// refusal rather than a genuine rejection -- a recovery path, not an
    /// error. Sibling of
    /// [`crate::futures_broker::TsFuturesBroker::resolve_duplicate_refusal`];
    /// see that method's doc for the three outcomes, why UNDECIDED is
    /// unconfirmed, and why the attribute read-back is the wrong tool for
    /// resolving it. All of it applies here unchanged.
    async fn resolve_duplicate_refusal(
        &self,
        u: &UncertainPlacement,
        refused_id: Option<&str>,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let reason = u.refusal_reason.as_deref().unwrap_or("");
        let undecided = |why: &str| {
            Err(BrokerageError::AckedUnconfirmed(format!(
                "TradeStation refused the order at HTTP 2xx: {reason}; {why}, so it may refuse a \
                 duplicate of a live order"
            )))
        };
        let Some(refused_id) = refused_id else {
            return undecided("the refusal names no OrderID");
        };
        let Ok(rejected_row) = self
            .locate_order(refused_id, LOCATE_AFTER_PLACE_ATTEMPTS)
            .await
        else {
            return undecided(&format!("its row {refused_id} was not found"));
        };
        let Some(rejection) = rejected_row.reject_reason.as_deref() else {
            return undecided(&format!("its row {refused_id} carries no RejectReason"));
        };
        let Some(original_id) = orders::duplicate_order_id(rejection) else {
            return Err(BrokerageError::OrderRejected(format!(
                "TradeStation refused the order at HTTP 2xx: {reason}"
            )));
        };
        match self
            .locate_order(original_id, LOCATE_AFTER_PLACE_ATTEMPTS)
            .await
        {
            Ok(original) => {
                self.snapshot_from_order(&original, orders::SnapshotPurpose::PlacementOrTracking)
            }
            Err(e) => Err(BrokerageError::AckedUnconfirmed(format!(
                "TradeStation refused the order at HTTP 2xx: {reason}. Its RejectReason names \
                 order {original_id} as the one already placed under this OrderConfirmID, but that \
                 order could not be located ({e}). Do NOT resend: a second POST under a FRESH \
                 OrderConfirmID would place a genuine second condor; reconcile will settle it."
            ))),
        }
    }

    /// Resolve a placement with no `OrderID` in hand by ATTRIBUTE: TradeStation
    /// echoes no ref, so a lost POST cannot otherwise be adopted. A QUERY,
    /// never a retry.
    ///
    /// Zero matches is NOT proof the order did not land -- it is reported as
    /// an error precisely so the caller cannot read it as "safe to resend".
    async fn readback_after_uncertain_placement(
        &self,
        u: &UncertainPlacement,
        cause: &str,
    ) -> Result<OrderSnapshot, BrokerageError> {
        tokio::time::sleep(READBACK_GRACE).await;
        let floor = orders::readback_floor(u.t_pre);
        // The read-back's OWN GET failing must not swallow the placement
        // cause: a bare `?` would surface only the raw transport/HTTP error
        // (e.g. `tradestation 400: Date is out of range`) with nothing saying
        // an order might exist.
        let (open, hist) = self
            .fetch_open_and_historical(u.t_pre - READBACK_LOOKBACK)
            .await
            .map_err(|e| {
                BrokerageError::Provider(format!(
                    "placement outcome UNRESOLVED ({cause}), AND the read-back's own GET also \
                     failed ({e}) -- this adapter cannot determine whether the order landed. Do \
                     NOT resend; reconcile will settle it."
                ))
            })?;
        let mut candidates = Vec::new();
        for order in open.into_iter().chain(hist) {
            if self.placed.may_adopt(&order)
                && self
                    .matches_placement(&order, &u.legs, &u.limit_price, floor)
                    .map_err(|e| Self::row_err(&order, e))?
            {
                candidates.push(order);
            }
        }
        match orders::resolve_readback(&candidates) {
            ReadbackOutcome::One(order) => {
                self.snapshot_from_order(order, orders::SnapshotPurpose::PlacementOrTracking)
            }
            ReadbackOutcome::NoMatch => Err(BrokerageError::Provider(format!(
                "placement outcome UNRESOLVED ({cause}). No order at this account matches the {} \
                 legs sent, at or after {floor}. Zero matches is NOT proof the order did not land \
                 -- it may simply not be visible yet. Do NOT resend: TradeStation applies no \
                 dedupe key on this path, so a second POST places a second position; reconcile will settle it.",
                u.legs.len()
            ))),
            ReadbackOutcome::Ambiguous(ids) => Err(BrokerageError::Provider(format!(
                "placement outcome AMBIGUOUS ({cause}): {} orders at this account match the legs \
                 sent at or after {floor} -- {ids:?}. Refusing to pick one; reconcile will settle it.",
                ids.len()
            ))),
        }
    }

    /// Does `order` look like the placement described by `sent` at
    /// `sent_limit_price`?
    ///
    /// Matches on the SET of (symbol, direction, quantity) triples, the signed
    /// net `LimitPrice`, and an opening-time floor. Deliberately
    /// order-insensitive on the leg list -- nothing measured guarantees the
    /// venue preserves the order legs were sent in -- but strict on the set and
    /// on the COUNT, because the venue can silently drop a leg: an order with
    /// three of our four legs must NOT match.
    ///
    /// # The price is what separates one walk rung from the next
    ///
    /// The opening-time floor separates this placement from an OLD order; it
    /// does not separate it from a RECENT one. A strategy that walks a
    /// limit-price ladder produces recent ones with identical legs on purpose:
    ///
    /// | Step | What it does |
    /// |---|---|
    /// | every entry rung carries the same four OCC symbols, quantities and directions | the net price is the ONLY per-rung difference on the wire |
    /// | a wire-rejected rung advances to the next with no delay | rung n-1 and rung n POST inside [`crate::orders::READBACK_SKEW_TOLERANCE`] (5s) |
    /// | `/orders` carries same-day TERMINAL rows (measured) | rung n-1's filled row is still in the candidate set |
    ///
    /// Without the price, rung n-1's DEAD order satisfies every comparison --
    /// one candidate, [`ReadbackOutcome::One`], `Ok`, and stadium journals
    /// `OrderAcked { intent_id: rung n, order_id: rung n-1 }` unconditionally
    /// (`stadium/src/actor.rs`), while rung n's own order may be resting live.
    /// [`crate::orders::price_matches`] is the discriminator, and its doc
    /// carries the sign convention and the parsed-versus-string argument.
    ///
    /// # The collision family is MEASURED, and so is the discriminator's limit
    ///
    /// One measured order stream carries three rows of this exact shape:
    /// byte-identical 4-leg multisets, all `REJ`.
    ///
    /// | `OrderID` | `LimitPrice` | `OpenedDateTime` |
    /// |---|---|---|
    /// | `100000017` | `"-1"` | `2026-08-03T05:10:04Z` |
    /// | `100000018` | `"-40"` | `2026-08-03T05:39:53Z` |
    /// | `100000019` | `"-40"` | `2026-08-03T05:40:44Z` |
    ///
    /// The price separates the first from the other two. It does NOT separate
    /// the last two: two placements at the same price with the same legs are
    /// indistinguishable here by construction. They are 51s apart, so the 5s
    /// floor already excludes one -- but if two ever landed inside the floor,
    /// both would match and the outcome is [`ReadbackOutcome::Ambiguous`] ->
    /// `Err` -> left to reconcile. That is the loud direction, and it is
    /// the same direction this predicate fails in everywhere else. A ladder
    /// whose tick-snapped rungs repeat a price meets the same loud
    /// `Ambiguous`, not a wrong adoption, unless the other same-priced
    /// candidate has already aged out of the floor window.
    ///
    /// # A `Status` other than `REJ` excludes no candidate, and that is a decision
    ///
    /// A rejected row is never adopted ([`orders::Placed::may_adopt`]). "A row
    /// already terminal is not the placement being hunted" is WRONG beyond
    /// that. A placement can be terminal before this
    /// read-back's first GET: `READBACK_GRACE` is ~1s, and a measured `/orders`
    /// row (`100000021 FLL`) opened and closed in the SAME second, with `FLL`
    /// terminal in [`crate::orders::STATUS_TABLE`]. Excluding terminal rows
    /// would blind the read-back to the outcome it matters most for, a spread
    /// that FILLED, and report a live 0DTE position as "no order matches".
    /// `a_read_back_adopts_the_rung_it_placed_and_never_another` pins this.
    ///
    /// # The open/close half is NOT bound
    ///
    /// The request spells the full intent (`"BUYTOOPEN"` / `"BUYTOCLOSE"`); the
    /// status row spells only the direction (`"Buy"` / `"Sell"`) in
    /// [`crate::orders::TsOrderLeg::buy_or_sell`]. So this predicate binds
    /// direction, symbol and quantity but NOT open-vs-close. The vendor does
    /// carry an `OpenOrClose` key on every option leg row (`"Open"` /
    /// `"Close"`, measured), which [`crate::orders::TsOrderLeg`] decodes but this
    /// predicate does not compare.
    ///
    /// So a 4-leg order at this account, inside the read-back's window,
    /// carrying the SAME four symbols at the SAME quantities in the SAME
    /// directions but closing rather than opening, would be adopted as this
    /// placement. An ordinary close INVERTS every direction and so cannot
    /// collide; the surviving case is a same-strike same-direction roll.
    ///
    /// Direction is derived on both sides and compared for equality, so an
    /// unrecognized direction (or an empty `BuyOrSell`) is a non-match rather
    /// than a wildcard.
    fn matches_placement(
        &self,
        order: &TsOrder,
        sent: &[TsRequestLeg],
        sent_limit_price: &str,
        floor: jiff::Timestamp,
    ) -> Result<bool, TsError> {
        if order.legs.len() != sent.len() {
            return Ok(false);
        }
        // The stamp check runs LAST, after the leg multiset and the price.
        // Every check ABOVE this point is a DEFINITIVE fact about the row: when
        // one excludes a row, that row is PROVEN not to be this placement. An
        // unparseable stamp is DIFFERENT IN KIND -- an inability to read the
        // row, on a row that has already proven itself identical to this
        // placement in every other respect. With the walk-rung collision (see
        // this function's doc), TWO such rows can be inside the floor at once,
        // and silently dropping the one whose stamp fails to parse collapses
        // `Ambiguous` to `One`, adopting the wrong order. So this is the one
        // check that stays an `Err`. No malformed stamp has ever been observed.
        //
        // `orders_impl`'s window filter keeps its `?` too: there, dropping a
        // row silently hides a live order from stadium's reconcile view -- see
        // `orders::parse_opened_at`.
        let mut remaining: Vec<&TsRequestLeg> = sent.iter().collect();
        for leg in &order.legs {
            let Some(row_dir) = row_direction(&leg.buy_or_sell) else {
                // An unrecognized `BuyOrSell` cannot be matched against
                // anything. This row is PROVEN to carry a direction this
                // placement never sent, so excluding it is definitive, not a
                // guess -- see the reasoning above for why that distinction is
                // what licenses a silent non-match.
                return Ok(false);
            };
            let Some(pos) = remaining.iter().position(|s| {
                s.symbol == leg.symbol
                    && s.quantity == leg.quantity_ordered
                    && request_direction(s.trade_action) == Some(row_dir)
            }) else {
                return Ok(false);
            };
            remaining.swap_remove(pos);
        }
        if !remaining.is_empty() {
            return Ok(false);
        }
        // The rung discriminator. See this function's doc for the collision it
        // closes and `orders::price_matches` for the sign convention and
        // why the comparison is numeric.
        if !orders::price_matches(Some(sent_limit_price), order.limit_price.as_deref()) {
            return Ok(false);
        }
        Ok(orders::parse_opened_at(order)? >= floor)
    }

    async fn positions_impl(
        &self,
        account: &str,
    ) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        self.check_account(account)?;
        let body = self
            .client
            .get_json(&self.positions_url())
            .await
            .map_err(map_err)?;
        orders::parse_positions(&body).map_err(map_err)
    }

    /// Every order at this account since `since`, from BOTH halves.
    ///
    /// Three properties:
    ///
    /// 1. **The vendor's 730-day cap is clamped**. Stadium's
    ///    callers pass the Unix epoch, so un-clamped the very FIRST call 400s and
    ///    the node never boots -- permanently, since the epoch never becomes
    ///    younger than 730 days. See
    ///    [`clamp_since_to_vendor_cap`] for the whole argument, including why the
    ///    clamp lives in the adapter rather than in vendor-neutral stadium code.
    /// 2. **The result is deduped** by `order_id`. `/orders` and
    ///    `/historicalorders` can both carry a row (the split is by DAY, not by
    ///    open-vs-closed -- see
    ///    [`historical_since_param`]), and a duplicated row is delivered twice to
    ///    stadium's reconcile.
    /// 3. **The window is honoured.** A bare chain would return rows older than
    ///    `since`, contradicting the method's own name and contract.
    ///
    /// The window filter is LOUD, and deliberately: a row whose `OpenedDateTime`
    /// will not parse is an `Err`, never a silent skip -- a dropped live order
    /// becomes a position nobody owns.
    async fn orders_impl(
        &self,
        account: &str,
        since: jiff::Timestamp,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        self.check_account(account)?;
        let (effective_since, clamped) =
            clamp_since_to_vendor_cap(since, taji_plugin::clock::now());
        if clamped {
            LOOKBACK_CLAMP_WARNED.call_once(|| {
                log::warn!(
                    "tradestation options orders_since: requested since={since} predates the \
                     vendor's MEASURED {VENDOR_MAX_LOOKBACK_DAYS}-calendar-day historicalorders \
                     lookback cap (400 \"Date is out of \
                     range. The maximum lookback is 730 calendar days\"). Clamping to \
                     since={effective_since}. ORDERS OPENED BEFORE THAT INSTANT ARE INVISIBLE TO \
                     RECONCILE -- see taji-tradestation's clamp_since_to_vendor_cap. \
                     Logged once per process; every occurrence is at DEBUG."
                );
            });
            log::debug!(
                "tradestation options orders_since: clamped since={since} to {effective_since} \
                 (vendor cap {VENDOR_MAX_LOOKBACK_DAYS}d)"
            );
        }
        let (open, hist) = self.fetch_open_and_historical(effective_since).await?;
        let mut all: Vec<TsOrder> = open.into_iter().chain(hist).collect();
        all.sort_by(|a, b| a.order_id.cmp(&b.order_id));
        all.dedup_by(|a, b| a.order_id == b.order_id);
        // Compared against the CALLER's `since`, not the clamped one: the clamp
        // narrows what the VENDOR will return, and re-filtering against it would
        // additionally hide open orders, which `/orders` returns regardless of
        // age (it takes no `since` at all).
        let mut out = Vec::with_capacity(all.len());
        let mut skipped = orders::SkipLedger::new();
        for order in all {
            if orders::parse_opened_at(&order).map_err(|e| Self::row_err(&order, e))? >= since {
                match self.snapshot_from_order(&order, orders::SnapshotPurpose::ReconcileView) {
                    Ok(snapshot) => out.push(snapshot),
                    // A row that CANNOT HOLD ANYTHING must not be able to brick every boot forever.
                    //
                    // Refusing the row would fail EVERY orders_since pass for as long as it stays in
                    // the 729-day window, which is permanent. The measured case is a `Status "REJ"`
                    // row with one leg and `BuyOrSell "Unknown"`, which `to_side` refuses; a SIM
                    // balance reset does not purge order history (measured 2026-08-11).
                    //
                    // The narrowing is to rows that are TERMINAL and executed ZERO. Such a row is
                    // no working order, and nothing it says can change what `positions_impl`
                    // independently reports -- its direction is decoded and then used for
                    // nothing.
                    //
                    // Deliberately NOT narrowed to rows Taji did not place. Ownership is stadium's
                    // question, answered from its journal, and this crate does not know it; a row
                    // this endpoint will not describe is equally unusable whoever placed it.
                    //
                    // Everything else still REFUSES. A non-terminal row could be a live working
                    // order, and one with executions could be a position -- for those, an
                    // undecodable field is exactly the ambiguity this crate must never paper over.
                    Err(e) => {
                        // TERMINAL, and nothing executed. Those two together are the skip.
                        //
                        // # What this does and does NOT assert
                        //
                        // It does NOT assert that `ExecQuantity` is globally authoritative, nor
                        // that a skipped row created no position.
                        //
                        // `/historicalorders` renders a multi-leg SPREAD order as ONE synthetic
                        // leg: `Spread: "IronCondor"`, `Symbol: "IronCondor"`, `BuyOrSell:
                        // "Unknown"`, every quantity `"0"`. That is what produces both the
                        // undecodable-direction rows AND `Status "FLL"` rows carrying an
                        // aggregate exec_qty of 0 -- a combination `normalize_state` calls a
                        // contradiction of FLL's own documented meaning. The zero is the
                        // PROJECTION's, not the order's: order 100000024 is `FLL` with
                        // `ExecQuantity "0"` here and 4 legs at `ExecQuantity "1"` each on the
                        // brokerage order stream the same day (measured).
                        //
                        // So the residual cost is ATTRIBUTION: a filled spread is skipped here,
                        // and its fill cannot be tied to the order that made it. Every terminal
                        // spread on this endpoint is in that class.
                        //
                        // POSITION EXISTENCE does not come from this feed. `positions_impl` is a
                        // separate call, and stadium's reconcile reads it: a position whose
                        // originating order was skipped still appears, as `ForeignActivity` --
                        // reported, unadopted, LOUD. Lost attribution is a better failure than a
                        // venue that cannot boot for two years.
                        //
                        // NON-TERMINAL rows still REFUSE: a live working order can still fill,
                        // so an undecodable one is an ambiguity about the future rather than a
                        // misdescription of the past. The test lives in `orders::row_holds_nothing`,
                        // shared with the futures broker.
                        if !orders::row_holds_nothing(&order) {
                            return Err(e);
                        }
                        // One `warn!` per distinct set, not per row -- `skip_warned.warn` below. 25 rows
                        // means 25 of these lines every boot and every reconcile poll, which
                        // buried the WARN block the one genuinely new refusal would appear in.
                        // Nothing is lost: this is the same text, at DEBUG.
                        log::debug!(
                            "order {} (Status {:?}) did not decode ({e}), and is being SKIPPED \
                             rather than refused: it is terminal with zero executed quantity as \
                             this endpoint reports it, so it is no working order. See \
                             orders::SkipLedger for the per-pass summary and the attribution cost.",
                            order.order_id,
                            order.status
                        );
                        skipped.record(&order, &e.to_string());
                    }
                }
            }
        }
        self.skip_warned.warn(&skipped);
        Ok(out)
    }
}

/// The direction a REQUEST-side `TradeAction` expresses (`"SELLTOOPEN"` ->
/// `"SELL"`), or `None` if it is neither. Paired with [`row_direction`] so
/// [`TsOptionsBroker::matches_placement`] compares two derived values for
/// EQUALITY rather than testing one raw string for a prefix of the other.
fn request_direction(trade_action: &str) -> Option<&'static str> {
    match () {
        () if trade_action.starts_with("BUY") => Some("BUY"),
        () if trade_action.starts_with("SELL") => Some("SELL"),
        () => None,
    }
}

/// The direction a STATUS-ROW `BuyOrSell` expresses. The response casing is
/// `"Buy"`/`"Sell"` while the request casing is `"BUYTOOPEN"`/`"SELLTOOPEN"`;
/// both are measured, and different (`crate::orders::matches_readback`'s doc
/// records the same contrast for futures).
///
/// A thin alias over [`crate::orders::readback_direction`], so the futures
/// and options matchers read this vendor field by one rule. The accepted
/// value set, the case-insensitivity, and the `None`-is-a-non-match severity
/// live in that function's doc.
fn row_direction(buy_or_sell: &str) -> Option<&'static str> {
    orders::readback_direction(buy_or_sell)
}

/// Bound a whole OPERATION, not just its individual requests.
///
/// [`ORDER_CLIENT_TIMEOUT`] bounds one HTTP request; it does not bound a
/// multi-request operation, and it specifically does not bound the token mint,
/// which rides `TokenStore`'s own caller-supplied client
/// (`TokenStore::refresh`'s send, `auth.rs`).
/// Every [`ExecutionOps`] method in this module is wrapped in one of these.
///
/// Expiry maps to [`BrokerageError::Network`] deliberately: it is an UNKNOWN
/// OUTCOME, so the order is left open for the next refresh pass rather than
/// concluded.
async fn with_budget<T, F>(budget: Duration, what: &str, fut: F) -> Result<T, BrokerageError>
where
    F: Future<Output = Result<T, BrokerageError>>,
{
    match tokio::time::timeout(budget, fut).await {
        Ok(r) => r,
        Err(_elapsed) => Err(BrokerageError::Network(format!(
            "tradestation options {what} exceeded its {}s total-operation budget -- the \
             per-request timeout ({}s) bounds neither a token mint on TokenStore's own client nor \
             a multi-request operation, so this budget does; outcome UNKNOWN",
            budget.as_secs(),
            ORDER_CLIENT_TIMEOUT.as_secs()
        ))),
    }
}

/// The option cell of the venue's protection axis (declared, never probed):
/// a native bracket at depth 1 with venue-side OCO, and a
/// standalone resting stop.
///
/// - The regular-only session set is a labeled FLOOR, not a measurement: the
///   vendor text is unqualified but the session dimension is unestablished, and
///   under-claiming supervises more, which is the safe direction.
/// - Each class is declared by the adapter that trades it, so this fills
///   `option` alone: the equity cell is
///   [`crate::equity_broker::ts_equity_protection`]'s.
pub fn tradestation_protection() -> ProtectionMatrix {
    ProtectionMatrix {
        option: ProtectionCapability {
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

/// What this adapter trades. Free-standing so the coverage map can read it
/// without a credential, the way [`tradestation_protection`] is read.
pub fn ts_options_capabilities() -> CapabilityMatrix {
    CapabilityMatrix {
        option: AssetCapability {
            trade: true,
            // This adapter is execution-only; option market data comes
            // from `crate::quotes`, not from here.
            data: false,
            multi_leg: true,
            index_underlyings: true,
            // A net-priced DAY or GTC limit group; `multi_leg` says so, no single-leg kind.
            orders: OrderCoverage {
                tifs: vec![TifWord::Day, TifWord::Gtc],
                sessions: SessionSet::regular_only(),
                // `Route` and `AdvancedOptions.AllOrNone`.
                constraints: vec![ConstraintWord::AllOrNone, ConstraintWord::Route],
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

impl ExecutionOps for TsOptionsBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        ts_options_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        tradestation_protection()
    }

    /// Always `None`, for every intent.
    ///
    /// MEASURED: five candidate ref names were tested against the real endpoint
    /// and none was echoed. `OrderConfirmID` -- the one the v2 spec documents
    /// as a duplicate-prevention key -- IS honoured as a dedupe key on v3 but
    /// is **not echoed**. Honoured but never echoed is exactly the combination
    /// that leaves this method at `None`: `expected_ref` exists for guards that
    /// compare a ref the venue ECHOES back, and no `/orders` row carries this
    /// value.
    ///
    /// Downstream consequences: stadium's
    /// ack-time forgery guard needs both sides `Some` and therefore never
    /// fires; reconcile Phase A cannot adopt an order whose ack was lost. The
    /// compensating control is the attribute read-back in
    /// [`TsOptionsBroker::readback_after_uncertain_placement`].
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        None
    }

    /// Two budgets, two clocks, and a submit timeout that still runs the
    /// read-back -- see [`TsOptionsBroker::place_order_with_budgets`].
    fn place_order<'a>(
        &'a self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + 'a>> {
        let intent = intent.clone();
        Box::pin(async move {
            self.place_order_with_budgets(&intent, PLACE_PHASE_BUDGET, PLACE_PHASE_BUDGET)
                .await
        })
    }

    /// The venue's max gain, max loss and breakevens for the legs, placing
    /// nothing: `raw` `{risk_reward, request}`.
    fn preview_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderPreview, BrokerageError>> + Send + '_>> {
        let request = self.risk_reward_body(intent);
        Box::pin(async move {
            let request = request?;
            let url = crate::riskreward::url(self.client.base());
            let answer = self
                .client
                .post_read_json(&url, &request)
                .await
                .and_then(crate::riskreward::decode)
                .map_err(map_err)?;
            Ok(OrderPreview {
                estimated_price: None,
                estimated_cost: None,
                commission: None,
                warnings: vec![
                    "SpreadPrice sign as the order's LimitPrice; unmeasured on the vendor"
                        .to_string(),
                ],
                raw: serde_json::json!({"risk_reward": answer, "request": request}),
            })
        })
    }

    fn order_status<'a>(
        &'a self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + 'a>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            with_budget(READ_OP_BUDGET, "order_status", async move {
                // Zero EXTRA attempts: the refresh pass reads again next time.
                let order = self.locate_order(&order_id, 0).await?;
                self.snapshot_from_order(&order, orders::SnapshotPurpose::PlacementOrTracking)
            })
            .await
        })
    }

    fn orders_since<'a>(
        &'a self,
        _token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + 'a>> {
        let account = account.to_string();
        Box::pin(async move {
            with_budget(
                READ_OP_BUDGET,
                "orders_since",
                self.orders_impl(&account, since),
            )
            .await
        })
    }

    fn positions<'a>(
        &'a self,
        _token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + 'a>>
    {
        let account = account.to_string();
        Box::pin(async move {
            with_budget(READ_OP_BUDGET, "positions", self.positions_impl(&account)).await
        })
    }

    fn cancel_order<'a>(
        &'a self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + 'a>> {
        let url = self.cancel_url(order_id);
        Box::pin(async move {
            with_budget(CANCEL_OP_BUDGET, "cancel_order", async move {
                self.client
                    .delete_json(&url)
                    .await
                    .map(|_| ())
                    .map_err(map_err)
            })
            .await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::OptionRight;
    use taji_plugin::vendor::brokerage::{NetPrice, OrderSource, Side};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// The adapter pointed at a local mock, through the same `cfg(test)` seam
    /// the futures adapter uses. The constructor still built the real
    /// `reqwest::Client`, so these tests exercise the production client's
    /// timeout and redirect policy, not a substitute.
    fn broker_at(server: &MockServer) -> TsOptionsBroker {
        broker().with_test_base(server.uri())
    }

    /// The money-path half of `TsClient::with_transient_retry`'s opt-in contract;
    /// see the twin in `futures_broker` for why the default-client test in `http`
    /// is not enough on its own.
    #[test]
    fn the_order_path_client_never_retries_a_transient_5xx() {
        assert!(
            !broker().client.transient_retry(),
            "only bulk clients opt into sleeping out a gateway timeout -- on an \
             order path that sleep is what makes a placement whose answer was lost \
             unresolvable inside its budget"
        );
    }

    async fn mount(server: &MockServer, m: &str, p: &str, status: u16, body: serde_json::Value) {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server)
            .await;
    }

    const ACCOUNT: &str = "SIM123456M";

    fn seeded_tokens() -> TokenStore {
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        tokens
    }

    fn broker() -> TsOptionsBroker {
        TsOptionsBroker::new(
            "test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            ACCOUNT,
        )
        .expect("builder")
    }

    fn leg(strike: i64, right: OptionRight, side: Side) -> Leg {
        Leg {
            instrument: Instrument::Option {
                root: "SPXW".into(),
                expiry: jiff::civil::date(2026, 8, 21),
                strike: Decimal::from(strike),
                right,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        }
    }

    fn condor(net: NetPrice) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat("seat".into()),
            ref_price: Decimal::from(6900),
            ref_price_asof: taji_plugin::clock::now(),
            kind: OrderKind::Spread {
                legs: vec![
                    leg(6870, OptionRight::Put, Side::Sell),
                    leg(6820, OptionRight::Put, Side::Buy),
                    leg(6970, OptionRight::Call, Side::Sell),
                    leg(7020, OptionRight::Call, Side::Buy),
                ],
                qty: Decimal::ONE,
                net,
                tif: Tif::Day,
                session: EquitySession::Regular,
                constraints: None,
                chase: None,
                exits: vec![],
            },
        }
    }

    /// A condor previews through `riskreward` at the order's signed price and
    /// places nothing.
    #[tokio::test]
    async fn a_condor_preview_is_the_venues_risk_reward() {
        let server = MockServer::start().await;
        let answer = serde_json::json!({"MaxGainIsInfinite": false, "AdjustedMaxGain": "140",
            "MaxLossIsInfinite": false, "AdjustedMaxLoss": "-4860",
            "BreakevenPoints": ["6868.6", "6971.4"]});
        mount(
            &server,
            "POST",
            crate::http::READ_POSTS[0],
            200,
            answer.clone(),
        )
        .await;
        let preview = broker_at(&server)
            .preview_order("t", &condor(NetPrice::Credit(Decimal::new(140, 2))))
            .await
            .unwrap();
        assert_eq!(preview.raw["risk_reward"], answer);
        let sent = &server.received_requests().await.unwrap()[0];
        assert_eq!(sent.url.path(), crate::http::READ_POSTS[0]);
        let body: serde_json::Value = sent.body_json().unwrap();
        assert_eq!(body, preview.raw["request"]);
        assert_eq!(body["SpreadPrice"], serde_json::json!(-1.4));
        assert_eq!(
            body["Legs"][0],
            serde_json::json!({"Symbol": "SPXW 260821P6870", "Quantity": 1, "TradeAction": "SELL"})
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_market_single_leg_or_two_expiries_is_refused_before_any_request() {
        let server = MockServer::start().await;
        let b = broker_at(&server);
        let mut single = condor(NetPrice::Even);
        single.kind = OrderKind::Order {
            instrument: leg(6870, OptionRight::Put, Side::Buy).instrument,
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(PositionIntentEffect::Open),
            constraints: None,
            chase: None,
        };
        let e = b.preview_order("t", &single).await.unwrap_err();
        assert!(e.to_string().contains("riskreward needs a limit"), "{e}");
        let mut calendar = condor(NetPrice::Debit(Decimal::ONE));
        if let OrderKind::Spread { legs, .. } = &mut calendar.kind
            && let Instrument::Option { expiry, .. } = &mut legs[3].instrument
        {
            *expiry = jiff::civil::date(2026, 9, 18);
        }
        let e = b.preview_order("t", &calendar).await.unwrap_err();
        assert!(e.to_string().contains("one expiry"), "{e}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// A net CREDIT is a NEGATIVE `LimitPrice`: sent positive, the venue accepts it at HTTP 200
    /// and prices it as a debit (`orders::net_limit_price`). Every leg goes in `Legs[]` and the
    /// top-level trio is ABSENT: the layout that puts leg 1 on top silently drops it. A closing
    /// leg says `...TOCLOSE`: `...TOOPEN` doubles a condor instead of flattening it. Asserted on
    /// the serialized body, because the guarantee is about what goes on the wire.
    #[test]
    fn a_spreads_wire_body_carries_its_signed_price_every_leg_and_its_route() {
        let credit = || condor(NetPrice::Credit(Decimal::new(140, 2)));
        let mut routed = credit();
        if let OrderKind::Spread { constraints, .. } = &mut routed.kind {
            *constraints = Some(taji_plugin::vendor::brokerage::Constraints {
                route: Some("CBOE".into()),
                all_or_none: true,
                ..Default::default()
            });
        }
        let mut closing = condor(NetPrice::Debit(Decimal::ONE));
        if let OrderKind::Spread { legs, .. } = &mut closing.kind {
            for l in legs.iter_mut() {
                l.effect = Some(PositionIntentEffect::Close);
            }
        }
        let ko_leg = |strike, side| Leg {
            instrument: Instrument::Option {
                root: "KO".into(),
                expiry: jiff::civil::date(2026, 10, 16),
                strike: Decimal::from(strike),
                right: OptionRight::Call,
            },
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        };
        let mut ko = condor(NetPrice::Debit(Decimal::new(10, 2)));
        if let OrderKind::Spread { legs, .. } = &mut ko.kind {
            *legs = vec![ko_leg(88, Side::Buy), ko_leg(89, Side::Sell)];
        }
        let mut ratio = ko.clone();
        if let OrderKind::Spread { legs, qty, .. } = &mut ratio.kind {
            legs[1].ratio = 2;
            *qty = Decimal::TWO;
        }
        let is = |text: &str| Some(serde_json::json!(text));
        for (case, intent, legs, expected) in [
            (
                "a credit",
                credit(),
                4,
                vec![
                    ("/LimitPrice", is("-1.4")),
                    ("/Route", is(orders::ROUTE)),
                    ("/AdvancedOptions", None),
                ],
            ),
            (
                "a debit",
                condor(NetPrice::Debit(Decimal::new(140, 2))),
                4,
                vec![("/LimitPrice", is("1.4"))],
            ),
            (
                "the legs",
                condor(NetPrice::Credit(Decimal::ONE)),
                4,
                vec![
                    ("/Symbol", None),
                    ("/Quantity", None),
                    ("/TradeAction", None),
                    ("/Legs/0/Symbol", is("SPXW 260821P6870")),
                    ("/Legs/0/TradeAction", is("SELLTOOPEN")),
                    ("/Legs/1/TradeAction", is("BUYTOOPEN")),
                ],
            ),
            (
                "closing",
                closing,
                4,
                vec![
                    ("/Legs/0/TradeAction", is("SELLTOCLOSE")),
                    ("/Legs/1/TradeAction", is("BUYTOCLOSE")),
                ],
            ),
            (
                "routed, all or none",
                routed,
                4,
                vec![
                    ("/Route", is("CBOE")),
                    (
                        "/AdvancedOptions",
                        Some(serde_json::json!({"AllOrNone": true})),
                    ),
                ],
            ),
            (
                "a standard equity root",
                ko,
                2,
                vec![
                    ("/Legs/0/Symbol", is("KO 261016C88")),
                    ("/Legs/1/Symbol", is("KO 261016C89")),
                ],
            ),
            (
                "two of a 1:2 ratio",
                ratio,
                2,
                vec![("/Legs/0/Quantity", is("2")), ("/Legs/1/Quantity", is("4"))],
            ),
        ] {
            let undeclared = ts_options_capabilities()
                .option
                .orders
                .missing(&intent.kind);
            assert!(undeclared.is_empty(), "{case}: sends {undeclared:?}");
            let body = serde_json::to_value(broker().build_request(&intent).unwrap()).unwrap();
            assert_eq!(body["Legs"].as_array().unwrap().len(), legs, "{case}");
            for (at, value) in expected {
                assert_eq!(body.pointer(at), value.as_ref(), "{case}: {at}");
            }
        }
    }

    /// A future at market: not a kind this adapter places.
    fn future_intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: ACCOUNT.into(),
            source: OrderSource::Seat("seat".into()),
            ref_price: Decimal::from(100),
            ref_price_asof: taji_plugin::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 9,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(taji_plugin::vendor::brokerage::Exec::Market),
                exits: vec![],
                tif: Tif::Ioc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    /// An adjusted root (`AAPL7`) has no OCC series root this tree can spell. A TIF this adapter
    /// has not measured is never downgraded to DAY -- an unfilled condor behaves differently
    /// overnight under each.
    #[test]
    fn an_intent_this_adapter_cannot_send_as_asked_is_unsupported() {
        let mut adjusted = condor(NetPrice::Credit(Decimal::ONE));
        if let OrderKind::Spread { legs, .. } = &mut adjusted.kind {
            for leg in legs {
                if let Instrument::Option {
                    root: underlying, ..
                } = &mut leg.instrument
                {
                    *underlying = "AAPL7".into();
                }
            }
        }
        let mut ioc = condor(NetPrice::Credit(Decimal::ONE));
        if let OrderKind::Spread { tif, .. } = &mut ioc.kind {
            *tif = Tif::Ioc;
        }
        let mut futures = condor(NetPrice::Debit(Decimal::ONE));
        if let OrderKind::Spread { legs, .. } = &mut futures.kind {
            legs.truncate(2);
            for (leg, month) in legs.iter_mut().zip([9, 12]) {
                leg.instrument = Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month,
                };
            }
        }
        for (case, intent, words) in [
            (
                "an adjusted root",
                adjusted,
                ["AAPL7", "no OCC series root"],
            ),
            (
                "a future",
                future_intent(),
                ["place_order", "requires an option spread"],
            ),
            (
                "a spread of futures",
                futures,
                ["trades options", "is not one"],
            ),
            (
                "an unmeasured TIF",
                ioc,
                ["Ioc", "unmeasured on this venue"],
            ),
        ] {
            let err = broker().build_request(&intent).unwrap_err();
            assert!(
                matches!(err, BrokerageError::Unsupported(_)),
                "{case}: got {err:?}"
            );
            for word in words {
                assert!(err.to_string().contains(word), "{case}: {err}");
            }
        }
    }

    /// Measured: v3 honours no caller-supplied ref, so the guards that need
    /// one must be told so rather than handed a plausible id.
    #[test]
    fn expected_ref_is_none_even_for_the_kind_this_adapter_places() {
        for (case, intent) in [
            ("a condor", condor(NetPrice::Credit(Decimal::ONE))),
            ("a future", future_intent()),
        ] {
            assert!(broker().expected_ref(&intent).is_none(), "{case}");
        }
    }

    #[test]
    fn broker_id_is_never_the_reserved_sim_marker() {
        assert_eq!(broker().broker_id(), "tradestation_options");
        assert_ne!(broker().broker_id(), "sim");
        let caps = broker().capabilities();
        assert!(caps.option.trade && caps.option.multi_leg && caps.option.index_underlyings);
        assert!(!caps.future.trade && !caps.equity.trade);
    }

    /// A refusal that arrives as HTTP 200 must never be read as an ack, even
    /// though it carries a real OrderID.
    #[test]
    fn a_two_hundred_carrying_an_order_error_is_a_rejection() {
        let refused = serde_json::json!({"Orders":[{
            "Error": "FAILED",
            "Message": "Order failed. Reason: Only GTC/GTC+/GTD/GTD+ orders when markets are closed",
            "OrderID": "100000017"}]});
        let (_, reason) = orders::placement_rejection(&refused).expect("a refusal");
        assert!(reason.contains("FAILED"), "{reason}");
        // And the id is still there -- which is exactly why the check has to
        // run before the id is trusted.
        assert_eq!(orders::find_order_id(&refused), Some("100000017"));

        let accepted = serde_json::json!({"Orders":[{"OrderID": "1"}]});
        assert!(orders::placement_rejection(&accepted).is_none());
    }

    // ------------------------------------------------- transport fail-closed --

    /// The `ExecutionOps::positions` contract: a failed venue query is `Err`, never `Ok(vec![])`,
    /// which is an AFFIRMATIVELY flat account's alone (a phantom-flat snapshot synthesizes a
    /// fabricated sell fill per held leg). A call for another account is refused, not answered
    /// from the one this instance holds.
    #[tokio::test]
    async fn positions_are_this_accounts_alone_and_empty_only_when_the_venue_affirms_flat() {
        for (status, body, read) in [
            (
                200,
                serde_json::json!({"Errors": [], "Positions": []}),
                Some(vec![]),
            ),
            (
                500,
                serde_json::json!({"Error": "InternalError", "Message": "boom"}),
                None,
            ),
        ] {
            let server = MockServer::start().await;
            mount(
                &server,
                "GET",
                &format!("/v3/brokerage/accounts/{ACCOUNT}/positions"),
                status,
                body,
            )
            .await;
            let broker = broker_at(&server);
            assert!(
                broker.positions("t", "SOMEONE-ELSE").await.is_err(),
                "HTTP {status}"
            );
            assert_eq!(
                broker.positions("t", ACCOUNT).await.ok(),
                read,
                "HTTP {status}"
            );
        }
    }

    /// `orders_since` reads BOTH lists and must fail if EITHER half fails: a
    /// condor placed moments ago may already be closed, so a caller that
    /// silently tolerated a dead historical read would call a filled order
    /// invisible.
    #[tokio::test]
    async fn orders_since_fails_closed_when_either_half_fails() {
        for (open_status, hist_status) in [(500, 200), (200, 500)] {
            let server = MockServer::start().await;
            mount(
                &server,
                "GET",
                &format!("/v3/brokerage/accounts/{ACCOUNT}/orders"),
                open_status,
                serde_json::json!({"Errors": [], "Orders": []}),
            )
            .await;
            mount(
                &server,
                "GET",
                &format!("/v3/brokerage/accounts/{ACCOUNT}/historicalorders"),
                hist_status,
                serde_json::json!({"Errors": [], "Orders": []}),
            )
            .await;
            let since = "2026-08-02T00:00:00Z".parse().unwrap();
            assert!(
                broker_at(&server)
                    .orders_since("t", ACCOUNT, since)
                    .await
                    .is_err(),
                "open={open_status} hist={hist_status} must fail closed"
            );
        }
    }

    /// A token fetch that fails before the POST leaves placed nothing: it
    /// answers `NotSent`, never the `Network` stadium reads as maybe live.
    #[tokio::test]
    async fn a_place_whose_token_fetch_fails_is_not_sent() {
        let server = MockServer::start().await;
        let b = TsOptionsBroker::new(
            "test",
            Env::Sim,
            crate::unreachable_signin(),
            Arc::new(RateLimits::new()),
            ACCOUNT,
        )
        .expect("builder")
        .with_test_base(server.uri());
        let err = b
            .place_order("token", &condor(NetPrice::Credit(Decimal::ONE)))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        assert!(err.to_string().contains("NO ORDER WAS PLACED"), "{err}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn place_does_not_follow_a_redirect() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order("token", &condor(NetPrice::Credit(Decimal::ONE)))
            .await
            .unwrap_err();
        let reqs = server.received_requests().await.unwrap();
        let posts = reqs.iter().filter(|r| r.method.as_str() == "POST").count();
        assert_eq!(posts, 1, "{reqs:?}");
        assert!(format!("{err:?}").contains("307"), "{err:?}");
    }

    // ------------------------------------------------ OrderConfirmID dedupe --

    /// The critical direction: a 2xx-with-`Orders[0]
    /// .Error` refusal is the ONE shape that would double a LIVE order if it
    /// were ever retried (the venue already made a definite decision), so it
    /// must never trigger a retry -- proved by counting the actual POSTs the
    /// mock server received, not by inspecting the outcome.
    ///
    /// A refusal, a duplicate's words or not, whose rejected row cannot be read
    /// cannot say whether an original is live: unconfirmed, never rejected.
    #[tokio::test]
    async fn a_refusal_whose_lookup_cannot_decide_is_unconfirmed_and_never_retried() {
        for message in [
            "insufficient buying power",
            "OrderConfirmID must be unique and no longer than 22 characters",
        ] {
            let server = MockServer::start().await;
            mount_post_ok(
                &server,
                serde_json::json!({"Orders": [{
                    "Error": "FAILED",
                    "Message": message,
                    "OrderID": "965300001"}]}),
            )
            .await;
            // Deliberately no GET mock: the rejected-row lookup 404s immediately
            // (unmounted), so the refusal cannot be decided.
            let err = broker_at(&server)
                .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
                .await
                .unwrap_err();
            assert_eq!(
                post_count(&server).await,
                1,
                "{message}: a 2xx refusal must NEVER be retried -- retrying it risks a genuine \
                 second condor"
            );
            assert!(
                matches!(err, BrokerageError::AckedUnconfirmed(_)),
                "{message}: got {err:?}"
            );
            assert!(
                err.to_string().contains("its row 965300001 was not found"),
                "{message}: undecided by the lookup, not by a spent budget: {err}"
            );
        }
    }

    /// A POST that times out may have landed: it is read back, never sent
    /// again. A resend's dedupe is measured on SIM alone.
    #[tokio::test]
    async fn a_transport_failure_sends_the_place_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(ORDER_CLIENT_TIMEOUT + Duration::from_secs(1))
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "1"}]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        mount_open_orders(&server, serde_json::json!([])).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let broker = broker_at(&server);
        let intent = condor(NetPrice::Credit(Decimal::ONE));
        let place = broker.place_order_with_budgets(
            &intent,
            Duration::from_secs(30),
            Duration::from_secs(10),
        );
        // The POST's client timeout passes at once, the POST having landed.
        let time_out = async {
            while post_count(&server).await == 0 {
                tokio::task::yield_now().await;
            }
            tokio::time::pause();
            tokio::time::advance(ORDER_CLIENT_TIMEOUT).await;
            tokio::time::resume();
        };
        let (out, ()) = tokio::join!(place, time_out);
        assert!(matches!(out, Err(BrokerageError::Provider(_))), "{out:?}");
        assert_eq!(post_count(&server).await, 1, "{out:?}");
    }

    /// What the mock server received, not the struct: every leg in `Legs[]`, a negative (credit)
    /// limit, no top-level trio, and the `OrderConfirmID` whose derivation
    /// `orders::tests::order_confirm_id_*` prove in isolation, byte for byte.
    #[tokio::test]
    async fn the_posted_body_is_the_measured_layout_under_the_intents_confirm_id() {
        for (asked, duration) in [(Tif::Day, "DAY"), (Tif::Gtc, "GTC")] {
            let server = MockServer::start().await;
            mount_post_ok(
                &server,
                serde_json::json!({"Orders": [{"OrderID": "1", "Message": "ok"}]}),
            )
            .await;
            let mut intent = condor(NetPrice::Credit(Decimal::new(140, 2)));
            if let OrderKind::Spread { tif, .. } = &mut intent.kind {
                *tif = asked;
            }
            let _ = broker_at(&server).place_order("t", &intent).await;
            let reqs = server.received_requests().await.expect("a request log");
            let post = reqs
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .expect("a POST was sent");
            let posted: serde_json::Value = post.body_json().unwrap();
            assert_eq!(posted["LimitPrice"], "-1.4", "{duration}");
            assert_eq!(posted["Legs"].as_array().unwrap().len(), 4, "{duration}");
            assert_eq!(posted["OrderType"], "Limit", "{duration}");
            assert_eq!(posted["TimeInForce"]["Duration"], duration);
            assert!(
                posted.get("Symbol").is_none(),
                "{duration}: a top-level Symbol drops a leg"
            );
            let sent_id = posted["OrderConfirmID"]
                .as_str()
                .expect("OrderConfirmID must be present");
            assert_eq!(sent_id.len(), 22, "{sent_id:?}");
            assert_eq!(
                sent_id,
                orders::order_confirm_id(*intent.intent_id.as_bytes()),
                "the sent id must be the DETERMINISTIC function of intent_id, not a random one"
            );
        }
    }

    /// The end-to-end recovery path: a refusal whose rejected-attempt row's
    /// `RejectReason` matches `orders::duplicate_order_id`'s exact measured
    /// shape adopts the ORIGINAL order rather than reporting an error. Uses
    /// the real captured `RejectReason` string.
    #[tokio::test]
    async fn a_duplicate_confirm_id_refusal_adopts_the_original_order() {
        let server = MockServer::start().await;
        // The POST returns a refusal, carrying the REJECTED ATTEMPT's own id
        // (100000035) -- never the original's, matching the measured
        // immediate-response shape.
        mount(
            &server,
            "POST",
            "/v3/orderexecution/orders",
            200,
            serde_json::json!({"Orders": [{
                "Error": "FAILED",
                "Message": "Order failed. OrderConfirmID must be unique and no longer than 22 characters.",
                "OrderID": "100000035"}]}),
        )
        .await;
        let leg_row = |sym: &str, dir: &str| serde_json::json!({"Symbol": sym, "BuyOrSell": dir, "ExecQuantity": "0", "QuantityOrdered": "1"});
        let legs = serde_json::json!([
            leg_row("SPXW 260821P6870", "Sell"),
            leg_row("SPXW 260821P6820", "Buy"),
            leg_row("SPXW 260821C6970", "Sell"),
            leg_row("SPXW 260821C7020", "Buy"),
        ]);
        mount_open_orders(
            &server,
            serde_json::json!([
                {
                    "OrderID": "100000035",
                    "Status": "REJ",
                    "OpenedDateTime": "2026-08-03T16:12:33Z",
                    "ClosedDateTime": "2026-08-03T16:12:33Z",
                    "RejectReason": "duplicate order [100000034]",
                    "Legs": legs,
                },
                {
                    "OrderID": "100000034",
                    "Status": "ACK",
                    "OpenedDateTime": "2026-08-03T16:12:30Z",
                    "LimitPrice": "-40",
                    "Legs": legs,
                },
            ]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let snap = broker_at(&server)
            .place_order("t", &condor(NetPrice::Credit(Decimal::from(40))))
            .await
            .expect("a duplicate refusal must ADOPT the original order, not error");
        assert_eq!(
            snap.order_id, "100000034",
            "must adopt the ORIGINAL, never the rejected attempt's own id"
        );
        assert_eq!(snap.native_id.as_deref(), Some("100000034"));
        assert_eq!(
            snap.state, "ack",
            "ACK is non-terminal and lowercases (orders::normalize_state)"
        );
    }

    /// The safety rail on the recovery path, end to end through the real
    /// `ExecutionOps` surface: a refusal that arrives as HTTP 200 carrying a
    /// real OrderID, whose rejected-attempt row's `RejectReason` does NOT parse
    /// as a duplicate, must report `OrderRejected` -- never silently adopt an
    /// unrelated order, and never silently succeed.
    #[tokio::test]
    async fn a_refusal_that_is_not_a_duplicate_still_reports_rejected() {
        for (id, reason) in [
            (
                "100000017",
                "Only GTC/GTC+/GTD/GTD+ orders when markets are closed",
            ),
            ("965300002", "insufficient buying power"),
        ] {
            let server = MockServer::start().await;
            mount_post_ok(
                &server,
                serde_json::json!({"Orders": [{
                    "Error": "FAILED",
                    "Message": format!("Order failed. Reason: {reason}"),
                    "OrderID": id}]}),
            )
            .await;
            mount_open_orders(
                &server,
                serde_json::json!([{
                    "OrderID": id,
                    "Status": "REJ",
                    "OpenedDateTime": "2026-08-03T16:12:33Z",
                    "ClosedDateTime": "2026-08-03T16:12:33Z",
                    "RejectReason": reason,
                    "Legs": [],
                }]),
            )
            .await;
            mount_historical_orders(&server, serde_json::json!([])).await;
            let err = broker_at(&server)
                .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
                .await
                .expect_err("a refusal must not be an Ok placement");
            assert!(
                matches!(err, BrokerageError::OrderRejected(_)),
                "{reason}: got {err:?}"
            );
            assert!(format!("{err}").contains(reason), "{reason}: {err}");
        }
    }

    // ------------------------------------------------- shared row fixtures --

    /// A whole-second RFC 3339 stamp, the granularity every measured
    /// `OpenedDateTime` uses.
    fn stamp(ts: jiff::Timestamp) -> String {
        jiff::Timestamp::from_second(ts.as_second())
            .unwrap()
            .to_string()
    }

    fn now_stamp() -> String {
        stamp(taji_plugin::clock::now())
    }

    fn ago(days: i64) -> jiff::Timestamp {
        taji_plugin::clock::now()
            .saturating_sub(jiff::SignedDuration::from_hours(days * 24))
            .unwrap()
    }

    /// One leg row in the measured shape -- including the `OpenOrClose` key this
    /// crate does not decode (see `matches_placement`'s doc).
    fn leg_row(symbol: &str, side: &str, px: &str) -> serde_json::Value {
        serde_json::json!({
            "AssetType": "STOCKOPTION", "BuyOrSell": side, "ExecQuantity": "1",
            "ExecutionPrice": px, "OpenOrClose": "Open", "QuantityOrdered": "1",
            "Symbol": symbol,
        })
    }

    /// A filled 4-leg condor whose legs match exactly what `condor()` sends --
    /// same symbols, same quantities, same directions.
    ///
    /// `LimitPrice` is `"-1"`, the signed net `condor(NetPrice::Credit(ONE))`
    /// sends (`net_limit_price`). It carries the key because every MEASURED
    /// multi-leg row does (`"-40"`, `"-0.05"`), and the read-back compares it.
    fn condor_row(order_id: &str, opened: &str) -> serde_json::Value {
        serde_json::json!({
            "OrderID": order_id, "Status": "FLL", "Spread": "IronCondor",
            "OpenedDateTime": opened, "ClosedDateTime": opened, "FilledPrice": "-1.4",
            "LimitPrice": "-1",
            "Legs": [
                leg_row("SPXW 260821P6870", "Sell", "10"),
                leg_row("SPXW 260821P6820", "Buy", "1"),
                leg_row("SPXW 260821C6970", "Sell", "1"),
                leg_row("SPXW 260821C7020", "Buy", "0.5"),
            ],
        })
    }

    /// One walk rung's `/orders` row. Every entry rung of a limit-price walk
    /// carries the SAME four OCC symbols, quantities and directions, so the
    /// only per-rung difference on the wire is `LimitPrice`.
    ///
    /// The leg multiset `condor_row` carries is not invented: it is exactly the
    /// one on measured rows `100000017` / `100000018` / `100000019` -- three
    /// real placements with identical legs and `LimitPrice` `"-1"`, `"-40"`,
    /// `"-40"`. `100000019` is the id used as rung n-1 below.
    fn rung_row(
        order_id: &str,
        status: &str,
        limit_price: &str,
        opened: &str,
    ) -> serde_json::Value {
        let mut row = condor_row(order_id, opened);
        row["Status"] = serde_json::json!(status);
        row["LimitPrice"] = serde_json::json!(limit_price);
        row
    }

    /// A stamp `secs` seconds before now -- inside `READBACK_SKEW_TOLERANCE`
    /// (5s) for the values these tests use.
    fn secs_ago(secs: i64) -> String {
        stamp(
            taji_plugin::clock::now()
                .saturating_sub(jiff::SignedDuration::from_secs(secs))
                .unwrap(),
        )
    }

    async fn mount_open_orders(server: &MockServer, orders: serde_json::Value) {
        mount(
            server,
            "GET",
            &format!("/v3/brokerage/accounts/{ACCOUNT}/orders"),
            200,
            serde_json::json!({"Errors": [], "Orders": orders}),
        )
        .await;
    }

    /// `/historicalorders` is mounted EMPTY in the read-back tests below rather
    /// than left unmounted. The read-back's window is `now - 10 min`, which is
    /// inside today on all but ~10 minutes of the ET day, and `historical_since_param`
    /// skips the historical half for a window inside today -- so leaving it
    /// unmounted would make those tests pass for 23h50m and 404 for the other
    /// ten minutes. An empty mount is time-of-day independent and asserts
    /// nothing either way about which endpoint served the row.
    async fn mount_historical_orders(server: &MockServer, orders: serde_json::Value) {
        mount(
            server,
            "GET",
            &format!("/v3/brokerage/accounts/{ACCOUNT}/historicalorders"),
            200,
            serde_json::json!({"Errors": [], "Orders": orders}),
        )
        .await;
    }

    async fn mount_post_ok(server: &MockServer, body: serde_json::Value) {
        mount(server, "POST", "/v3/orderexecution/orders", 200, body).await;
    }

    async fn since_params_sent(server: &MockServer) -> Vec<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter_map(|r| {
                r.url
                    .query_pairs()
                    .find(|(k, _)| k == "since")
                    .map(|(_, v)| v.into_owned())
            })
            .collect()
    }

    async fn post_count(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .count()
    }

    // ------------------------------------- the 730-day lookback clamp --

    /// The behavioural half: what actually reaches the vendor's
    /// query string. Stadium's callers pass the Unix epoch; un-clamped that is
    /// `since=1970-01-01T00:00:00Z`, which the vendor answers `400 "Date is out
    /// of range. The maximum lookback is 730 calendar days"` (measured). A 400
    /// is not recoverable (`error.rs`, `TsError::is_recoverable`), so it maps to
    /// `Provider`, propagates through the boot `?`, and THE NODE EXITS -- and
    /// permanently, because the epoch never becomes younger than 730 days.
    #[tokio::test]
    async fn orders_since_never_puts_an_out_of_range_since_on_the_wire() {
        let server = MockServer::start().await;
        mount_open_orders(&server, serde_json::json!([])).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        broker_at(&server)
            .orders_since("t", ACCOUNT, epoch)
            .await
            .expect("a flat account must boot");

        let sent = since_params_sent(&server).await;
        assert_eq!(sent.len(), 1, "exactly one historicalorders GET: {sent:?}");
        let sent: jiff::Timestamp = sent[0].parse().expect("a parseable since");
        assert_ne!(sent, epoch, "the epoch must never reach the query string");
        let vendor_edge = taji_plugin::clock::now()
            .saturating_sub(jiff::SignedDuration::from_hours(
                VENDOR_MAX_LOOKBACK_DAYS * 24,
            ))
            .unwrap();
        assert!(
            sent > vendor_edge,
            "{sent} must be inside the vendor's measured {VENDOR_MAX_LOOKBACK_DAYS}-day cap \
             ({vendor_edge})"
        );
        // And clamped to ~729 days, not to something arbitrarily recent that
        // would narrow the reconcile window further than the vendor forces.
        let floor = taji_plugin::clock::now()
            .saturating_sub(jiff::SignedDuration::from_hours(729 * 24))
            .unwrap();
        assert!(
            sent.duration_since(floor).abs() < jiff::SignedDuration::from_secs(60),
            "expected ~729 days back, got {sent} against {floor}"
        );
    }

    // ------------------------------------------- operation budgets --

    #[test]
    fn the_total_operation_budgets_are_pinned() {
        assert_eq!(READ_OP_BUDGET, Duration::from_secs(25));
    }

    /// `ORDER_CLIENT_TIMEOUT` bounds ONE request and NOT the
    /// token mint, which POSTs on `TokenStore`'s own caller-supplied client
    /// (`TokenStore::refresh`'s send in `auth.rs`). A mint that connects and
    /// never answers is therefore
    /// an unbounded wait inside stadium's sequential actor -- at 15:58 ET, an
    /// unmanaged 0DTE spread.
    ///
    /// A `pending()` future is exactly that hang: nothing about it can ever
    /// complete, so only a total-operation budget can end it. The paused clock
    /// makes the real 25s/8s constants testable in microseconds.
    #[tokio::test(start_paused = true)]
    async fn every_read_and_cancel_budget_bounds_a_future_that_never_completes() {
        for (budget, what) in [
            (READ_OP_BUDGET, "order_status"),
            (READ_OP_BUDGET, "orders_since"),
            (READ_OP_BUDGET, "positions"),
            (CANCEL_OP_BUDGET, "cancel_order"),
        ] {
            let hung = std::future::pending::<Result<(), BrokerageError>>();
            let err = with_budget(budget, what, hung)
                .await
                .expect_err("the budget must fire");
            assert!(
                matches!(err, BrokerageError::Network(_)),
                "{what}: got {err:?}"
            );
            let msg = format!("{err}");
            assert!(
                msg.contains(what),
                "the budget error must name the operation: {msg}"
            );
            assert!(msg.contains("outcome UNKNOWN"), "{msg}");
        }
    }

    /// The other half of the same contract: a budget that is NOT exceeded
    /// returns the inner result untouched.
    #[tokio::test]
    async fn a_budget_that_is_not_exceeded_returns_the_inner_result() {
        let ok = with_budget(READ_OP_BUDGET, "positions", async {
            Ok::<_, BrokerageError>(7)
        })
        .await
        .unwrap();
        assert_eq!(ok, 7);
    }

    // ------------------------------- read-back GET failure preserves cause --

    /// The read-back's own GET failing must not discard the placement cause:
    /// a filled spread must never surface as only `provider: tradestation 400:
    /// ...` with nothing saying an order might exist. This test uses a 500,
    /// because any 5xx, auth failure or transport error has the same shape
    /// through a bare `?`.
    #[tokio::test]
    async fn a_read_back_get_failure_preserves_the_placement_cause() {
        let server = MockServer::start().await;
        // A 2xx whose body will not decode: `post_json` checks 2xx BEFORE
        // parsing, so the vendor ACCEPTED this order.
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
            .mount(&server)
            .await;
        mount(
            &server,
            "GET",
            &format!("/v3/brokerage/accounts/{ACCOUNT}/orders"),
            500,
            serde_json::json!({"Error": "InternalError", "Message": "boom"}),
        )
        .await;

        let err = broker_at(&server)
            .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
            .await
            .expect_err("the read-back could not run, so nothing is confirmed");
        let msg = format!("{err}");
        assert!(
            msg.contains("the order WAS accepted"),
            "the placement cause must survive the read-back's own failure: {msg}"
        );
        assert!(
            msg.contains("the read-back's own GET also failed"),
            "the error must say WHY it could not be resolved: {msg}"
        );
        assert!(msg.contains("reconcile will settle it"), "{msg}");
        assert_eq!(
            post_count(&server).await,
            1,
            "a failed read-back must never re-POST"
        );
    }

    // ------------------------------------- submit timeout still resolves --

    /// The load-bearing half: a submit-budget expiry AFTER the POST
    /// left the process must (a) say the order may be live and (b) still RUN the
    /// read-back -- the documented compensating control for
    /// `expected_ref() == None` -- on exactly the path that needs it most.
    ///
    /// Where the read-back finds the order, the placement resolves to `Ok`
    /// despite the timeout: a real, confirmed, journalable `OrderSnapshot`
    /// instead of an orphan. Where it finds NOTHING, the error must say more than
    /// "the placement POST exceeded its budget", which cannot be told apart from
    /// a token mint that stalled before anything was sent -- and those demand
    /// opposite responses.
    #[tokio::test]
    async fn a_submit_timeout_is_read_back_and_unmatched_says_the_order_may_be_live() {
        for (case, open, expected) in [
            (
                "the order is listed",
                serde_json::json!([condor_row("100000021", &now_stamp())]),
                Ok(("100000021", "filled")),
            ),
            (
                "nothing is listed",
                serde_json::json!([]),
                Err(["MAY BE LIVE", "Do NOT resend", "reconcile will settle it"]),
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v3/orderexecution/orders"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_delay(Duration::from_millis(400))
                        .set_body_json(serde_json::json!({"Orders": [{"OrderID": "100000021"}]})),
                )
                .mount(&server)
                .await;
            mount_open_orders(&server, open).await;
            mount_historical_orders(&server, serde_json::json!([])).await;

            let placed = broker_at(&server)
                .place_order_with_budgets(
                    &condor(NetPrice::Credit(Decimal::ONE)),
                    Duration::from_millis(50),
                    Duration::from_secs(10),
                )
                .await;
            assert_eq!(
                post_count(&server).await,
                1,
                "{case}: resolution is a QUERY, never a retry"
            );
            match expected {
                Ok((id, state)) => {
                    let snap = placed.expect(case);
                    assert_eq!(snap.order_id, id, "{case}");
                    assert_eq!(snap.state, state, "{case}");
                }
                Err(words) => {
                    let msg = placed
                        .expect_err("zero matches is not proof the order did not land")
                        .to_string();
                    for word in words {
                        assert!(msg.contains(word), "{case}: {msg}");
                    }
                }
            }
        }
    }

    /// A place whose POST goes unanswered and whose read-back then outlives its
    /// own budget may have placed an order: `AckedUnconfirmed`, which stadium
    /// answers as an ambiguous submit, never `Network`, which reads as FAILED.
    #[tokio::test]
    async fn a_place_whose_budgets_expire_with_the_post_unanswered_is_acked_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(2))
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "100000021"}]})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(2))
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        let err = broker_at(&server)
            .place_order_with_budgets(
                &condor(NetPrice::Credit(Decimal::ONE)),
                Duration::from_millis(100),
                Duration::from_millis(200),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "{err:?}"
        );
    }

    // NOTE on the third `PlaceProgress` state: there is deliberately NO test for
    // `PlaceProgress::NotSent` here, and the reason is recorded on the variant
    // itself rather than encoded as a test that could not be honest. With a
    // seeded token nothing in `place_submit` suspends before `reqwest`'s
    // `send()`, and `tokio::time::timeout` polls its future once before checking
    // the deadline -- so even a ZERO budget races the POST rather than landing on
    // `NotSent`, and which side of that race wins depends on machine load. A test
    // asserting either outcome would be flaky, and a flaky test on a money path
    // is worse than a documented gap. Both race outcomes are sound
    // (`Err(Provider(4xx))` = definite non-placement; the timeout arm =
    // "MAY BE LIVE"), which is the property that actually matters and which
    // `a_submit_timeout_is_read_back_and_unmatched_says_the_order_may_be_live`
    // pins deterministically.

    // ------------------------------------------- the Route echo check --

    /// A MISMATCHED route echo is fatal: route values are silently coerced
    /// server-side, so a mismatched echo means this crate no longer knows
    /// where a 4-leg spread routed.
    ///
    /// The acked `OrderID` must be INSIDE the error: the order is live at the
    /// venue, `expected_ref()` is `None`, and losing the id with the refusal is
    /// the futures adapter's own orphan hazard (reconcile Phase A
    /// cannot adopt it).
    #[tokio::test]
    async fn a_mismatched_route_echo_is_fatal_and_keeps_the_live_order_id() {
        let server = MockServer::start().await;
        mount_post_ok(
            &server,
            serde_json::json!({"Orders": [{"OrderID": "100000021", "Routing": "CBOE"}]}),
        )
        .await;
        mount_open_orders(&server, serde_json::json!([])).await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let err = broker_at(&server)
            .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
            .await
            .expect_err("an echo that is not what was sent means the route is unknown");
        let msg = format!("{err}");
        assert!(
            msg.contains("CBOE"),
            "the refusal must name what came back: {msg}"
        );
        assert!(
            msg.contains("100000021"),
            "and MUST carry the live order's id: {msg}"
        );
        assert!(msg.contains("reconcile will settle it"), "{msg}");
        assert_eq!(
            post_count(&server).await,
            1,
            "still exactly one POST, never a retry"
        );
    }

    /// The POST's `OrderID` is the answer: no confirming GET. An ABSENT echo stays a WARNING:
    /// no captured or documented placement success body carries a route key, so refusing would
    /// refuse EVERY successful placement. See `TsOptionsBroker::check_route_echo`.
    #[tokio::test]
    async fn a_place_replies_on_the_post_whether_it_echoes_the_route_sent_or_none() {
        for (case, order) in [
            (
                "the documented success body",
                serde_json::json!({"Message": "Sending order to route.", "OrderID": "100000021"}),
            ),
            (
                "the route sent",
                serde_json::json!({"OrderID": "100000021", "Routing": orders::ROUTE}),
            ),
            ("an id alone", serde_json::json!({"OrderID": "100000021"})),
        ] {
            let server = MockServer::start().await;
            mount_post_ok(&server, serde_json::json!({"Orders": [order]})).await;
            let snap = broker_at(&server)
                .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
                .await
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(post_count(&server).await, 1, "{case}");
            assert!(
                server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .all(|r| r.method.as_str() == "POST"),
                "{case}: no confirming GET"
            );
            assert_eq!(snap.order_id, "100000021", "{case}");
            assert!(snap.cancelable, "{case}: an acked order is working");
        }
    }

    // --------------------------------- orders_since dedupe + window --

    /// `/orders` and `/historicalorders` can both carry the same
    /// row (the split is by DAY, not by open-vs-closed), so a bare chain would
    /// deliver it twice to reconcile; and a bare chain would also return rows
    /// OLDER than `since`, contradicting the method's own name.
    #[tokio::test]
    async fn orders_since_dedupes_and_honours_its_window() {
        let server = MockServer::start().await;
        let inside = condor_row("111", &stamp(ago(2)));
        let also_inside = condor_row("222", &stamp(ago(1)));
        let before_window = condor_row("333", &stamp(ago(10)));
        // 111 appears in BOTH halves -- the duplicate case.
        mount_open_orders(&server, serde_json::json!([inside, also_inside])).await;
        mount_historical_orders(
            &server,
            serde_json::json!([condor_row("111", &stamp(ago(2))), before_window]),
        )
        .await;

        let snaps = broker_at(&server)
            .orders_since("t", ACCOUNT, ago(3))
            .await
            .unwrap();
        let ids: Vec<&str> = snaps.iter().map(|s| s.order_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["111", "222"],
            "111 must appear ONCE (deduped) and 333 must be outside the window"
        );
    }

    /// An undecodable row fails the WHOLE `orders_since` pass, never a silent
    /// skip. `Ok(vec)` is stadium's licence to believe the vec is complete, and
    /// this adapter cannot tell which orders are ours (`expected_ref()` is
    /// `None`), so the row dropped could be the live spread nobody then owns.
    ///
    /// The window filter ALWAYS keeps its `?` on an unreadable
    /// `OpenedDateTime`; the read-back's matcher takes the same input but
    /// refuses only a row no other field has excluded (see
    /// `an_unreadable_open_stamp_is_a_refusal_once_every_other_field_matches`).
    /// Here there is no "other field" to fall back on: this row IS the
    /// reconcile view, not a candidate being tested against one.
    ///
    /// The refusal names the row: the `OrderID` AND the field that could not be
    /// resolved, so a person acts in one step instead of dumping the account by
    /// hand.
    #[tokio::test]
    async fn orders_since_fails_on_a_row_it_cannot_read_and_names_the_order_and_the_field() {
        for (field, value, id) in [
            ("OpenedDateTime", "not a timestamp", "111"),
            ("Status", "ZZZ", "100000021"),
        ] {
            let server = MockServer::start().await;
            let mut row = condor_row(id, &now_stamp());
            row[field] = serde_json::json!(value);
            mount_open_orders(&server, serde_json::json!([row])).await;
            mount_historical_orders(&server, serde_json::json!([])).await;

            let msg = broker_at(&server)
                .orders_since("t", ACCOUNT, ago(3))
                .await
                .expect_err("a row this crate cannot read must never be silently dropped")
                .to_string();
            for word in [id, field, value] {
                assert!(msg.contains(word), "{field}: must name {word}: {msg}");
            }
        }
    }

    // ------------------------------------- a terminal PARTIAL fill, end to end --

    /// A condor whose put spread filled and whose call spread did not, as a
    /// HISTORICAL row -- immutable, and therefore present on every future read.
    fn half_filled_condor_row(order_id: &str, opened: &str) -> serde_json::Value {
        let mut row = condor_row(order_id, opened);
        // v3 `FLP`, "Partial Fill (UROut)": partially filled, remainder
        // cancelled. This is what an IOC market order does on a thin book.
        row["Status"] = serde_json::json!("FLP");
        for i in 2..4 {
            row["Legs"][i]["ExecQuantity"] = serde_json::json!("0");
            row["Legs"][i]
                .as_object_mut()
                .unwrap()
                .remove("ExecutionPrice");
        }
        row
    }

    /// Refusing this row would fail the WHOLE `orders_since` pass, and because
    /// `/historicalorders` re-serves it for the entire 729-day window, every
    /// subsequent pass too -- `reconcile_pass` -> `Err` -> `RetryBudget` ->
    /// `HaltTaxonomy::ReconcileRetryBudgetExhausted`, and at boot an
    /// unbootable node. The reconcile view must DESCRIBE the row.
    #[tokio::test]
    async fn a_historical_partial_fill_does_not_fail_an_orders_since_pass() {
        let server = MockServer::start().await;
        mount_open_orders(&server, serde_json::json!([])).await;
        mount_historical_orders(
            &server,
            serde_json::json!([half_filled_condor_row("100000024", &stamp(ago(2)))]),
        )
        .await;

        let snaps = broker_at(&server)
            .orders_since("t", ACCOUNT, ago(3))
            .await
            .expect(
                "a partially-filled order is an ordinary outcome, not a reason to fail the pass",
            );
        assert_eq!(
            snaps.len(),
            1,
            "the row must be REPORTED, not dropped -- reconcile has to know it exists"
        );
        assert_eq!(snaps[0].order_id, "100000024");
        assert_eq!(
            snaps[0].state, "cancelled",
            "FLP's remainder was cancelled, and NOT \"filled\": stadium must not terminalize a \
             condor as COMPLETE when only half of it exists"
        );
        // The two legs that DID execute carry their executions, keyed per leg
        // index, and the two that did not carry none. Stadium journals a
        // `LegFilled` for each execution reported here, which make the fold a
        // terminal partial -- a naked spread that
        // is REPORTED is recoverable, one whose fills were dropped is not.
        assert_eq!(snaps[0].legs.len(), 4);
        assert_eq!(snaps[0].legs[0].executions.len(), 1);
        assert_eq!(
            snaps[0].legs[0].executions[0].execution_id.as_deref(),
            Some("100000024:0")
        );
        assert_eq!(snaps[0].legs[1].executions.len(), 1);
        assert_eq!(
            snaps[0].legs[1].executions[0].execution_id.as_deref(),
            Some("100000024:1")
        );
        assert!(
            snaps[0].legs[2].executions.is_empty() && snaps[0].legs[3].executions.is_empty(),
            "the call spread never traded -- it must carry no execution"
        );
    }

    /// The other half: the PLACEMENT/TRACKING path still refuses to journal
    /// that same row as `Filled`.
    #[tokio::test]
    async fn the_same_partial_fill_still_refuses_on_the_tracking_path() {
        let server = MockServer::start().await;
        mount_open_orders(
            &server,
            serde_json::json!([half_filled_condor_row("100000024", &now_stamp())]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let err = broker_at(&server)
            .order_status("t", "100000024")
            .await
            .expect_err("journaling Filled for a half-executed condor is the money loss this guard exists for");
        let msg = format!("{err}");
        assert!(
            msg.contains("100000024"),
            "the refusal must name the row: {msg}"
        );
        assert!(
            msg.contains("legs executed NOTHING"),
            "and the shortfall: {msg}"
        );
        assert!(
            msg.contains("placement/tracking path"),
            "and which question was being asked: {msg}"
        );
    }

    // ------------------------------------------------- GetOrdersByOrderID --

    /// The fast path is REAL, not inert: a clean `GetOrdersByOrderID` answer
    /// resolves `order_status` ALONE -- `/orders` and `/historicalorders` are
    /// deliberately left unmounted. A half-bogus one (`Errors[]` populated) must
    /// not be trusted even for the row that DID resolve: it falls through to the
    /// full-listing scan, whose row carries a DIFFERENT status, so the assertion
    /// can only pass if the SCAN's answer won.
    #[tokio::test]
    async fn order_status_trusts_a_by_id_answer_only_when_it_carries_no_errors() {
        for (case, id, errors, scan, state) in [
            (
                "a clean answer",
                "100000043",
                serde_json::json!([]),
                false,
                "ack",
            ),
            (
                "a half-bogus answer",
                "100000044",
                serde_json::json!([{"Error": "NotFound", "Message": "Order ID not found.", "OrderID": "100000044"}]),
                true,
                "rejected",
            ),
        ] {
            let server = MockServer::start().await;
            mount(
                &server,
                "GET",
                &format!("/v3/brokerage/accounts/{ACCOUNT}/orders/{id}"),
                200,
                serde_json::json!({
                    "Errors": errors,
                    "Orders": [{
                        "OrderID": id,
                        "Status": "ACK",
                        "OpenedDateTime": "2026-08-03T16:12:30Z",
                        "Legs": [],
                    }],
                }),
            )
            .await;
            if scan {
                mount_open_orders(
                    &server,
                    serde_json::json!([{
                        "OrderID": id,
                        "Status": "REJ",
                        "OpenedDateTime": "2026-08-03T16:12:30Z",
                        "ClosedDateTime": "2026-08-03T16:12:30Z",
                        "RejectReason": "insufficient buying power",
                        "Legs": [],
                    }]),
                )
                .await;
                mount_historical_orders(&server, serde_json::json!([])).await;
            }
            let snap = broker_at(&server)
                .order_status("t", id)
                .await
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(snap.order_id, id, "{case}");
            assert_eq!(snap.state, state, "{case}");
        }
    }

    // ------------------------------------------------------- ReplaceOrder --

    /// Measured shape: `PUT {"LimitPrice":...}` -> `200
    /// {"Message":"Cancel/Replace order sent.","OrderID":"<same id>"}`. The id is checked here
    /// rather than the vendor's own "Cancel/Replace" wording trusted.
    #[tokio::test]
    async fn replace_order_sends_the_price_and_refuses_any_answer_but_the_same_id() {
        for (case, status, answer, refusal) in [
            (
                "the same id",
                200,
                serde_json::json!({"Message": "Cancel/Replace order sent.", "OrderID": "100000042"}),
                None,
            ),
            (
                "another id",
                200,
                serde_json::json!({"Message": "Cancel/Replace order sent.", "OrderID": "999999999"}),
                Some(["100000042", "999999999"]),
            ),
            (
                "no id",
                200,
                serde_json::json!({"Message": "ok"}),
                Some(["100000042", "no locatable OrderID"]),
            ),
            (
                "a vendor refusal",
                400,
                serde_json::json!({"Error": "BadRequest", "Message": "Order is not in a replaceable state."}),
                Some(["400", "not in a replaceable state"]),
            ),
        ] {
            let server = MockServer::start().await;
            mount(
                &server,
                "PUT",
                "/v3/orderexecution/orders/100000042",
                status,
                answer,
            )
            .await;
            let replaced = broker_at(&server).replace_order("100000042", "-39").await;
            let reqs = server.received_requests().await.unwrap();
            let put = reqs
                .iter()
                .find(|r| r.method.as_str() == "PUT")
                .expect("a PUT was sent");
            let body: serde_json::Value = put.body_json().unwrap();
            assert_eq!(body["LimitPrice"], "-39", "{case}");
            let Some(words) = refusal else {
                replaced.expect(case);
                continue;
            };
            let msg = replaced.expect_err(case).to_string();
            for word in words {
                assert!(msg.contains(word), "{case}: {msg}");
            }
        }
    }

    // -------------------------------- cursor-following (finding 2) --

    /// `pageSize=600` is sent on both reads, so once an account
    /// crosses 600 orders in the window the vendor returns a cursor, and a
    /// refused cursor would be a halt path on a schedule: an account placing
    /// 45-75 orders a session reaches 600 rows in 8-13 sessions.
    ///
    /// Asserts BOTH pages arrive and that page 2 was requested with the cursor
    /// AND with `pageSize` still attached.
    #[tokio::test]
    async fn a_paginated_open_orders_read_is_followed_to_exhaustion() {
        use wiremock::matchers::query_param;
        let server = MockServer::start().await;
        let orders_path = format!("/v3/brokerage/accounts/{ACCOUNT}/orders");
        // Page 2 first: wiremock matches most-recently-mounted first, and this
        // one is the narrower matcher.
        Mock::given(method("GET"))
            .and(path(orders_path.clone()))
            .and(query_param("nextToken", "cur-A"))
            .and(query_param("pageSize", orders::ORDER_PAGE_SIZE.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [], "Orders": [condor_row("222", &now_stamp())]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(orders_path))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [], "NextToken": "cur-A", "Orders": [condor_row("111", &now_stamp())]
            })))
            .mount(&server)
            .await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let snaps = broker_at(&server)
            .orders_since("t", ACCOUNT, ago(3))
            .await
            .expect("a cursor is a page boundary, not a reason to halt the node");
        let ids: Vec<&str> = snaps.iter().map(|s| s.order_id.as_str()).collect();
        assert_eq!(ids, vec!["111", "222"], "every row from every page");

        let followed: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter_map(|r| {
                r.url
                    .query_pairs()
                    .find(|(k, _)| k == "nextToken")
                    .map(|(_, v)| v.into_owned())
            })
            .collect();
        assert_eq!(
            followed,
            vec!["cur-A".to_string()],
            "exactly one cursor followed: {followed:?}"
        );
    }

    // --------------------------------- the read-back's leg matcher --

    /// What `condor` sends, as a row's `BuyOrSell` spells it.
    const SENT_SIDES: [&str; 4] = ["Sell", "Buy", "Sell", "Buy"];

    /// An `/orders` row of the legs `sent` has, one per side given.
    fn row_like(
        sent: &TsMultiLegOrderRequest,
        status: &str,
        limit_price: Option<&str>,
        sides: &[&str],
    ) -> TsOrder {
        let filled = status == "FLL";
        TsOrder {
            order_id: "100000019".into(),
            status: status.into(),
            reject_reason: None,
            order_type: None,
            stop_price: None,
            conditional_orders: Vec::new(),
            opened_date_time: "2026-08-21T13:55:00Z".into(),
            closed_date_time: None,
            filled_price: None,
            limit_price: limit_price.map(str::to_string),
            legs: sent
                .legs
                .iter()
                .zip(sides)
                .map(|(s, side)| orders::TsOrderLeg {
                    buy_or_sell: side.to_string(),
                    exec_quantity: if filled { "1" } else { "0" }.into(),
                    execution_price: filled.then(|| "1".into()),
                    quantity_ordered: s.quantity.clone(),
                    symbol: s.symbol.clone(),
                    open_or_close: None,
                })
                .collect(),
        }
    }

    /// Adopting an order short of a leg binds a position never intended. Direction is a DERIVED
    /// value on both sides: as a prefix of the request's, an empty `BuyOrSell` matches every leg.
    /// `SellShort` decodes to SELL, so the two BUY legs are what excludes that row. Every rung
    /// of an entry walk sends the same legs, so only `LimitPrice` can tell two apart.
    #[test]
    fn the_read_back_matches_only_a_row_of_the_legs_directions_and_price_sent() {
        let one = Decimal::ONE;
        let rung = Decimal::new(130, 2);
        let sent_sides = || SENT_SIDES.to_vec();
        for (case, credit, status, limit_price, sides, matches) in [
            ("all four legs", one, "FLL", Some("-1"), sent_sides(), true),
            (
                "a dropped leg",
                one,
                "FLL",
                Some("-1"),
                vec!["Sell", "Buy", "Sell"],
                false,
            ),
            (
                "every direction inverted",
                one,
                "FLL",
                Some("-1"),
                vec!["Buy", "Sell", "Buy", "Sell"],
                false,
            ),
            (
                "an empty BuyOrSell",
                one,
                "FLL",
                Some("-1"),
                vec![""; 4],
                false,
            ),
            (
                "every leg a short sale",
                one,
                "REJ",
                Some("-1"),
                vec!["SellShort"; 4],
                false,
            ),
            (
                "the rung sent",
                rung,
                "ACK",
                Some("-1.3"),
                sent_sides(),
                true,
            ),
            (
                "the PREVIOUS rung",
                rung,
                "REJ",
                Some("-1.4"),
                sent_sides(),
                false,
            ),
            (
                "the NEXT rung",
                rung,
                "ACK",
                Some("-1.2"),
                sent_sides(),
                false,
            ),
            (
                "the same magnitude as a DEBIT",
                rung,
                "ACK",
                Some("1.3"),
                sent_sides(),
                false,
            ),
            (
                "a re-formatted echo",
                rung,
                "ACK",
                Some("-1.30"),
                sent_sides(),
                true,
            ),
            ("no LimitPrice", rung, "ACK", None, sent_sides(), false),
        ] {
            let b = broker();
            let sent = b.build_request(&condor(NetPrice::Credit(credit))).unwrap();
            assert_eq!(
                sent.limit_price,
                if credit == rung { "-1.3" } else { "-1" },
                "{case}"
            );
            let row = row_like(&sent, status, limit_price, &sides);
            assert_eq!(
                b.matches_placement(
                    &row,
                    &sent.legs,
                    &sent.limit_price,
                    jiff::Timestamp::UNIX_EPOCH
                )
                .unwrap(),
                matches,
                "{case}"
            );
        }
    }

    /// A row matching every OTHER field is this placement or a sibling walk rung: excluding it
    /// silently can collapse an `Ambiguous` to `One` and adopt the wrong rung. A row PROVEN
    /// foreign, by an undocumented direction or its leg count, is excluded before the stamp.
    #[test]
    fn an_unreadable_open_stamp_is_a_refusal_once_every_other_field_matches() {
        let b = broker();
        let sent = b
            .build_request(&condor(NetPrice::Credit(Decimal::ONE)))
            .unwrap();
        let read = |sides: &[&str]| {
            let mut row = row_like(&sent, "ACK", Some(&sent.limit_price), sides);
            row.opened_date_time = "not a timestamp".into();
            assert!(
                orders::parse_opened_at(&row).is_err(),
                "the helper refuses the stamp"
            );
            b.matches_placement(
                &row,
                &sent.legs,
                &sent.limit_price,
                jiff::Timestamp::UNIX_EPOCH,
            )
        };
        let err = read(&SENT_SIDES)
            .expect_err("a row matching every other field must not be silently excluded");
        assert!(matches!(err, TsError::UnrecognizedValue(_)), "got {err:?}");
        for (case, sides) in [
            (
                "an undocumented direction",
                vec!["Buyer", "Buy", "Sell", "Buy"],
            ),
            ("a leg short", vec!["Sell", "Buy", "Sell"]),
        ] {
            assert!(!read(&sides).expect(case), "{case}");
        }
    }

    /// A 4xx placement never reached the venue as an accepted order, so it must
    /// not trigger a read-back -- querying for it would only invite adopting
    /// somebody else's order.
    #[tokio::test]
    async fn a_definite_rejection_does_not_read_back() {
        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/v3/orderexecution/orders",
            400,
            serde_json::json!({"Error": "BadRequest", "Message": "Invalid quantity."}),
        )
        .await;
        let err = broker_at(&server)
            .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::Refused { status: 400, .. }),
            "got {err:?}"
        );
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            1,
            "only the POST -- no read-back GETs on a definite rejection"
        );
    }

    // ---------- a non-2xx that is NOT an answer --

    /// A 5xx or a 429 without `x-ratelimit-*` (a proxy's could follow a
    /// landed order) on the placement POST is not the venue saying no; it is
    /// the venue not saying anything, so the attribute read-back, this
    /// module's own stated "only in-adapter recovery path" for
    /// `expected_ref() == None`, runs on it.
    #[tokio::test]
    async fn a_server_side_or_bare_throttled_placement_post_still_reaches_the_read_back() {
        for status in [500u16, 502, 503, 504, 429] {
            let server = MockServer::start().await;
            mount(
                &server,
                "POST",
                "/v3/orderexecution/orders",
                status,
                serde_json::json!({"Error": "ServerError", "Message": "no verdict"}),
            )
            .await;
            mount_open_orders(
                &server,
                serde_json::json!([condor_row("100000022", &now_stamp())]),
            )
            .await;
            mount_historical_orders(&server, serde_json::json!([])).await;

            let snap = broker_at(&server)
                .place_order("t", &condor(NetPrice::Credit(Decimal::ONE)))
                .await
                .unwrap_or_else(|e| panic!("HTTP {status}: the read-back must resolve it: {e}"));
            assert_eq!(snap.order_id, "100000022", "HTTP {status}");
            assert_eq!(
                post_count(&server).await,
                1,
                "HTTP {status}: the recovery is a QUERY, never a second POST"
            );
        }
    }

    // ------- a foreign row's DOCUMENTED field values --

    /// One short sale Taji did not place must not fail every `orders_since`
    /// pass for the 729 days the row stays in the window.
    /// `SellShort`/`BuyToCover` are two of the four values
    /// `components.schemas.OrderLeg.BuyOrSell` enumerates and `build_legs`
    /// reads `BuyOrSell` on EVERY leg of EVERY row -- ours or not.
    ///
    /// Reachability is measured, the value is not: an account shared with
    /// other tools carries equity activity among its option rows (one `STOCK`
    /// leg, `Symbol: "SPY"`, order 100000016, among 110 `INDEXOPTION` legs), but
    /// every `BuyOrSell` in that capture is `Buy` (57) or `Sell` (54). The row
    /// below is that measured shape carrying the documented value.
    #[tokio::test]
    async fn a_foreign_short_sale_row_does_not_poison_the_whole_orders_since_pass() {
        let server = MockServer::start().await;
        let foreign = serde_json::json!({
            "AccountID": ACCOUNT, "ClosedDateTime": now_stamp(), "CommissionFee": "0",
            "Currency": "USD", "Duration": "CLO", "FilledPrice": "0",
            "Legs": [{
                "AssetType": "STOCK", "BuyOrSell": "SellShort", "ExecQuantity": "0",
                "QuantityOrdered": "2", "QuantityRemaining": "0", "Symbol": "SPY"
            }],
            "LimitPrice": "744.6", "OpenedDateTime": now_stamp(), "OrderID": "100000016",
            "OrderType": "Limit", "PriceUsedForBuyingPower": "744.2",
            "RejectReason": "No CLO Orders after 3:59PM Eastern Time", "Routing": "Intelligent",
            "Status": "REJ", "StatusDescription": "Rejected", "UnbundledRouteFee": "0"
        });
        mount_open_orders(
            &server,
            serde_json::json!([foreign, condor_row("100000020", &now_stamp())]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let snaps = broker_at(&server)
            .orders_since("t", ACCOUNT, ago(3))
            .await
            .expect("a short sale Taji did not place must not fail the pass");
        assert_eq!(
            snaps.len(),
            2,
            "both rows are reported, not one refused and one lost"
        );
        let foreign_snap = snaps
            .iter()
            .find(|s| s.order_id == "100000016")
            .expect("the foreign row");
        assert_eq!(foreign_snap.state, "rejected");
        assert_eq!(
            foreign_snap.legs[0].side,
            Side::Sell,
            "a short sale is a SELL"
        );
    }

    // ------------- the walk-rung collision --

    /// A walk advances on a wire reject with no delay, so rung n-1 leaves the process inside
    /// `READBACK_SKEW_TOLERANCE` of rung n with the same legs: adopting its dead `REJ` row would
    /// journal rung n as acked while rung n may be resting live. A placement can FILL before the
    /// first GET, so `Status` excludes nothing. An unreadable stamp is passed over only on a row
    /// another field (here the price) proves foreign; at the price asked it refuses the search.
    /// Where nothing matches, the error must say the order may be live and must not be resent --
    /// not a bare `tradestation 502: ...` that reads like a definite failure.
    #[tokio::test]
    async fn a_read_back_adopts_the_rung_it_placed_and_never_another() {
        let previous = ("100000019", "REJ", "-1.4", 1, true);
        let ours = ("1000000010", "ACK", "-1.3", 0, true);
        for (case, rows, expected) in [
            (
                "nothing listed",
                vec![],
                Err(vec!["502", "MAY BE LIVE", "Do NOT resend"]),
            ),
            (
                "the previous rung alone, still working",
                vec![("100000019", "ACK", "-1.4", 1, true)],
                Err(vec!["MAY BE LIVE"]),
            ),
            (
                "beside the previous rung",
                vec![previous, ours],
                Ok(("1000000010", "ack")),
            ),
            (
                "already filled",
                vec![("100000021", "FLL", "-1.3", 1, true)],
                Ok(("100000021", "filled")),
            ),
            (
                "beside an unreadable stamp at another price",
                vec![("111", "ACK", "-40", 1, false), ours],
                Ok(("1000000010", "ack")),
            ),
            (
                "beside an unreadable stamp at the price asked",
                vec![("111", "ACK", "-1.3", 1, false), ours],
                Err(vec!["not a parseable timestamp"]),
            ),
        ] {
            let server = MockServer::start().await;
            mount(
                &server,
                "POST",
                "/v3/orderexecution/orders",
                502,
                serde_json::json!({"Error": "BadGateway", "Message": "upstream timed out"}),
            )
            .await;
            let open: Vec<_> = rows
                .into_iter()
                .map(|(id, status, price, secs, readable)| {
                    let mut row = rung_row(id, status, price, &secs_ago(secs));
                    if !readable {
                        row["OpenedDateTime"] = serde_json::json!("not a timestamp");
                    }
                    row
                })
                .collect();
            mount_open_orders(&server, serde_json::json!(open)).await;
            mount_historical_orders(&server, serde_json::json!([])).await;
            let placed = broker_at(&server)
                .place_order("t", &condor(NetPrice::Credit(Decimal::new(130, 2))))
                .await;
            assert_eq!(
                post_count(&server).await,
                1,
                "{case}: the recovery is a QUERY, never a second POST"
            );
            match expected {
                Ok((id, state)) => {
                    let snap = placed.expect(case);
                    assert_eq!(snap.order_id, id, "{case}");
                    assert_eq!(snap.state, state, "{case}");
                }
                Err(words) => {
                    let msg = placed.expect_err(case).to_string();
                    assert!(
                        !msg.contains("100000019"),
                        "{case}: the previous rung's id must not be bound: {msg}"
                    );
                    for word in words {
                        assert!(msg.contains(word), "{case}: {msg}");
                    }
                }
            }
        }
    }

    /// Two like spreads a moment apart, the second's answer lost: neither the
    /// first's order nor a rejected one is the second's.
    #[tokio::test]
    async fn a_read_back_adopts_no_rejected_order_nor_another_placements() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "1000000010"}]})),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        mount(
            &server,
            "POST",
            "/v3/orderexecution/orders",
            502,
            serde_json::json!({"Error": "BadGateway", "Message": "upstream timed out"}),
        )
        .await;
        mount_open_orders(
            &server,
            serde_json::json!([
                rung_row("1000000010", "ACK", "-1.3", &secs_ago(0)),
                rung_row("1000000011", "REJ", "-1.3", &secs_ago(0)),
            ]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let broker = broker_at(&server);
        let order = || condor(NetPrice::Credit(Decimal::new(130, 2)));
        let first = broker.place_order("t", &order()).await.unwrap();
        assert_eq!(first.order_id, "1000000010");
        let err = broker.place_order("t", &order()).await.unwrap_err();
        assert!(err.to_string().contains("Zero matches"), "{err}");
    }

    /// The venue refuses a PUT and a DELETE inside a 200 too.
    #[tokio::test]
    async fn a_change_refused_inside_a_200_is_refused() {
        let server = MockServer::start().await;
        for verb in ["PUT", "DELETE"] {
            Mock::given(method(verb))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "Error": "FAILED", "Message": "Order is not open.", "OrderID": "100000042"
                })))
                .mount(&server)
                .await;
        }
        let broker = broker_at(&server);
        let replaced = TsOptionsBroker::replace_order(&broker, "100000042", "-39").await;
        let cancelled = broker.cancel_order("t", "100000042").await;
        for answer in [replaced, cancelled] {
            assert!(
                matches!(answer, Err(BrokerageError::Refused { .. })),
                "{answer:?}"
            );
        }
    }

    #[test]
    fn absent_route_echo_warns_with_order_id_only_not_raw_body() {
        struct Capture;
        static LINES: std::sync::Mutex<Vec<(log::Level, String)>> =
            std::sync::Mutex::new(Vec::new());
        impl log::Log for Capture {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, record: &log::Record) {
                if let Ok(mut lines) = LINES.lock() {
                    lines.push((record.level(), record.args().to_string()));
                }
            }
            fn flush(&self) {}
        }
        if log::set_logger(&Capture).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }

        let before = LINES.lock().unwrap().len();
        let resp = serde_json::json!({
            "Orders": [{
                "Message": "Order Placed: Buy 4 SPX 260619C5500 @ 12.50",
                "OrderID": "1000000009"
            }]
        });
        TsOptionsBroker::check_route_echo(&resp, "Intelligent", Some("1000000009"))
            .expect("absent route echo is a warning, not an error");

        let emitted: Vec<_> = LINES
            .lock()
            .unwrap()
            .iter()
            .skip(before)
            .filter(|(lvl, _)| *lvl == log::Level::Warn)
            .map(|(_, msg)| msg.clone())
            .collect();
        assert!(
            emitted.iter().any(|m| m.contains("1000000009")),
            "warning should name the OrderID: {emitted:?}"
        );
        assert!(
            !emitted
                .iter()
                .any(|m| m.contains("SPX") || m.contains("Order Placed") || m.contains("12.50")),
            "warning must not include the raw placement response body: {emitted:?}"
        );
    }
}
