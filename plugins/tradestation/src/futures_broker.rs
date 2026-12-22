//! `TsFuturesBroker` -- the `taji_plugin::vendor::brokerage::{ExecutionOps, FuturesOps}`
//! adapter over TradeStation v3's order-execution endpoints. A `futures`
//! account arm (`crate::venue`) places through it exclusively.
//!
//! # The order path's own `reqwest::Client`, and operation budgets on top
//!
//! `TsClient::new`'s default client has NO timeout, which is right for a
//! stream that is legitimately quiet and wrong here: every method here is
//! awaited inside stadium's sequential actor, so an unbounded wait on a
//! stalled TradeStation response blocks every other order the actor would
//! otherwise process. `TsFuturesBroker` uses ONE
//! `taji_plugin::vendor::brokerage::http::order_client`, with an explicit
//! [`ORDER_CLIENT_TIMEOUT`] (~10s) and no redirects (a 307 on the placement
//! POST re-POSTed to its `Location` is a double order), for BOTH its reads and
//! its writes; nothing in this module streams.
//!
//! **`ORDER_CLIENT_TIMEOUT` bounds a REQUEST, not an OPERATION.**
//! [`crate::http::TsClient::post_json`] awaits `self.token()` before its send,
//! and a token refresh POSTs on `TokenStore`'s own caller-supplied
//! `reqwest::Client`, which this crate neither builds nor bounds; and one
//! `place_order` with no id in hand is a POST plus a read-back of several
//! GETs. Every trait method is therefore ALSO wrapped in a total operation
//! budget ([`READ_OP_BUDGET`], [`CANCEL_OP_BUDGET`], and for `place_order`
//! two [`PLACE_PHASE_BUDGET`]s) that bounds the whole
//! future including the token mint. The place-side budget reports HOW FAR the
//! placement got (`PlaceProgress`), because "the POST never left" and "the
//! venue acked an order id" demand opposite responses.
//!
//! # Two independent budgets for `place_order`, not one shared clock
//!
//! [`TsFuturesBroker::place_submit`] (local validation, the token mint, the ONE
//! `POST`, and interpreting its immediate response) and
//! [`TsFuturesBroker::place_resolve`] (turning what submit learned into an
//! `OrderSnapshot`, from the POST's id or the read-back) run under TWO SEPARATE
//! `tokio::time::timeout` wraps of [`PLACE_PHASE_BUDGET`] each. Resolution starts
//! its clock FRESH the instant submission returns. A shared clock would let a slow POST and token mint
//! starve the confirmation step -- the ONE mechanism that can resolve an
//! uncertain placement into a known order id. TradeStation echoes no
//! caller-supplied dedupe key (`ExecutionOps::expected_ref` is `None`), so
//! reconcile Phase A cannot adopt an orphaned intent by ref; if the order
//! landed unresolved, it surfaces only as a report-only `ForeignActivity`
//! position (`stadium/src/reconcile.rs`'s Phase E classification) that nothing
//! folds into the seat's own book, and the seat can re-enter.
//!
//! **Never a second POST, by construction:** [`TsFuturesBroker::place_submit`]
//! is the ONLY function in this module that calls
//! `POST /v3/orderexecution/orders`, from exactly one site
//! (`place_future_order`). [`TsFuturesBroker::place_resolve`] and everything
//! it calls (`locate_order`, `readback_after_uncertain_placement`) issue GETs
//! ONLY.
//!
//! # Unmeasured
//!
//! | Assumption | If wrong |
//! |---|---|
//! | The real `POST /orderexecution/orders` success body carries an `OrderID` at `Orders[0].OrderID` or a bare `OrderID`, and a `Route` echo at one of the locations [`crate::orders::echoed_routes`] searches | a placement whose id is elsewhere falls to the read-back (which matches on `(Symbol, TradeAction, Quantity)`) rather than being lost; an absent route echo warns |
//! | A leg's `ExecutionPrice` is the price for that leg's WHOLE `ExecQuantity` | every synthesized `Execution` on a multi-fill leg carries a wrong money value; the unused order-level `FilledPrice` may be the right field |
//! | `DELETE`'s success body is JSON ([`crate::http::TsClient::delete_json`] decodes it) | a 200 with an empty body surfaces as a decode error on a cancel that worked; stadium's cancel path does not conclude on a cancel error (`stadium/src/actor.rs`), so the status poll still decides |
//! | [`crate::orders::STATUS_TABLE`]'s terminality, from the v3 spec's groupings, matches the wire | a code wrongly classed non-terminal never terminalizes; 33 of the 37 codes have never been seen on the v3 wire |
//! | Paging at the 600-row boundary behaves as measured at 27/28 | see [`crate::orders::TsOrdersEnvelope`] |
//! | Sim order-execution behaviour matches live | unknown-unknowns on the first live order |
//!
//! Bounds, stated: an order older than 729 days is invisible to `orders_since`
//! (the vendor's cap; see [`clamp_since_to_vendor_cap`]), and an order CLOSED
//! more than [`LOCATE_LOOKBACK`] ago answers `NotFound` to `order_status`
//! (open orders are unaffected: `/orders` takes no `since`). `order_status`
//! lists the whole account ([`TsFuturesBroker::locate_order`]); no kernel path
//! calls it per order, since the refresh pass lists the account once per pass.
//!
//! # `OrderConfirmID`: honoured as a dedupe key; one POST per place
//!
//! `OrderConfirmID` is measured to be honoured as a venue dedupe key (SIM, an
//! options body): a same-id resend is refused, naming the original order in
//! `RejectReason`, while a distinct-id resend of the same body lands both. The
//! value is never ECHOED on any `/orders` row, so
//! [`ExecutionOps::expected_ref`] stays `None`.
//!
//! **`place_submit` sends the placement `POST` exactly once.** A transport
//! failure after the request left is an uncertain placement, read back by
//! attributes; nothing re-sends it, because the dedupe that would make a
//! resend safe is unmeasured for a futures body and on the live host.
//!
//! [`TsFuturesBroker::place_submit`] checks [`orders::placement_rejection`]: the
//! 2xx refusal (`Orders[0].Error`, or a documented `Errors[]` member) is a property of the
//! `/v3/orderexecution/orders` endpoint, not of the options body. Unchecked, a
//! well-formed-but-refused futures order would read as an ACK: `find_order_id`
//! would locate the REJECTED attempt's own id, `place_resolve` would confirm
//! it exists at `/orders` (refused orders still create a record), and stadium
//! would journal an `OrderAcked` for an order the venue never accepted.
//!
//! # Duplicate-refusal ADOPTION, not merely detection
//!
//! A refusal whose rejected-attempt row's `RejectReason` names an original
//! order ([`orders::duplicate_order_id`]) is not reported as `OrderRejected`:
//! [`TsFuturesBroker::place_resolve`] dispatches to
//! [`TsFuturesBroker::resolve_duplicate_refusal`], which locates that
//! ORIGINAL order and returns ITS snapshot. A refused attempt still leaves
//! its own `REJ` row at the venue, consuming an `OrderID` -- expected, not a
//! leak, and visible to any `ForeignActivity` scan the same way any other
//! terminal row is.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use taji_plugin::vendor::brokerage::ProtectionMatrix;
use taji_plugin::vendor::brokerage::intent::Instrument;
use taji_plugin::vendor::brokerage::{
    AssetCapability, BrokerageError, CapabilityMatrix, ConstraintWord, DirectionScope, Exec,
    ExecutionOps, FuturesOps, InstrumentClass, InstrumentPosition, NativeBracket, OrderCoverage,
    OrderIntent, OrderKind, OrderSnapshot, OrderWord, ProtectionCapability, ProtectiveScope,
    ReplaceAck, ReplaceRequest, RestingProtective, SessionSet, Side, StructureScope, TifWord, Tri,
    VENUE_CALL_WAIT,
};

use crate::auth::TokenStore;
use crate::equity_broker::{TsEquityBroker, time_in_force, trail_offset};
use crate::error::TsError;
use crate::http::{Env, TsClient};
use crate::orders::{self, ReadbackOutcome, RouteEcho, TsOrder, TsOrderRequest};
use crate::ratelimit::RateLimits;

/// Stable broker tag written into every stadium `OrderAcked`/`LegFilled`
/// event's `broker` field. Never `"sim"` -- that is stadium's reserved
/// marker and returning it silently disables three boot guards (per
/// `taji_plugin::vendor::brokerage::traits::ExecutionOps::broker_id`'s own doc).
const BROKER_ID: &str = "tradestation_futures";

/// Total-REQUEST timeout for the order-execution client. ~10s: this adapter
/// is awaited inside stadium's sequential actor, so an unbounded wait blocks
/// every other order behind it. Pinned by its own test below (the same
/// pattern `MAX_AUTH_ATTEMPTS` uses in `http.rs`) rather than left as a bare
/// literal at the one call site that uses it.
///
/// Bounds ONE request. It does not bound an operation -- see the module doc's
/// second paragraph and the "Two independent budgets" section
/// ([`PLACE_PHASE_BUDGET`]).
pub const ORDER_CLIENT_TIMEOUT: Duration = Duration::from_secs(10);

/// Total-OPERATION budget for each phase of `place_order`, on its own clock:
/// the placement ATTEMPT ([`TsFuturesBroker::place_submit`]: local validation,
/// the token mint/refresh on `TokenStore`'s own unbounded client, and the ONE
/// `POST`), then RESOLVING it ([`TsFuturesBroker::place_resolve`]: the
/// duplicate-refusal lookup or the read-back, a 1s pause plus two GETs; an
/// acked id resolves at once). A call ends within twice this.
///
/// 4s so that call ends inside [`VENUE_CALL_WAIT`], where stadium stops waiting
/// on a venue call and books an unfinished place unconfirmed for reconcile to
/// settle. Measured round trips are sub-second.
pub const PLACE_PHASE_BUDGET: Duration = Duration::from_secs(4);

/// Total-operation budget for the read methods (`order_status`,
/// `orders_since`, `positions`). Each is at most two GETs, so 25s is the
/// 20s worst case plus a token mint.
pub const READ_OP_BUDGET: Duration = Duration::from_secs(25);

/// Total-operation budget for `cancel_order` and `replace_order` -- one DELETE
/// or PUT, a lookup or two, and a token mint,
/// inside [`VENUE_CALL_WAIT`] (see [`PLACE_PHASE_BUDGET`]).
pub const CANCEL_OP_BUDGET: Duration = Duration::from_secs(8);
const _: () = assert!(
    2 * PLACE_PHASE_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis()
        && CANCEL_OP_BUDGET.as_millis() < VENUE_CALL_WAIT.as_millis()
);

/// The vendor's MEASURED `historicalorders?since=` lookback cap, in calendar
/// days: `since = today - 730` is accepted (HTTP 200, 4 orders returned) and
/// `today - 731` is refused with `{"Error": "BadRequest", "Message": "Date is
/// out of range. The maximum lookback is 730 calendar days"}` (measured
/// 2026-08-01 with `since` `2024-08-01` / `2024-07-31`).
pub const VENDOR_MAX_LOOKBACK_DAYS: i64 = 730;

/// The window [`clamp_since_to_vendor_cap`] clamps to: one day inside
/// [`VENDOR_MAX_LOOKBACK_DAYS`], because the vendor's bound is expressed in
/// CALENDAR days against ITS clock and this crate compares instants against
/// the host's.
const CLAMPED_LOOKBACK: jiff::SignedDuration = jiff::SignedDuration::from_hours(729 * 24);

/// How far back [`TsFuturesBroker::locate_order`] asks `/historicalorders` to
/// look when resolving a specific order id.
///
/// A ROLLING duration from `now`, deliberately not a civil-date boundary.
/// A civil boundary such as midnight UTC of the current UTC day
/// is, during the CME evening session, in the FUTURE by ET reckoning: at
/// 21:00 ET Monday the UTC date has already rolled, so "midnight UTC today" is
/// 20:00 ET Monday and an order placed at 18:30 ET -- half an hour into the
/// session that opens at 18:00 ET -- falls outside the window and is invisible
/// to `order_status`. A rolling window has no such edge on any calendar.
///
/// 7 days, not hours: it must cover the CME weekend closure (Friday 17:00 ET
/// to Sunday 18:00 ET) plus a holiday, since an order that opened before the
/// close and terminalized after it is still `order_status`-able. Cheap at
/// small account volume. Open orders are not subject to it at all --
/// `/orders` takes no `since` -- so only an order that ALREADY CLOSED more
/// than a week ago is out of reach.
pub const LOCATE_LOOKBACK: jiff::SignedDuration = jiff::SignedDuration::from_hours(7 * 24);

/// How many times [`TsFuturesBroker::resolve_duplicate_refusal`] looks for a
/// refused attempt's or its original's row via `/orders`/`/historicalorders`
/// before giving up, with a short sleep between attempts. Safe to retry -- these are GETs,
/// not the placement POST -- unlike the write path, which never retries at
/// all (`TsClient::post_json`'s doc).
const LOCATE_AFTER_PLACE_ATTEMPTS: u32 = 3;
const LOCATE_AFTER_PLACE_DELAY: Duration = Duration::from_millis(300);

/// Clamp a caller-supplied `since` into the vendor's MEASURED 730-calendar-day
/// `historicalorders` lookback. Returns `(effective_since, was_clamped)`.
///
/// # Why the adapter clamps instead of refusing
///
/// Stadium's callers pass the Unix epoch (boot reconcile and the periodic
/// reconcile driver's fixed full-history anchor), and `reconcile_pass` calls
/// `orders_since` (`stadium/src/reconcile.rs`) BEFORE `positions`. Un-clamped,
/// the very first call 400s on a flat account and the node never boots,
/// permanently: the epoch never becomes younger than 730 days.
///
/// Refusing would be the wrong answer to the wrong question. Reconcile's
/// purpose is to find orders it may have lost track of IN A LIVE SESSION; an
/// order older than two years is not a reconcile concern, and refusing makes
/// the node unbootable for a reason unrelated to correctness. Pushing the
/// bound into the callers would be worse still -- it would put a TradeStation
/// limit into vendor-neutral stadium code, where every other broker would then
/// have to care about it.
///
/// # The residual, stated plainly
///
/// This is a NARROWING and not a no-op: an order opened before the clamp is
/// invisible to `orders_since`, so stadium cannot adopt or terminalize it. On
/// an account shared with other tools, a GTC order left resting for more than
/// 729 days would be invisible to this view. It is not silent either: the
/// clamp logs at WARN naming the vendor cap and the effective window.
///
/// The OTHER end is deliberately NOT clamped: the vendor also refuses a
/// `since` in the future (measured: 400
/// `"Date is out of range. Since date should be before today"`). That is a
/// caller bug rather than a vendor limit the caller could not have known
/// about, and the vendor's own message names it exactly, so it is left to
/// surface as the error it is.
#[must_use]
pub fn clamp_since_to_vendor_cap(
    since: jiff::Timestamp,
    now: jiff::Timestamp,
) -> (jiff::Timestamp, bool) {
    let floor = now
        .saturating_sub(CLAMPED_LOOKBACK)
        .expect("jiff's saturating_sub only errors on SignedDuration::MIN; this is 729 days");
    if since < floor {
        (floor, true)
    } else {
        (since, false)
    }
}

/// The clamp WARN fires once per process: `orders_since` runs on every
/// reconcile tick (once a minute under `ReconcileDriver`), and a per-tick WARN
/// on a condition that is permanent by construction -- the callers pass a
/// FIXED epoch anchor -- would drown the log it is meant to inform. Every
/// occurrence is still recorded at DEBUG.
static LOOKBACK_CLAMP_WARNED: Once = Once::new();

/// The neutral TradeStation-futures execution adapter. Scoped to exactly one
/// TradeStation `AccountID` at construction (mirrors `RhFuturesBroker`'s
/// single-account-per-instance shape) -- `orders_since`/`positions` still
/// take an `account` parameter per the `ExecutionOps` trait signature, and
/// `TsFuturesBroker::check_account` (private) refuses (rather than silently
/// substituting) a call for any account but the label it was built with.
pub struct TsFuturesBroker {
    client: TsClient,
    venue_account: String,
    account: String,
    /// Places the future groups on the same account: they are the equity
    /// groups' bodies, and one submit and read-back is that adapter's.
    groups: TsEquityBroker,
    /// The ids a group place returned or `orders_since` read as a group's:
    /// the only ones `groups` reads and cancels, its decoder unproven on a
    /// plain future's row.
    group_ids: Mutex<HashSet<String>>,
    placed: orders::Placed,
    history: orders::HistoryHeld,
    skip_warned: orders::SkipWarned,
    /// [`CANCEL_OP_BUDGET`] but in a test that crosses it.
    cancel_budget: Duration,
}

/// Everything [`TsFuturesBroker::place_submit`] learned about a placement
/// ATTEMPT -- enough for [`TsFuturesBroker::place_resolve`] to independently
/// confirm or locate the order, on its own budget, regardless of how much of
/// [`PLACE_PHASE_BUDGET`] the submit phase itself consumed. See the module
/// doc's "Two independent budgets" section
/// for why the split exists.
/// `Debug`/`PartialEq` exist because [`PlaceProgress`] now carries one and
/// derives both; `Clone` because the progress marker is read out from behind a
/// `Mutex` rather than moved out of it.
#[derive(Clone, Debug, PartialEq)]
struct UncertainPlacement {
    contract: String,
    side_wire: &'static str,
    quantity: String,
    /// The `LimitPrice` as SENT, `None` for a Market order. Carried because
    /// `(Symbol, direction, Quantity)` does not identify a SUBMISSION -- two
    /// orders for the same contract, side and size inside the read-back's
    /// 5-second floor differ only here. See
    /// [`crate::orders::price_matches`], and
    /// [`crate::orders::matches_readback`]'s table for the two other ways this
    /// adapter's matcher was looser than its options sibling.
    limit_price: Option<String>,
    /// The `StopPrice` as SENT: a lost-ack stop otherwise matches any row
    /// with no limit for the same contract, side and size.
    stop_price: Option<String>,
    t_pre: jiff::Timestamp,
    /// The `OrderID` the vendor's 2xx response carried, when the response
    /// decoded AND an id was locatable at one of the two search
    /// locations. `None` covers every OTHER "the POST may have landed" case:
    /// a transport failure, an undecodable 2xx body, or a 2xx body with no
    /// locatable id.
    order_id: Option<String>,
    /// `Some` only when the venue REFUSED this placement at HTTP 2xx
    /// (`orders::placement_rejection`) and the refusal itself carried a
    /// locatable id -- the REJECTED ATTEMPT's own id, never treated as this
    /// crate's live order directly. [`TsFuturesBroker::place_resolve`]
    /// dispatches to [`TsFuturesBroker::resolve_duplicate_refusal`] when this
    /// is `Some`, which looks the rejected row up and checks whether its
    /// `RejectReason` names an ORIGINAL order this `OrderConfirmID` already
    /// placed -- see that method's doc. `None` alongside a `Some(order_id)`
    /// above is a definite ack; the two are never both `Some`.
    refused_order_id: Option<String>,
    /// The raw `"{Error}: {Message}"` refusal text, `Some` iff
    /// `refused_order_id` is. Reused as the final `Err`'s message if the
    /// refusal turns out NOT to be an adoptable duplicate.
    refusal_reason: Option<String>,
    /// The human-readable reason resolution is even necessary. Carried
    /// through so a resolve-phase [`PLACE_PHASE_BUDGET`] expiry can still explain WHY
    /// resolution was running rather than reporting a bare "outcome unknown"
    /// with no context (`place_future_order`'s resolve-timeout arm).
    cause: String,
}

impl TsFuturesBroker {
    /// Build the adapter AND the `reqwest::Client` underneath it.
    ///
    /// It takes the credential store and the target [`Env`] rather than an
    /// assembled [`TsClient`]: the order client's no-redirect policy is not
    /// readable off a `reqwest::Client`, so only the constructor may build it.
    ///
    /// `venue_account` is the venue's own `AccountID`: every
    /// `brokerage/accounts/{}/…` URL and every order body's `AccountID` carry it.
    /// `account` is the name callers pass on each [`ExecutionOps`] call and the
    /// only one `check_account` accepts.
    ///
    /// `Err` only if `reqwest`'s builder itself fails (TLS backend
    /// initialisation) -- loud, not defaulted.
    pub fn new(
        caller: impl Into<String>,
        env: Env,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
        venue_account: impl Into<String>,
        account: impl Into<String>,
        groups: TsEquityBroker,
    ) -> Result<Self, TsError> {
        let http =
            taji_plugin::vendor::brokerage::http::order_client(ORDER_CLIENT_TIMEOUT).build()?;
        let client = TsClient::with_http_and_env(caller, env, http, tokens, limits);
        Ok(Self {
            client,
            venue_account: venue_account.into(),
            account: account.into(),
            groups,
            group_ids: Mutex::new(HashSet::new()),
            placed: orders::Placed::default(),
            history: orders::HistoryHeld::default(),
            skip_warned: orders::SkipWarned::default(),
            cancel_budget: CANCEL_OP_BUDGET,
        })
    }

    fn is_group_id(&self, order_id: &str) -> bool {
        self.group_ids
            .lock()
            .expect("group_ids is never poisoned")
            .contains(order_id)
    }

    /// The host this adapter's requests are pinned to.
    #[must_use]
    pub fn env(&self) -> Env {
        self.client.env()
    }

    /// [`TsClient::warm`] on this adapter's order client and its groups'.
    pub async fn warm(&self) {
        tokio::join!(self.client.warm(), self.groups.warm());
    }

    /// Point the underlying [`TsClient`] at a local mock server. Test seam,
    /// `cfg(test)`-gated exactly like [`TsClient::with_test_base`] itself --
    /// it exists because the constructor owns client construction, so a
    /// wiremock test cannot assemble a redirected client on its own.
    #[cfg(test)]
    pub(crate) fn with_test_base(mut self, base: impl Into<String>) -> Self {
        self.client = self.client.with_test_base(base);
        self
    }

    fn orders_url(&self) -> String {
        self.client.v3_url("orderexecution/orders")
    }

    /// `DELETE /v3/orderexecution/orders/{order_id}` -- an ANALOGY from the
    /// prior API generation's own order-cancellation path (same shape, one
    /// generation back: `orders/{order_id}`) plus v3's
    /// `/v3/orderexecution/<resource>` pattern, NOT a vendor-confirmed v3
    /// fact.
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
                .v3_url(&format!("brokerage/accounts/{}/orders", self.venue_account)),
            crate::orders::ORDER_PAGE_SIZE
        )
    }

    /// `None` when the window lies inside today, which `/orders` already covers
    /// in full -- see [`historical_since_param`]. Carries `pageSize` for the
    /// same reason [`Self::open_orders_url`] does.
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
                crate::orders::ORDER_PAGE_SIZE
            )
        })
    }

    fn positions_url(&self) -> String {
        self.client.v3_url(&format!(
            "brokerage/accounts/{}/positions",
            self.venue_account
        ))
    }

    /// `GET /v3/brokerage/accounts/{a}/orders/{ids}` -- "GetOrdersByOrderID".
    /// `ids` must be 1-50 comma-separated order ids per the vendor's
    /// documented contract; every call site in this crate today sends
    /// exactly one.
    fn orders_by_id_url(&self, ids: &[&str]) -> String {
        self.client.v3_url(&format!(
            "brokerage/accounts/{}/orders/{}",
            self.venue_account,
            ids.join(",")
        ))
    }

    /// A single-id [`Self::orders_by_id_url`] fast path for [`Self::locate_order`].
    ///
    /// # Why this can only make `locate_order` FASTER, never narrower
    ///
    /// Any failure here -- a transport error, a 404 (measured: a bogus id
    /// alone 404s), a non-empty `Errors[]` ([`orders::parse_orders_by_id`]'s
    /// fail-closed contract), or simply not finding `order_id` in the
    /// (empty-`Errors`) result -- returns `None` and [`Self::locate_order`]
    /// falls straight through to its full-listing scan. This function can
    /// never cause `locate_order` to report `NotFound` for an order the scan
    /// would have found, and it can never return a WRONG order (the result is
    /// filtered to an exact id match before being trusted).
    ///
    /// # The one thing it costs, stated exactly
    ///
    /// Transient-5xx retry in [`crate::http::TsClient`] is OPT-IN
    /// (`transient_retry` defaults `false`) and the order-execution client
    /// never opts in -- pinned by
    /// `the_order_path_client_never_retries_a_transient_5xx` in this module.
    /// So this is exactly ONE send, which on a hung venue costs the whole
    /// [`PLACE_PHASE_BUDGET`] (4s, under [`ORDER_CLIENT_TIMEOUT`]) before the scan begins.
    /// "Faster, never narrower" is a claim about COVERAGE and it holds
    /// unconditionally; in the tail, a hung (rather than refusing) venue makes
    /// this strictly slower.
    ///
    /// # What is UNMEASURED, and why the scan stays the source of truth
    ///
    /// `GetOrdersByOrderID`'s response has been measured for exactly ONE
    /// order, placed and looked up in the SAME session. The vendor spec's own
    /// description -- "fetch[es] today's orders and open orders for the given
    /// Accounts" -- suggests a narrower window than
    /// `fetch_open_and_historical`'s ([`LOCATE_LOOKBACK`], 7 days), and whether
    /// an order that closed on an EARLIER day is visible here is unmeasured, so
    /// this function is a PRE-CHECK only -- `locate_order`'s own retry loop and
    /// lookback window are the answer of record for anything this fast path
    /// does not resolve.
    async fn locate_order_by_id_fast_path(&self, order_id: &str) -> Option<TsOrder> {
        let resp = self
            .client
            .get_json(&self.orders_by_id_url(&[order_id]))
            .await
            .ok()?;
        let orders = orders::parse_orders_by_id(&resp).ok()?;
        orders.into_iter().find(|o| o.order_id == order_id)
    }

    /// Refuse a call for any account other than the one this instance is
    /// scoped to, rather than silently using either value. `ExecutionOps`
    /// passes `account` explicitly on `orders_since`/`positions`; a mismatch
    /// there is a caller bug worth surfacing loudly, not smoothing over.
    fn check_account(&self, account: &str) -> Result<(), BrokerageError> {
        if account != self.account {
            return Err(BrokerageError::Provider(format!(
                "TsFuturesBroker is scoped to account {:?} at construction; refusing a call for \
                 {account:?} rather than silently querying a different account",
                self.account
            )));
        }
        Ok(())
    }

    /// Fetch BOTH `/orders` (open) and `/historicalorders?since=` (closed),
    /// erring if EITHER half fails -- an IOC order placed moments ago is
    /// already closed, so a caller that only checked the open-orders half
    /// would treat a genuinely-filled order as invisible.
    ///
    /// Each half is read through [`orders::collect_pages`], which follows the
    /// vendor's `NextToken` cursor to exhaustion rather than reporting page one
    /// as the whole answer.
    async fn fetch_open_and_historical(
        &self,
        since: jiff::Timestamp,
    ) -> Result<(Vec<TsOrder>, Vec<TsOrder>), BrokerageError> {
        let open = orders::collect_pages(&self.open_orders_url(), |u| async move {
            self.client.get_json(&u).await
        })
        .await
        .map_err(map_err)?;
        // Skipped, not clamped, when the window is inside today: `/orders` above
        // already carries the current trade date in every state, and the venue
        // refuses a same-day `since` outright.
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

    /// Look for `order_id` in `/orders` or `/historicalorders`, up to
    /// `attempts` extra tries with a short sleep between. `attempts = 0` is a
    /// single lookup (what the `order_status` trait method uses);
    /// `attempts > 0` is for [`Self::resolve_duplicate_refusal`], where a
    /// just-refused attempt may not be immediately visible.
    async fn locate_order(&self, order_id: &str, attempts: u32) -> Result<TsOrder, BrokerageError> {
        // Fast path: tried once, and only ever ADDS a chance of an early return
        // -- see `locate_order_by_id_fast_path`'s doc.
        if let Some(order) = self.locate_order_by_id_fast_path(order_id).await {
            return Ok(order);
        }
        let since = taji_plugin::clock::now()
            .saturating_sub(LOCATE_LOOKBACK)
            .expect("jiff's saturating_sub only errors on SignedDuration::MIN; this is 7 days");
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
            "order {order_id} not found in /orders or /historicalorders since {since}"
        )))
    }

    /// One `/orders` or `/historicalorders` row -> the neutral snapshot stadium
    /// consumes.
    ///
    /// `purpose` decides what a terminal PARTIAL fill becomes: refused on the
    /// placement/tracking path, reported on the reconcile read path
    /// ([`orders::normalize_state_for_reconcile`]). See
    /// [`orders::fill_completeness`]'s two-question table -- giving the
    /// placement answer to the reconcile question would make the node
    /// permanently unbootable once one partially-filled IOC order entered the
    /// 729-day window.
    fn snapshot_from_order(
        &self,
        order: &TsOrder,
        purpose: orders::SnapshotPurpose,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let state = orders::normalize_state_for(order, purpose).map_err(map_err)?;
        let legs = orders::build_legs(order, orders::ExecutionSynthesis::for_state(&state))
            .map_err(map_err)?;
        // NOT `unwrap_or(true)`: `normalize_state` above already
        // refused any status outside `STATUS_TABLE`, so this lookup cannot
        // miss -- and if a future edit ever breaks that ordering, defaulting
        // `cancelable` to "terminal" would silently tell stadium an open order
        // cannot be cancelled.
        let terminal = orders::is_terminal_status(&order.status).ok_or_else(|| {
            BrokerageError::Provider(format!(
                "order {} carries Status {:?}, which normalize_state accepted but STATUS_TABLE does \
                 not contain -- refusing to guess whether it is cancelable",
                order.order_id, order.status
            ))
        })?;
        Ok(OrderSnapshot {
            order_id: order.order_id.clone(),
            native_id: Some(order.order_id.clone()),
            // TradeStation echoes no caller-supplied ref; see
            // `ExecutionOps::expected_ref`'s impl below.
            ref_id: None,
            state,
            cancelable: !terminal,
            legs,
            // `Asked` is the equity ask; a futures row cannot say it.
            asked: None,
            why: None,
        })
    }

    /// The submit phase of `place_future_order` (see the module doc's "Two
    /// independent budgets" section for the full argument): the placement ATTEMPT ONLY. Local validation, the token
    /// mint, the ONE `POST` (`TsClient::post_json`'s "never retry" contract --
    /// nothing in this crate issues a second one for the same intent), and
    /// interpreting the response's immediate `OrderID`/`Route`. It does NOT
    /// poll `/orders`/`/historicalorders` to CONFIRM what it found -- that is
    /// entirely [`Self::place_resolve`]'s job, on its OWN separate budget, so
    /// a slow submission can never starve resolution of the time it needs.
    ///
    /// Returns `Err` ONLY for a definite non-placement: local validation
    /// (`intent.validate()`, an unsupported kind/TIF, a fractional-contract
    /// refusal) or a real 4xx/redirect the venue answered with (`map_err`) --
    /// none of these ever reached the venue as an accepted order, so there is
    /// nothing to resolve. A `Route` MISMATCH is also `Err` (unchanged, still
    /// fatal -- see the match arm below) but, unlike those, an order IS live
    /// when it fires; its id is carried in the error text exactly as before.
    /// Every OTHER outcome -- transport failure,
    /// undecodable 2xx, no locatable id, or a clean ack -- is
    /// `Ok(UncertainPlacement)`: "may have landed" becomes a confirmed
    /// [`OrderSnapshot`] only once [`Self::place_resolve`] says so.
    async fn place_submit(
        &self,
        intent: &OrderIntent,
        progress: &Mutex<PlaceProgress>,
    ) -> Result<UncertainPlacement, BrokerageError> {
        intent
            .validate()
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        let OrderKind::Order {
            instrument: instrument @ Instrument::Future { .. },
            side,
            qty,
            entry: Some(exec),
            exits,
            tif,
            constraints,
            ..
        } = &intent.kind
        else {
            return Err(BrokerageError::Unsupported(
                "TsFuturesBroker::place_order requires a future order".to_string(),
            ));
        };
        let contract = &crate::occ::spell(instrument)
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        if !exits.is_empty() {
            return Err(BrokerageError::Unsupported(
                "TsFuturesBroker::place_order places a future group through its groups".to_string(),
            ));
        }

        let time_in_force = time_in_force(*tif, false)?;
        let (order_type, limit_price, stop_price) = match exec {
            Exec::Market => ("Market", None, None),
            Exec::Limit(px) => ("Limit", Some(px.to_string()), None),
            Exec::Stop(px) => ("StopMarket", None, Some(px.to_string())),
            Exec::StopLimit { stop, limit } => {
                ("StopLimit", Some(limit.to_string()), Some(stop.to_string()))
            }
            Exec::TrailingStop(_) => ("StopMarket", None, None),
            Exec::Moc
            | Exec::Moo
            | Exec::Loo(_)
            | Exec::Loc(_)
            | Exec::TrailingStopLimit { .. }
            | Exec::Mit(_)
            | Exec::Lit { .. }
            | Exec::Mtl
            | Exec::Auction(_)
            | Exec::Vol { .. } => {
                return Err(BrokerageError::unsent(
                    "tradestation",
                    exec.order_word().wire(),
                ));
            }
        };
        let mut advanced_options = match constraints.as_ref().filter(|c| c.is_set()) {
            // `AdvancedOptions.AllOrNone`: "Valid for Equities and Options."
            Some(c) if c.all_or_none => {
                return Err(BrokerageError::unsent(
                    "tradestation",
                    "all_or_none on a future",
                ));
            }
            Some(c) if c.route.is_some() => {
                return Err(BrokerageError::unsent(
                    "tradestation",
                    "route on a future: the venue lists none",
                ));
            }
            Some(c) if let Some(word) = c.equity_only() => {
                return Err(BrokerageError::unsent(
                    "tradestation",
                    &format!("{word} on a future: equities only"),
                ));
            }
            Some(c) => Some(orders::advanced_options(c, taji_plugin::clock::now())?),
            None => None,
        };
        if let Exec::TrailingStop(trail) = exec {
            advanced_options
                .get_or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .expect("advanced_options is built as an object")
                .insert("TrailingStop".into(), trail_offset(*trail)?);
        }
        // A local, pre-network validation failure (like intent.validate()
        // above) -- OrderRejected, not the generic map_err Provider bucket,
        // matching RhFuturesBroker's whole_contracts convention.
        let quantity = orders::whole_contract_quantity(*qty)
            .map_err(|e| BrokerageError::OrderRejected(e.to_string()))?;
        let side_wire = trade_action_response_casing(*side);

        let req = TsOrderRequest {
            account_id: self.venue_account.clone(),
            symbol: contract.clone(),
            quantity: quantity.clone(),
            order_type: order_type.to_string(),
            trade_action: orders::trade_action(*side).to_string(),
            time_in_force,
            route: orders::ROUTE.to_string(),
            limit_price,
            stop_price,
            advanced_options,
            // Deterministic in `intent.intent_id`: `orders::order_confirm_id`'s
            // doc has the derivation and the collision-resistance argument.
            order_confirm_id: orders::order_confirm_id(*intent.intent_id.as_bytes()),
        };
        let body = serde_json::to_value(&req).map_err(|e| {
            BrokerageError::Provider(format!("could not serialize order request: {e}"))
        })?;

        // Pull the token into the store's cache BEFORE the progress marker
        // moves to `PostSent`. `post_json` awaits `self.token()` itself
        // (`TsClient::post_json`'s `self.token().await?`, its first statement
        // after `guard_v3_write`), and a refresh there POSTs on `TokenStore`'s own
        // caller-supplied client (`auth.rs:159`) under no bound -- so without
        // this line a hang in the MINT would be reported as
        // "the order may have landed". One extra call, not one extra refresh:
        // `TokenStore::token` returns the cached token unless it is inside the
        // refresh margin.
        self.client.token().await.map_err(map_unsent_err)?;

        let t_pre = taji_plugin::clock::now();
        // The marker carries a resolvable skeleton, not just a phase name, so a
        // submit-budget expiry still runs the read-back for an order that may
        // have landed.
        set_progress(
            progress,
            PlaceProgress::PostSent(Box::new(UncertainPlacement {
                contract: contract.clone(),
                side_wire,
                quantity: quantity.clone(),
                limit_price: req.limit_price.clone(),
                stop_price: req.stop_price.clone(),
                t_pre,
                order_id: None,
                refused_order_id: None,
                refusal_reason: None,
                cause: "the placement POST was sent".to_string(),
            })),
        );
        // The ONE placement send: a transport failure is read back, never re-sent
        // (module doc, "`OrderConfirmID`").
        let send_result = self.client.post_json(&self.orders_url(), &body).await;

        // Everything past this point that MIGHT have reached the venue becomes
        // an `UncertainPlacement` rather than a direct read-back call --
        // resolving it is `place_resolve`'s job now, on its own budget.
        let uncertain = |order_id: Option<String>, cause: String| UncertainPlacement {
            contract: contract.clone(),
            side_wire,
            quantity: quantity.clone(),
            // Read off `req` rather than kept in a second local, so the value
            // the read-back matches on is by construction the value that went
            // on the wire.
            limit_price: req.limit_price.clone(),
            stop_price: req.stop_price.clone(),
            t_pre,
            order_id,
            refused_order_id: None,
            refusal_reason: None,
            cause,
        };

        let resp = match send_result {
            Ok(v) => v,
            // Transport error: the write left this process (or may have), so
            // this is "maybe it landed, maybe it didn't."
            Err(TsError::Transport(e)) => {
                return Ok(uncertain(
                    None,
                    format!("the placement POST failed at the transport layer ({e})"),
                ));
            }
            Err(TsError::Lost(e)) => {
                return Ok(uncertain(
                    None,
                    format!("the placement POST failed at the transport layer ({e})"),
                ));
            }
            // A 2xx whose body would not decode. `post_json`
            // only reaches `serde_json::from_str` AFTER its own 2xx check
            // (`TsClient::post_json` returns `TsError::Api` on any non-2xx and
            // only then reaches `serde_json::from_str`), so this means the VENDOR ACCEPTED
            // the order and this crate could not read the receipt -- strictly
            // more certain than the transport case.
            Err(TsError::Json(e)) => {
                return Ok(uncertain(
                    None,
                    format!(
                        "the vendor returned 2xx but the body did not decode ({e}) -- the order WAS accepted"
                    ),
                ));
            }
            // A 5xx, 408 or 429 is not the venue saying no; it is the venue
            // not saying anything, so it goes to the read-back. See
            // `orders::placement_outcome_unknown` for where the line is drawn.
            Err(TsError::Api { status, message }) if orders::placement_outcome_unknown(status) => {
                return Ok(uncertain(
                    None,
                    format!(
                        "the placement POST came back HTTP {status} ({message}) -- a server-side \
                         or throttle status is not the venue refusing the order, it is the venue \
                         declining to say, and the write is sent exactly once, so the order MAY \
                         have landed"
                    ),
                ));
            }
            // Everything left is a DEFINITE non-placement: a 4xx or 3xx (the
            // venue answered, and the answer was no or not-here), an auth
            // failure, or a local guard refusal.
            Err(other) => return Err(map_place_err(other)),
        };

        // A 2xx is NOT an acceptance -- checked BEFORE any id is trusted as
        // an ACK (module doc). A refusal still carries a real `OrderID` -- the
        // REJECTED ATTEMPT's own, never the original's
        // (`orders::duplicate_order_id`'s doc) -- captured into
        // `refused_order_id` so `place_resolve` can check whether it names a
        // duplicate this `OrderConfirmID` already placed.
        if let Some((refused_order_id, reason)) = orders::placement_rejection(&resp) {
            let refused_order_id = refused_order_id.map(str::to_string);
            return Ok(UncertainPlacement {
                contract: contract.clone(),
                side_wire,
                quantity: quantity.clone(),
                limit_price: req.limit_price.clone(),
                stop_price: req.stop_price.clone(),
                t_pre,
                order_id: None,
                refused_order_id,
                refusal_reason: Some(reason.clone()),
                cause: format!("TradeStation refused the order at HTTP 2xx: {reason}"),
            });
        }

        // Capture the id FIRST, before the route assertion, so a refusal never
        // discards a LIVE order's id -- an orphan at the venue with no
        // `OrderAcked` journaled and, because `expected_ref()` is `None` for
        // this adapter, nothing reconcile Phase A can adopt.
        let order_id = orders::find_order_id(&resp).map(str::to_string);
        if let Some(id) = order_id.as_deref() {
            set_progress(
                progress,
                PlaceProgress::Acked(Box::new(uncertain(
                    Some(id.to_string()),
                    format!("the venue acked OrderID {id}"),
                ))),
            );
        }

        match orders::route_echo(&resp, orders::ROUTE) {
            RouteEcho::Matches => {}
            // Fatal: `Route: "CME"` is silently coerced server-side, so an echo
            // that is not what was sent means this crate no longer knows where
            // the order routed. The id goes INTO the error rather than being
            // lost with it.
            RouteEcho::Mismatch { location, got } => {
                return Err(BrokerageError::Provider(format!(
                    "placement response echoed Route {got:?} at {location}, expected {:?} -- Route \
                     values are known to be silently coerced server-side, \
                     so an echo that isn't exactly what was sent means this crate no longer knows \
                     where the order routed. The POST returned 2xx: this order is LIVE at the venue \
                     as OrderID {order_id:?} and stadium journals no OrderAcked for it; reconcile will settle it.",
                    orders::ROUTE
                )));
            }
            // A loud warning, not a refusal. The venue lists NO
            // futures route at all (measured: 36 routes -- 16 STOCK, 20
            // STOCKOPTION/INDEXOPTION, zero futures), so an absent echo
            // withholds nothing an echo would have told us, while refusing here
            // costs a live order's identity. THIS ARGUMENT IS FUTURES-ONLY and
            // does NOT transfer: `TsOptionsBroker::place_submit` reaches the
            // same disposition on different measured grounds, stated there.
            RouteEcho::Absent => {
                log::warn!(
                    "tradestation placement response carried NO Route echo at any of the five \
                     locations orders::echoed_routes searches (Confirmations[0].Route, \
                     Orders[0].Routing, Orders[0].Route, Routing, Route) -- proceeding with OrderID \
                     {order_id:?} because the route could not be verified either way, and the venue \
                     lists no futures route to be misrouted to. The real placement response shape \
                     is UNMEASURED; this warning is how it gets measured in \
                     production. Raw response: {resp}"
                );
            }
        }

        Ok(match order_id {
            Some(id) => uncertain(Some(id.clone()), format!("the venue acked OrderID {id}")),
            None => uncertain(
                None,
                format!(
                    "the vendor returned 2xx but no OrderID was found at Orders[0].OrderID or a \
                     bare OrderID key -- the order WAS \
                     accepted; raw response: {resp}"
                ),
            ),
        })
    }

    /// The resolve phase of `place_future_order`, on its own [`PLACE_PHASE_BUDGET`]
    /// (module doc, "Two independent budgets"). An acked `OrderID` is the
    /// answer: the refresh pass reads the order's state. Only a refusal or a
    /// placement with no id in hand reads anything, and never POSTs again.
    async fn place_resolve(&self, u: &UncertainPlacement) -> Result<OrderSnapshot, BrokerageError> {
        if let Some(order_id) = &u.order_id {
            return Ok(OrderSnapshot {
                order_id: order_id.clone(),
                native_id: Some(order_id.clone()),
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
        // Routed on `refusal_reason`, NOT on `refused_order_id`: an id-less
        // refusal is still the venue's answer, and the attribute read-back
        // cannot tell the rejected attempt's own row from a live original.
        if u.refusal_reason.is_some() {
            return self
                .resolve_duplicate_refusal(u, u.refused_order_id.as_deref())
                .await;
        }
        self.readback_after_uncertain_placement(u, &u.cause).await
    }

    /// Recover from a venue refusal that MIGHT be a duplicate-`OrderConfirmID`
    /// refusal rather than a genuine rejection -- a recovery path, not an
    /// error.
    ///
    /// # Why this needs a lookup at all
    ///
    /// The immediate placement POST response never names the ORIGINAL order
    /// (measured): the refused attempt's own
    /// response carries only the ambiguous combined message ("must be unique
    /// and no longer than 22 characters") and the REJECTED ATTEMPT's id, not
    /// the original's. The original's id is on the rejected attempt's OWN
    /// status row, in `RejectReason` -- `orders::duplicate_order_id`'s doc has
    /// the full citation. So this method locates `refused_id` (the rejected
    /// attempt), reads ITS `RejectReason`, and only THEN knows whether an
    /// original order exists to adopt.
    ///
    /// # Three outcomes
    ///
    /// 1. The rejected attempt's row is found and its `RejectReason` parses
    ///    as a duplicate: locate and adopt the ORIGINAL order -- `Ok`, exactly
    ///    as if that order had been acked directly.
    /// 2. The rejected attempt's row is found and its `RejectReason` is
    ///    something else: the venue refused for its own reason,
    ///    [`BrokerageError::OrderRejected`].
    /// 3. Anything else (no id, no row, a row without a `RejectReason`, an
    ///    original that cannot be located): UNDECIDED.
    ///
    /// UNDECIDED is [`BrokerageError::AckedUnconfirmed`]: a duplicate refusal
    /// means an order already stands under this `OrderConfirmID`, and an
    /// undecided lookup cannot rule that out.
    ///
    /// # Why the attribute read-back is NOT used to resolve this
    ///
    /// [`crate::orders::matches_readback`] filters on `(Symbol, direction,
    /// Quantity, LimitPrice, OpenedDateTime >= floor)` and applies NO status
    /// predicate, so the REJECTED ATTEMPT's own row satisfies every comparison:
    /// on this path the read-back cannot tell a live original from the
    /// rejected attempt.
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
                 OrderConfirmID would place a genuine second order; reconcile will settle it."
            ))),
        }
    }

    /// The full `place_order` two-phase operation, with the submit/resolve
    /// budgets as EXPLICIT parameters. [`FuturesOps::place_future_order`]
    /// calls this with the real [`PLACE_PHASE_BUDGET`]
    /// constants; the test suite calls it directly with small budgets to
    /// exercise the "two independent clocks" property deterministically and
    /// fast, without waiting on the real (many-second) production budgets.
    /// Not `pub` -- a test seam, not a second public API.
    ///
    /// Module doc, "Two independent budgets": submission and resolution run under TWO SEPARATE
    /// `tokio::time::timeout` wraps rather than one shared clock, so a slow
    /// submission can never starve resolution of the time it needs, and a
    /// budget expiry cannot discard an in-flight resolution's chance to find
    /// the order.
    async fn place_future_order_with_budgets(
        &self,
        intent: OrderIntent,
        submit_budget: Duration,
        resolve_budget: Duration,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let progress = Mutex::new(PlaceProgress::NotSent);
        let submitted = match tokio::time::timeout(
            submit_budget,
            self.place_submit(&intent, &progress),
        )
        .await
        {
            Ok(Ok(u)) => u,
            Ok(Err(e)) => return Err(e),
            // A submit-budget expiry does not
            // END the call. Only `NotSent` is terminal, because only there is
            // "no order exists" a fact. Every later marker carries a resolvable
            // `UncertainPlacement`, so the expiry falls through to phase 2's
            // OWN budget and runs the same read-back every other uncertain
            // outcome gets -- what the options sibling already did.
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
                             BEFORE the POST left this process (local validation or a token \
                             mint/refresh, which rides TokenStore's own caller-supplied client and \
                             is not bounded by the order client's per-request timeout) -- NO ORDER \
                             WAS PLACED"
                        )));
                    }
                    PlaceProgress::PostSent(mut u) => {
                        u.cause = format!(
                            "the {secs}s placement-submit budget expired AFTER the POST was sent \
                             and before its response was interpreted, so the order MAY have landed"
                        );
                        *u
                    }
                    PlaceProgress::Acked(mut u) => {
                        let id = u.order_id.clone().unwrap_or_default();
                        u.cause = format!(
                            "the venue acked OrderID {id} and the {secs}s placement-submit budget \
                             then expired before the Route echo was interpreted -- the order IS \
                             live and stadium journaled no OrderAcked for it"
                        );
                        *u
                    }
                }
            }
        };
        // The resolve phase starts its OWN clock HERE -- fresh, regardless of how much
        // of `submit_budget` phase 1 actually used. This is the load-bearing
        // line: it is what makes a slow (but within-budget) submission unable
        // to starve resolution, which the pre-split single-budget design
        // could not guarantee.
        match tokio::time::timeout(resolve_budget, self.place_resolve(&submitted)).await {
            Ok(result) => result.inspect(|order| self.placed.add(&order.order_id)),
            Err(_elapsed) => {
                let secs = resolve_budget.as_secs_f64();
                Err(BrokerageError::AckedUnconfirmed(
                    match &submitted.order_id {
                        // The order id survives a resolve-timeout: this arm
                        // cannot lose an id it already has, and the id-less arm
                        // below states plainly that a read-back WAS attempted.
                        Some(id) => format!(
                            "tradestation place_order: {} (OrderID {id}), but confirming it via \
                         /orders and /historicalorders (including the read-back mitigation) \
                         exceeded its own {secs}s resolution budget -- the order IS live; reconcile will settle it",
                            submitted.cause,
                        ),
                        None => format!(
                            "tradestation place_order: {} -- the read-back mitigation that resolves \
                         this by (Symbol, TradeAction, Quantity) attribute match was ATTEMPTED but \
                         exceeded its own {secs}s resolution budget before concluding -- outcome \
                         UNKNOWN; reconcile will settle it",
                            submitted.cause,
                        ),
                    },
                ))
            }
        }
    }

    /// The read-back mitigation (a QUERY, not a retry), for a placement that may
    /// have landed with no `OrderID` in hand: TradeStation echoes no ref, so a
    /// lost POST cannot otherwise be adopted. Pauses ~1s, then queries open +
    /// historical orders filtered on `OpenedDateTime >=`
    /// [`orders::readback_floor`]`(t_pre)`, the exact
    /// `(Symbol, direction, Quantity)`, and the `LimitPrice` and `StopPrice`
    /// this placement asked for, an order [`orders::Placed::may_adopt`] refuses
    /// aside. Zero matches is `Err` (zero is not proof the order did not
    /// land); exactly one is adopted; two or more is `Err` naming every
    /// candidate. What each comparison is worth is in [`orders::matches_readback`]'s doc.
    ///
    /// It fires on four paths: a transport failure; a 2xx whose body would not
    /// decode; a 2xx carrying no locatable `OrderID`; and a 5xx, 408 or 429, which
    /// `orders::placement_outcome_unknown` classifies as the venue declining to
    /// say rather than saying no. It never fires on another 4xx or a 3xx: that
    /// order did not land, and querying for it would invite adopting somebody else's.
    async fn readback_after_uncertain_placement(
        &self,
        u: &UncertainPlacement,
        cause: &str,
    ) -> Result<OrderSnapshot, BrokerageError> {
        let UncertainPlacement {
            contract,
            side_wire,
            quantity,
            limit_price,
            stop_price,
            t_pre,
            ..
        } = u;
        let (contract, side_wire, quantity, limit_price, stop_price, t_pre) = (
            contract.as_str(),
            *side_wire,
            quantity.as_str(),
            limit_price.as_deref(),
            stop_price.as_deref(),
            *t_pre,
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        // ONE floor for both the query window and the in-memory comparison:
        // a query narrower than the comparison starves it.
        let floor = orders::readback_floor(t_pre);
        let (open, hist) = self.fetch_open_and_historical(floor).await.map_err(|e| {
            BrokerageError::Provider(format!(
                "place_order: {cause}, AND the read-back mitigation's own GET also failed ({e}) -- \
                 cannot determine whether the order landed; reconcile will settle it"
            ))
        })?;
        let mut candidates: Vec<TsOrder> = Vec::new();
        for order in open.into_iter().chain(hist) {
            if self.placed.may_adopt(&order)
                && !self.is_group_id(&order.order_id)
                && orders::matches_readback(
                    &order,
                    contract,
                    side_wire,
                    quantity,
                    limit_price,
                    stop_price,
                    floor,
                )
                .map_err(map_err)?
            {
                candidates.push(order);
            }
        }
        match orders::resolve_readback(&candidates) {
            ReadbackOutcome::NoMatch => Err(BrokerageError::Provider(format!(
                "place_order: {cause}; the read-back mitigation found ZERO orders matching \
                 (Symbol={contract}, TradeAction={side_wire}, Quantity={quantity}) opened at or \
                 after {floor} -- zero is NOT proof the order did not land; reconcile will settle it before retrying"
            ))),
            ReadbackOutcome::One(order) => {
                self.snapshot_from_order(order, orders::SnapshotPurpose::PlacementOrTracking)
            }
            ReadbackOutcome::Ambiguous(ids) => Err(BrokerageError::Provider(format!(
                "place_order: {cause}; the read-back mitigation found {} candidate orders matching \
                 (Symbol={contract}, TradeAction={side_wire}, Quantity={quantity}): {ids:?} -- \
                 cannot disambiguate which (if any) is this placement",
                candidates.len()
            ))),
        }
    }

    async fn status_impl(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        let order = self.locate_order(order_id, 0).await?;
        self.snapshot_from_order(&order, orders::SnapshotPurpose::PlacementOrTracking)
    }

    async fn orders_impl(
        &self,
        account: &str,
        since: jiff::Timestamp,
    ) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        self.check_account(account)?;
        // See `clamp_since_to_vendor_cap` for why the clamp
        // lives here rather than in the callers or in a refusal.
        let (effective_since, clamped) =
            clamp_since_to_vendor_cap(since, taji_plugin::clock::now());
        if clamped {
            LOOKBACK_CLAMP_WARNED.call_once(|| {
                log::warn!(
                    "tradestation orders_since: requested since={since} predates the vendor's \
                     MEASURED {VENDOR_MAX_LOOKBACK_DAYS}-calendar-day historicalorders lookback cap \
                     (since=today-731 returns 400 \"Date is out of range. The \
                     maximum lookback is 730 calendar days\"). Clamping to since={effective_since}. \
                     ORDERS OPENED BEFORE THAT INSTANT ARE INVISIBLE TO RECONCILE -- see \
                     taji-tradestation's clamp_since_to_vendor_cap. Logged once per process; every \
                     occurrence is at DEBUG."
                );
            });
            log::debug!(
                "tradestation orders_since: clamped since={since} to {effective_since} (vendor cap {VENDOR_MAX_LOOKBACK_DAYS}d)"
            );
        }
        let (open, hist) = self.fetch_open_and_historical(effective_since).await?;
        let mut all: Vec<TsOrder> = open.into_iter().chain(hist).collect();
        all.sort_by(|a, b| a.order_id.cmp(&b.order_id));
        all.dedup_by(|a, b| a.order_id == b.order_id);
        // A group's rows name each other; this decoder reads no link, so they
        // go to the one that folds children into their parent. Their ids route
        // status and cancel there too, which is how a relaunch finds them.
        let (grouped, all): (Vec<TsOrder>, Vec<TsOrder>) = all
            .into_iter()
            .partition(|o| !o.conditional_orders.is_empty());
        let groups = self.groups.snapshots(grouped, since)?;
        self.group_ids
            .lock()
            .expect("group_ids is never poisoned")
            .extend(groups.iter().map(|g| g.order_id.clone()));
        // An unparseable `OpenedDateTime` is an `Err`, never a dropped row:
        // a dropped live order becomes a position nobody owns in stadium's
        // reconcile view.
        //
        // The comparison uses the CALLER's `since`, not the clamped one: the
        // clamp narrows what the VENDOR will return, and re-filtering against
        // it would additionally hide open orders, which `/orders` returns with
        // no `since` at all regardless of age.
        let mut out = Vec::with_capacity(all.len());
        let mut skipped = orders::SkipLedger::new();
        for order in all {
            if orders::parse_opened_at(&order).map_err(map_err)? >= since {
                match self.snapshot_from_order(&order, orders::SnapshotPurpose::ReconcileView) {
                    Ok(snapshot) => out.push(snapshot),
                    // A row this endpoint WILL NOT DESCRIBE must not be able to brick every boot
                    // forever. The full argument, what this deliberately does not assert, and why
                    // such a row is NOT necessarily empty live on `orders::row_holds_nothing`: one
                    // impl, two callers.
                    //
                    // Everything else still REFUSES. A non-terminal row could be a live working
                    // order and one with executions could be a position; for those an undecodable
                    // field is exactly the ambiguity this crate must never paper over.
                    Err(e) => {
                        if !orders::row_holds_nothing(&order) {
                            return Err(e);
                        }
                        // One `warn!` per distinct set, not per row -- `skip_warned.warn` below, the same
                        // collapse the options arm takes and for the same reason. The measured
                        // case is 25 rows per pass on the options account; nothing distinguishes
                        // this arm except which account has the history, which is precisely the
                        // asymmetry that left it un-skipped for three days.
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
        out.extend(groups);
        Ok(out)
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

    async fn cancel_impl(&self, order_id: &str) -> Result<(), BrokerageError> {
        self.client
            .delete_json(&self.cancel_url(order_id))
            .await
            .map_err(map_err)?;
        Ok(())
    }
}

/// The RESPONSE-side `BuyOrSell` casing (`"Buy"`/`"Sell"`) -- distinct from
/// [`orders::trade_action`]'s REQUEST-side `"BUY"`/`"SELL"`. Both are real,
/// measured, and different; conflating them would silently break every
/// read-back match.
fn trade_action_response_casing(side: Side) -> &'static str {
    match side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    }
}

/// Format a `jiff::Timestamp` for TradeStation's `since=` query parameter,
/// rounded to whole seconds. Matches the MEASURED-WORKING full-datetime form
/// (`"2026-04-03T12:00:00Z"`) exactly; a caller-supplied `since` with
/// sub-second precision (e.g. the wall clock) is truncated first
/// rather than sent with a fractional-second suffix, which was never
/// measured.
pub(crate) fn since_query_param(ts: jiff::Timestamp) -> String {
    jiff::Timestamp::from_second(ts.as_second())
        .expect("truncating to whole seconds never leaves the valid range")
        .to_string()
}

/// The venue's own timezone. `/historicalorders` judges "today" against the
/// current trade date, and the trade date is an Eastern-time concept.
pub(crate) const VENUE_TZ: &str = "America/New_York";

/// The `since=` parameter for `/historicalorders`, or `None` when that endpoint
/// has nothing to add for this window.
///
/// # The measurement this encodes (2026-08-03, sim, market open)
///
/// `/historicalorders?since=X` answers
/// `400 "Date is out of range. Since date should be before today"` for EVERY
/// spelling of today -- `2026-08-03`, `2026-08-03T00:00:00Z`, and a full
/// timestamp alike -- and succeeds for yesterday and earlier.
///
/// The orders it declines to serve are not lost. `/orders` carries the current
/// trade date **in every state**: the same run saw 8 rows there of which 7 were
/// already closed (`FLL` filled, `REJ` rejected, `OUT` UROut). So the split
/// between the two endpoints is by **day**, not by open-vs-closed, and a window
/// lying inside today is covered by `/orders` alone.
///
/// `None` therefore means "`/orders` is complete for this window", never "give
/// up on part of it" -- which is why this returns an `Option` rather than
/// clamping `since` back to yesterday. Clamping would work, but it would send a
/// request whose entire answer is already known to be redundant, and it would
/// leave the caller unable to tell a covered window from a widened one.
///
/// # Known gap: the evening trade-date roll
///
/// The skip is unsafe **exactly when the venue's trade date runs AHEAD of our
/// Eastern calendar date**:
///
/// ```text
/// the skip fires when:        since_day >= our_today
/// the venue would serve iff:  since     <  venue_trade_date
/// so the skip is WRONG iff:   our_today <= since_day < venue_trade_date
///                        i.e. iff  venue_trade_date > our_today
/// ```
///
/// CME rolls at 17:00 CT (18:00 ET). So at 18:30 ET on a Monday the venue's
/// trade date is Tuesday while `our_today` is still Monday:
///
/// | | value at 18:30 ET Monday |
/// |---|---|
/// | `our_today` (this function) | Monday |
/// | venue trade date | Tuesday |
/// | `since` = Monday, so `since_day >= our_today` | **skip** |
/// | would the venue have served it? `Mon < Tue` | **yes** |
/// | does `/orders` still carry it? it now serves Tuesday | **no** |
///
/// Monday's filled orders are therefore invisible to `orders_since` and
/// `order_status` from the evening roll until ET midnight. A strategy that
/// trades the overnight CME session and reconciles through it meets this
/// window; one that flattens by 16:00 ET rarely does.
///
/// The fix is to stop modelling the venue's trade date on the client: always
/// ask (after [`clamp_since_to_vendor_cap`]), and treat the venue's own
/// `400 "... Since date should be before today"` as the COVERED signal -- an
/// empty historical half -- while any other 400 (the 730-day cap) stays a real
/// error. It moves logic into `fetch_open_and_historical` in BOTH adapters,
/// and the roll instant across `/orders` and `/historicalorders` is
/// unmeasured.
///
/// `TsOptionsBroker`'s read-back asks for `now - 10 min`, which is always
/// inside today, so without the skip every open-market placement's read-back
/// would 400. `TsFuturesBroker`'s `LOCATE_LOOKBACK` is 7 days.
pub(crate) fn historical_since_param(
    since: jiff::Timestamp,
    now: jiff::Timestamp,
) -> Option<String> {
    let day = |ts: jiff::Timestamp| ts.in_tz(VENUE_TZ).map(|z| z.date());
    // A timezone lookup that fails is not a reason to skip the historical half:
    // that would silently narrow a reconcile window. Fall through to asking,
    // and let the venue's own 400 be loud if the window really was inside today.
    let (Ok(since_day), Ok(today)) = (day(since), day(now)) else {
        return Some(since_query_param(since));
    };
    if since_day >= today {
        None
    } else {
        Some(since_query_param(since))
    }
}

/// How far `place_submit` had got when ITS budget ([`PLACE_PHASE_BUDGET`])
/// expired. Recorded under a `Mutex` the in-flight future writes and the
/// timeout arm reads, because "the POST never left this process" and "the
/// venue acked OrderID X" demand opposite responses and a bare
/// `Elapsed` says neither. Scoped to submission ONLY (module doc, "Two
/// independent budgets") -- `place_resolve`'s own
/// timeout arm builds its message directly from the [`UncertainPlacement`] it
/// was resolving, which already carries everything `place_submit` knew, so it
/// has no need of this mutex.
#[derive(Debug, Clone, PartialEq)]
enum PlaceProgress {
    /// Nothing has left the process: local validation, request construction,
    /// or the token mint/refresh.
    NotSent,
    /// The POST was handed to `reqwest` and its outcome is not yet known.
    ///
    /// Carries the placement skeleton so a submit-budget expiry can RESOLVE
    /// this rather than discard it -- see the type's doc for why it holds an
    /// [`UncertainPlacement`] at all.
    PostSent(Box<UncertainPlacement>),
    /// The venue returned 2xx and an id was read out of the body. Reachable
    /// within `place_submit`'s OWN budget only in the narrow synchronous
    /// window between reading the id and finishing the `Route` check --
    /// answering from the id is `place_resolve`'s job, on a separate budget
    /// this marker does not track.
    Acked(Box<UncertainPlacement>),
}

/// Set the shared progress marker. Never holds the guard across an `await`
/// (`clippy::await_holding_lock`); poison-tolerant because the only writer is
/// this function and it cannot panic while holding.
fn set_progress(progress: &Mutex<PlaceProgress>, value: PlaceProgress) {
    *progress
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// Bound a whole operation, not just its individual requests.
///
/// The timeout maps to [`BrokerageError::Network`] deliberately: it is an
/// UNKNOWN OUTCOME, so the order is left open for the next refresh pass rather
/// than concluded.
pub(crate) async fn with_budget<T, F>(
    budget: Duration,
    what: &str,
    fut: F,
) -> Result<T, BrokerageError>
where
    F: Future<Output = Result<T, BrokerageError>>,
{
    match tokio::time::timeout(budget, fut).await {
        Ok(result) => result,
        Err(_elapsed) => Err(BrokerageError::Network(format!(
            "tradestation {what} exceeded its {}s total-operation budget -- the per-request timeout \
             ({}s) does not bound a token mint on TokenStore's own client or a multi-request \
             operation, so this budget does; outcome UNKNOWN",
            budget.as_secs(),
            ORDER_CLIENT_TIMEOUT.as_secs()
        ))),
    }
}

/// Map this crate's internal `TsError` to `taji_plugin::vendor::brokerage::BrokerageError` at
/// the `ExecutionOps` boundary.
///
/// # Recoverable first
///
/// [`TsError::is_recoverable`] already encodes "is this worth another attempt"
/// -- a 5xx, 408 or bare 429 is, a decode failure and another 4xx are not -- so those
/// map to an unknown outcome, never [`BrokerageError::Provider`]'s
/// definite failure. A budget's refusal or a
/// 429 naming its resource is [`BrokerageError::RateLimited`], carrying its
/// release; a place's 429 never arrives as one (`TsClient::post_json`).
///
/// Safe on the write paths, checked at both: `place_order`'s only non-
/// `OrderRejected` error arm returns without retrying
/// (`stadium/src/actor.rs`), and the cancel path deliberately concludes
/// nothing from a cancel error of any kind and lets the refresh pass decide
/// (`stadium/src/actor.rs`). Neither re-sends a write on `Network`.
///
/// # Why this is `pub` rather than `pub(crate)`
///
/// It is the crate's ONE `TsError -> BrokerageError` mapping for callers
/// outside it as well: an account-value capability over
/// [`crate::balances::fetch_money`] has to report the same failures in the
/// same vocabulary, and a second copy would be a second answer to "is a 503
/// worth another attempt".
pub fn map_err(e: TsError) -> BrokerageError {
    if let TsError::RateLimited { retry_after_ms, .. } = e {
        return BrokerageError::RateLimited { retry_after_ms };
    }
    if e.is_recoverable() {
        return BrokerageError::Network(e.to_string());
    }
    // Exhaustive match (not a wildcard arm) so a future `TsError` variant
    // forces this file to be revisited rather than silently falling into a
    // generic bucket. The arms reachable only when `is_recoverable()` is false
    // are annotated as such.
    match e {
        TsError::Auth(m) | TsError::SignIn(m) => BrokerageError::Auth(m),
        // A refusal inside a 2xx (`TsClient::put_json`, `delete_json`): nothing moved.
        TsError::Api {
            status: status @ 200..=299,
            message,
        } => BrokerageError::Refused {
            status,
            body: message,
        },
        // 5xx, 408 and bare 429 are recoverable and returned above; this arm sees the
        // rest (4xx, 3xx -- a 307 arrives here because the order client
        // refuses to follow redirects).
        TsError::Api { status, message } => {
            BrokerageError::Provider(format!("tradestation {status}: {message}"))
        }
        TsError::Json(inner) => BrokerageError::Provider(format!("json decode: {inner}")),
        TsError::InvalidRequest(m) => BrokerageError::Provider(m),
        TsError::UnrecognizedValue(m) => BrokerageError::Provider(m),
        // `Transport`/`Lost`/`StreamStalled` are recoverable and `RateLimited` mapped, above.
        // These remaining stream/stamp variants are not reachable from any
        // code path in this module (no streaming, no bar-stamp conversion) --
        // kept in the match so a future TsError variant is forced through
        // review here rather than silently defaulting.
        TsError::Transport(_)
        | TsError::Lost(_)
        | TsError::StreamStalled { .. }
        | TsError::RateLimited { .. }
        | TsError::StreamControl { .. }
        | TsError::StreamFrame(_)
        | TsError::Stamp(_) => BrokerageError::Provider(format!(
            "unexpected non-order-execution error on the order-execution path: {e}"
        )),
    }
}

/// A placement POST's failure: a connection that never opened or a held
/// budget sent nothing, a 4xx is the venue refusing the order, while a
/// transport fault after it, a 5xx, 408 or 429, or a 2xx that did not decode may
/// have placed the order.
pub(crate) fn map_place_err(e: TsError) -> BrokerageError {
    match e {
        TsError::Transport(t) if t.is_connect() => BrokerageError::NotSent(t.to_string()),
        TsError::Transport(t) => BrokerageError::AckedUnconfirmed(t.to_string()),
        TsError::Lost(why) => BrokerageError::AckedUnconfirmed(why),
        TsError::Json(j) => {
            BrokerageError::AckedUnconfirmed(format!("2xx whose body did not decode: {j}"))
        }
        TsError::Api { status, message } if orders::placement_outcome_unknown(status) => {
            BrokerageError::AckedUnconfirmed(format!("tradestation {status}: {message}"))
        }
        TsError::Api {
            status: status @ 400..=499,
            message,
        } => BrokerageError::Refused {
            status,
            body: message,
        },
        other => map_err(other),
    }
}

/// A placement's token fetch failing before the POST leaves: no order was
/// placed, so it answers `NotSent`, never `Network`'s "may have landed". A 429
/// stays `RateLimited`, which stadium already reads as nothing created.
pub(crate) fn map_unsent_err(e: TsError) -> BrokerageError {
    match map_err(e) {
        limited @ BrokerageError::RateLimited { .. } => limited,
        e => BrokerageError::NotSent(format!(
            "the token fetch before the placement POST failed -- NO ORDER WAS PLACED: {e}"
        )),
    }
}

// ---- FuturesOps: the per-asset-class surface (owns all the logic) ----

impl FuturesOps for TsFuturesBroker {
    fn place_future_order(
        &self,
        _token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        // `_token`: this adapter rides TsClient's own authenticated
        // TokenStore, not a per-call token.
        let intent = intent.clone();
        Box::pin(async move {
            self.place_future_order_with_budgets(intent, PLACE_PHASE_BUDGET, PLACE_PHASE_BUDGET)
                .await
        })
    }

    fn future_order_status(
        &self,
        _token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let order_id = order_id.to_string();
        Box::pin(async move {
            with_budget(READ_OP_BUDGET, "order_status", self.status_impl(&order_id)).await
        })
    }

    fn future_orders(
        &self,
        _token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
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

    fn future_positions(
        &self,
        _token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let account = account.to_string();
        Box::pin(async move {
            with_budget(READ_OP_BUDGET, "positions", self.positions_impl(&account)).await
        })
    }

    fn cancel_future_order(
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
}

// ---- ExecutionOps: the neutral surface stadium consumes (thin dispatch) ----
//
// This adapter routes FUTURES only. `place_order` dispatches on `intent.kind`:
// a group to `groups`, anything else to `place_future_order`, which refuses
// any non-Future kind with Unsupported. Status and cancel go to `groups` for a
// group's ids and to the futures methods for every other.

/// The future cell of the venue's protection axis (declared, never
/// probed): a bracket as one `OSO BRK` group on an entry, depth 1, and the
/// held-position pair `BRK`, and a standalone GTC stop resting over held
/// contracts, as equity's (`plugins/tradestation/README.md ## Orders`).
/// Duplicate protectives stay `Unverified`. Each class is declared by the
/// adapter that trades it; equity and option are the other two adapters'.
pub fn tradestation_protection() -> ProtectionMatrix {
    ProtectionMatrix {
        future: ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(1),
            oco: true,
            resting_protective: RestingProtective::Scoped(ProtectiveScope {
                direction: DirectionScope::Any,
                structure: StructureScope::Any,
                sessions: SessionSet::regular_only(),
                entry_window: None,
            }),
            ..ProtectionCapability::default()
        },
        ..ProtectionMatrix::default()
    }
}

/// What this adapter trades. Free-standing so the coverage map can read it
/// without a credential, the way [`tradestation_protection`] is read.
pub fn ts_futures_capabilities() -> CapabilityMatrix {
    CapabilityMatrix {
        future: AssetCapability {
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
                // A `SELL` with nothing held opens a short (`TradeAction`:
                // BUY/SELL for futures).
                short: Tri::Yes,
                // Activation rules and `ShowOnlyQuantity`: `AllOrNone` is
                // "Valid for Equities and Options"; the rest take an equity.
                constraints: vec![
                    ConstraintWord::Activate,
                    ConstraintWord::ActivateAt,
                    ConstraintWord::ShowOnly,
                ],
                ..OrderCoverage::default()
            },
        },
        ..CapabilityMatrix::default()
    }
}

impl ExecutionOps for TsFuturesBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        ts_futures_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        tradestation_protection()
    }

    /// `None` -- deliberately. TradeStation echoes no caller-supplied ref: 5
    /// candidate fields/headers (`ClientOrderID`, `ClOrdID`, `OrderConfirmID`,
    /// `OrderConfirmId`, an `Idempotency-Key` header) were tested directly
    /// against the `orderconfirm` preview, none honoured there, none echoed
    /// anywhere in the response, and two identical request bodies mint two distinct
    /// `OrderConfirmID`s. `OrderConfirmID` IS honoured as a venue dedupe key
    /// (module doc) but never echoed on any `/orders` row, so this adapter
    /// does not stake a ref stadium could never verify.
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        None
    }

    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        match &intent.kind {
            // SIM refuses every documented body for one (measured 2026-10-08).
            OrderKind::Order {
                instrument: Instrument::FutureOption { .. },
                ..
            } => {
                let refused = BrokerageError::unsent(BROKER_ID, "future_option");
                Box::pin(async move { Err(refused) })
            }
            OrderKind::Order { exits, .. }
                if !exits.is_empty() && intent.kind.class() == InstrumentClass::Future =>
            {
                let placed = self.groups.place_order(token, intent);
                Box::pin(async move {
                    let snap = placed.await?;
                    self.group_ids
                        .lock()
                        .expect("group_ids is never poisoned")
                        .insert(snap.order_id.clone());
                    Ok(snap)
                })
            }
            _ => self.place_future_order(token, intent),
        }
    }

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        if self.is_group_id(order_id) {
            return self.groups.order_status(token, order_id);
        }
        self.future_order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.future_orders(token, account, since)
    }

    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.future_positions(token, account)
    }

    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        if self.is_group_id(order_id) {
            return self.groups.cancel_order(token, order_id);
        }
        self.cancel_future_order(token, order_id)
    }

    /// The equity path's `PUT orders/{id}`, which the spec serves on a
    /// `Futures` account.
    fn replace_order(
        &self,
        token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        self.groups.replace_order(token, order_id, req)
    }

    /// A `FLL` entry still lists its `OSO` children, and a `PUT` on either
    /// moves it with the same `OrderID` (SIM 2026-11-04, MNQZ26).
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        match class {
            InstrumentClass::Future => Tri::Yes,
            _ => Tri::No,
        }
    }

    /// `TsEquityBroker` spells the `orderconfirm` body of a future and its
    /// groups.
    fn preview_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<taji_plugin::vendor::brokerage::OrderPreview, BrokerageError>,
                > + Send
                + '_,
        >,
    > {
        self.groups.preview_order(token, intent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use rust_decimal::Decimal;
    use taji_plugin::vendor::brokerage::{Exec, IntentError, OrderSource, Tif};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::auth::TokenStore;
    use crate::http::Env;
    use crate::ratelimit::RateLimits;
    use taji_plugin::vendor::brokerage::EquitySession;

    const ACCOUNT: &str = "SIM123456M";

    fn seeded_tokens() -> TokenStore {
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        tokens
    }

    /// A `TsFuturesBroker` pointed at a wiremock server via the `cfg(test)`
    /// `with_test_base` seam. Built through the REAL constructor, so every
    /// wiremock test below exercises the constructor's own `reqwest::Client`
    /// (no redirects, explicit timeout) rather than one the test assembled --
    /// which is the point. Real `Env::Sim` guard/URL
    /// resolution stays exercised by `dummy_broker`'s network-less tests.
    fn broker_at(server: &MockServer) -> TsFuturesBroker {
        TsFuturesBroker::new(
            "test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            ACCOUNT.to_string(),
            ACCOUNT.to_string(),
            groups().with_test_base(server.uri()),
        )
        .unwrap()
        .with_test_base(server.uri())
    }

    fn groups() -> TsEquityBroker {
        TsEquityBroker::new(
            "test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            ACCOUNT.to_string(),
            ACCOUNT.to_string(),
        )
        .unwrap()
    }

    fn dummy_broker() -> TsFuturesBroker {
        TsFuturesBroker::new(
            "test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            ACCOUNT.to_string(),
            ACCOUNT.to_string(),
            groups(),
        )
        .unwrap()
    }

    /// The money-path half of `TsClient::with_transient_retry`'s opt-in contract.
    ///
    /// `http`'s `an_execution_client_hands_a_504_straight_back_without_waiting`
    /// proves the DEFAULT client does not retry. It does not prove that THIS
    /// broker uses the default -- appending `.with_transient_retry()` in `new`
    /// leaves that test green and every test in this module green too:
    /// `a_503_on_a_read_surfaces_as_a_retryable_error_end_to_end` asserts only
    /// the error shape, and three sends plus 6s of sleep still fits inside
    /// `READ_OP_BUDGET`. Verified by making exactly that edit -- the suite went
    /// from 1.0s to 6.01s and stayed green everywhere except here.
    #[test]
    fn the_order_path_client_never_retries_a_transient_5xx() {
        assert!(
            !dummy_broker().client.transient_retry(),
            "an order-path read runs under READ_OP_BUDGET / PLACE_PHASE_BUDGET, \
             and place_resolve's read-back is the one mechanism that can identify \
             a placement whose POST answer was lost -- spending its budget on sleep \
             is how that order becomes unresolvable. Only bulk clients opt in."
        );
    }

    fn future_intent(qty: i64, exec: Exec, tif: Tif) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: ACCOUNT.to_string(),
            source: OrderSource::Seat("seat".to_string()),
            ref_price: Decimal::from(21000),
            ref_price_asof: "2026-07-31T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 9,
                },
                side: Side::Buy,
                qty: Decimal::from(qty),
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    // ---------------------------------------------- broker_id / caps / ref --

    #[test]
    fn broker_id_is_tradestation_futures_never_sim() {
        assert_eq!(dummy_broker().broker_id(), "tradestation_futures");
    }

    #[test]
    fn expected_ref_is_always_none() {
        let b = dummy_broker();
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        assert_eq!(b.expected_ref(&intent), None);
    }

    #[test]
    fn capabilities_report_future_only() {
        let caps = dummy_broker().capabilities();
        assert!(caps.future.trade);
        assert!(caps.future.data);
        assert!(!caps.future.multi_leg);
        assert!(!caps.equity.trade);
        assert!(!caps.option.trade);
        assert!(!caps.crypto.trade);
    }

    // -------------------------------------------------- place_order guards --

    #[tokio::test]
    async fn place_order_rejects_a_non_future_kind() {
        let b = dummy_broker();
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(50000, 2),
            ref_price_asof: "2026-07-31T14:29:55Z".parse().unwrap(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "QQQ".to_string(),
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
        let err = b.place_order("token", &intent).await.unwrap_err();
        assert!(matches!(err, BrokerageError::Unsupported(_)), "got {err:?}");
    }

    /// A future option is refused by name: no documented v3 body places one
    /// (`plugins/tradestation/README.md` ## Orders); the walk read "requires a
    /// future order" (measured 2026-10-08).
    #[tokio::test]
    async fn a_future_option_is_unsent() {
        let mut intent = future_intent(1, Exec::Limit(Decimal::new(975, 0)), Tif::Day);
        if let OrderKind::Order { instrument, .. } = &mut intent.kind {
            *instrument = Instrument::FutureOption {
                contract: "NQZ26 C30750".into(),
            };
        }
        let err = dummy_broker()
            .place_order("token", &intent)
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            BrokerageError::unsent(BROKER_ID, "future_option").to_string()
        );
    }

    /// `StopMarket` carries `StopPrice` alone; `StopLimit` both prices.
    #[tokio::test]
    async fn the_stops_are_the_specs_order_types() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"Error": "BadRequest", "Message": "refused in test"}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        for (exec, tif) in [
            (Exec::Stop(Decimal::from(40000)), Tif::Gtc),
            (
                Exec::StopLimit {
                    stop: Decimal::from(40000),
                    limit: Decimal::from(40010),
                },
                Tif::Gtc,
            ),
            (
                Exec::TrailingStop(taji_plugin::vendor::brokerage::intent::Trail::Amount(
                    Decimal::from(2000),
                )),
                Tif::Gtd(taji_plugin::vendor::brokerage::GoodTill::Date(
                    jiff::civil::date(2026, 12, 18),
                )),
            ),
            (Exec::Limit(Decimal::from(20000)), Tif::Fok),
        ] {
            assert!(
                b.place_future_order("token", &future_intent(1, exec, tif))
                    .await
                    .is_err()
            );
        }
        let posts: Vec<serde_json::Value> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method == wiremock::http::Method::POST)
            .map(|r| r.body_json().unwrap())
            .collect();
        assert_eq!(posts[0]["OrderType"], "StopMarket");
        assert_eq!(posts[0]["StopPrice"], "40000");
        assert!(posts[0].get("LimitPrice").is_none());
        assert_eq!(posts[1]["OrderType"], "StopLimit");
        assert_eq!(posts[1]["StopPrice"], "40000");
        assert_eq!(posts[1]["LimitPrice"], "40010");
        assert_eq!(posts[2]["OrderType"], "StopMarket");
        assert!(posts[2].get("StopPrice").is_none());
        assert_eq!(
            posts[2]["AdvancedOptions"],
            serde_json::json!({"TrailingStop": {"Amount": "2000"}})
        );
        assert_eq!(
            posts[2]["TimeInForce"],
            serde_json::json!({"Duration": "GTD", "Expiration": "2026-12-18T00:00:00Z"})
        );
        assert_eq!(
            posts[3]["TimeInForce"],
            serde_json::json!({"Duration": "FOK"})
        );
    }

    /// Activation rules ride as `AdvancedOptions`; `AllOrNone`, which the spec
    /// states for equities and options, is refused before the wire.
    #[tokio::test]
    async fn constraints_ride_as_advanced_options_and_all_or_none_is_refused() {
        use taji_plugin::vendor::brokerage::intent::{Constraints, Join, Predicate, PriceRule};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"Error": "BadRequest", "Message": "refused in test"}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let constrained = |c: Constraints| {
            let mut intent = future_intent(1, Exec::Limit(Decimal::from(20000)), Tif::Gtc);
            if let OrderKind::Order { constraints, .. } = &mut intent.kind {
                *constraints = Some(c);
            }
            intent
        };
        let rule = Constraints {
            activate: vec![taji_plugin::vendor::brokerage::intent::Rule::Price(
                PriceRule {
                    symbol: "MNQZ26".into(),
                    predicate: Predicate::Gt,
                    price: Decimal::from(60000),
                    join: Join::And,
                    trigger: None,
                    judge: None,
                },
            )],
            ..Constraints::default()
        };
        assert!(
            b.place_future_order("token", &constrained(rule))
                .await
                .is_err()
        );
        let posts: Vec<serde_json::Value> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method == wiremock::http::Method::POST)
            .map(|r| r.body_json().unwrap())
            .collect();
        assert_eq!(
            posts[0]["AdvancedOptions"],
            serde_json::json!({
                "MarketActivationRules": [{
                    "RuleType": "Price", "Symbol": "MNQZ26", "Predicate": "Gt",
                    "TriggerKey": "STT", "Price": "60000", "LogicOperator": "And"
                }]
            })
        );

        let aon = constrained(Constraints {
            all_or_none: true,
            ..Constraints::default()
        });
        match dummy_broker().place_future_order("token", &aon).await {
            Err(BrokerageError::Unsupported(words)) => {
                assert_eq!(words, "tradestation does not send all_or_none on a future");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        let pegged = constrained(Constraints {
            peg: Some(taji_plugin::vendor::brokerage::Peg::Best),
            ..Constraints::default()
        });
        match dummy_broker().place_future_order("token", &pegged).await {
            Err(BrokerageError::Unsupported(words)) => assert_eq!(
                words,
                "tradestation does not send peg on a future: equities only"
            ),
            other => panic!("expected Unsupported, got {other:?}"),
        }
        for (word, c) in [
            (
                "book_only",
                Constraints {
                    book_only: true,
                    ..Constraints::default()
                },
            ),
            (
                "add_liquidity",
                Constraints {
                    add_liquidity: true,
                    book_only: true,
                    ..Constraints::default()
                },
            ),
            (
                "discretionary_price",
                Constraints {
                    discretionary_price: Some(Decimal::ONE),
                    ..Constraints::default()
                },
            ),
        ] {
            match dummy_broker()
                .place_future_order("token", &constrained(c))
                .await
            {
                Err(BrokerageError::Unsupported(words)) => assert_eq!(
                    words,
                    format!("tradestation does not send {word} on a future: equities only")
                ),
                other => panic!("{word}: expected Unsupported, got {other:?}"),
            }
        }
        let shown = constrained(Constraints {
            show_only: Some(Decimal::from(2)),
            ..Constraints::default()
        });
        assert!(b.place_future_order("token", &shown).await.is_err());
        let last: serde_json::Value = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .rfind(|r| r.method == wiremock::http::Method::POST)
            .unwrap()
            .body_json()
            .unwrap();
        assert_eq!(
            last["AdvancedOptions"],
            serde_json::json!({"ShowOnlyQuantity": "2"})
        );
        let routed = constrained(Constraints {
            route: Some("CME".into()),
            ..Constraints::default()
        });
        match dummy_broker().place_future_order("token", &routed).await {
            Err(BrokerageError::Unsupported(words)) => assert_eq!(
                words,
                "tradestation does not send route on a future: the venue lists none"
            ),
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn place_order_rejects_a_fractional_contract_count() {
        let b = dummy_broker();
        let mut intent = future_intent(1, Exec::Market, Tif::Ioc);
        if let OrderKind::Order { qty, .. } = &mut intent.kind {
            *qty = Decimal::new(15, 1); // 1.5
        }
        let err = b.place_future_order("token", &intent).await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "got {err:?}",
        );
    }

    #[tokio::test]
    async fn place_order_rejects_zero_qty_before_any_network_call() {
        let b = dummy_broker();
        let intent = future_intent(0, Exec::Market, Tif::Ioc);
        let err = b.place_future_order("token", &intent).await.unwrap_err();
        // IntentError::NonPositiveQty maps to OrderRejected in place_submit.
        assert!(
            matches!(err, BrokerageError::OrderRejected(m) if m == IntentError::NonPositiveQty(Decimal::ZERO).to_string())
        );
    }

    // ------------------------------------------------ account-scope guard --

    #[tokio::test]
    async fn orders_since_refuses_a_call_for_a_different_account() {
        let b = dummy_broker();
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let err = b
            .orders_since("token", "SOME-OTHER-ACCOUNT", since)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn positions_refuses_a_call_for_a_different_account() {
        let b = dummy_broker();
        let err = b
            .positions("token", "SOME-OTHER-ACCOUNT")
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "got {err:?}");
    }

    // ---------------------------------------------------------- positions --

    #[tokio::test]
    async fn positions_returns_ok_empty_on_the_measured_flat_shape() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/positions")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Positions": []})),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let positions = b.positions("token", ACCOUNT).await.unwrap();
        assert!(positions.is_empty());
    }

    /// The label callers pass is not the venue's id: the check takes the label,
    /// the URL carries the venue's `AccountID`.
    #[tokio::test]
    async fn positions_answers_the_label_and_reads_the_venue_account() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/positions")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Positions": []})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let b = TsFuturesBroker::new(
            "test",
            Env::Sim,
            seeded_tokens(),
            Arc::new(RateLimits::new()),
            ACCOUNT,
            "tradestation_paper_456M",
            groups(),
        )
        .unwrap()
        .with_test_base(server.uri());
        assert!(
            b.positions("token", "tradestation_paper_456M")
                .await
                .unwrap()
                .is_empty()
        );
        b.positions("token", ACCOUNT)
            .await
            .expect_err("the venue id is not the label");
    }

    #[tokio::test]
    async fn positions_fails_closed_on_a_failed_venue_read_never_ok_empty() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/positions")))
            .respond_with(
                ResponseTemplate::new(500).set_body_json(
                    serde_json::json!({"Error": "InternalError", "Message": "boom"}),
                ),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        assert!(
            b.positions("token", ACCOUNT).await.is_err(),
            "a failed venue read must be Err, never Ok(vec![])"
        );
    }

    // -------------------------------------------------------- orders_since --

    #[tokio::test]
    async fn orders_since_fails_closed_when_the_open_orders_get_fails() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(500).set_body_json(
                    serde_json::json!({"Error": "InternalError", "Message": "boom"}),
                ),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        assert!(b.orders_since("token", ACCOUNT, since).await.is_err());
    }

    #[tokio::test]
    async fn orders_since_fails_closed_when_the_historical_orders_get_fails_even_if_open_succeeds()
    {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{ACCOUNT}/historicalorders"
            )))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"Error": "BadRequest", "Message": "since date is not provided"}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let err = b.orders_since("token", ACCOUNT, since).await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::Provider(_)),
            "open half succeeding must not mask the historical half failing: {err:?}"
        );
    }

    fn measured_filled_order_json() -> serde_json::Value {
        serde_json::json!({
          "AccountID": ACCOUNT, "ClosedDateTime": "2026-08-12T13:52:41Z", "CommissionFee": "0.5",
          "ConversionRate": "1", "Currency": "USD", "Duration": "IOC", "FilledPrice": "20100.75",
          "Legs": [{
            "AssetType": "FUTURE", "BuyOrSell": "Buy", "ExecQuantity": "1", "ExecutionPrice": "20100.75",
            "ExpirationDate": "2026-09-19T00:00:00Z", "QuantityOrdered": "1", "QuantityRemaining": "0",
            "Symbol": "MNQU26", "Underlying": "MNQ"
          }],
          "OpenedDateTime": "2026-08-12T13:52:40Z", "OrderID": "999000111", "OrderType": "Market",
          "PriceUsedForBuyingPower": "20100.5", "Status": "FLL", "StatusDescription": "Filled",
          "UnbundledRouteFee": "0"
        })
    }

    /// A filled MNQU26 buy stamped NOW, to whole seconds -- the vendor's own
    /// `OpenedDateTime` granularity (measured). The
    /// read-back filters on `OpenedDateTime >= readback_floor(t_pre)`, so a
    /// candidate for it has to be contemporaneous the way a real just-placed
    /// order is; the frozen `measured_filled_order_json` fixture cannot be.
    fn readback_candidate_json() -> serde_json::Value {
        let now = jiff::Timestamp::from_second(taji_plugin::clock::now().as_second())
            .unwrap()
            .to_string();
        serde_json::json!({
          "AccountID": ACCOUNT, "ClosedDateTime": now, "CommissionFee": "0.5",
          "ConversionRate": "1", "Currency": "USD", "Duration": "IOC", "FilledPrice": "20100.75",
          "Legs": [{
            "AssetType": "FUTURE", "BuyOrSell": "Buy", "ExecQuantity": "1", "ExecutionPrice": "20100.75",
            "ExpirationDate": "2026-09-19T00:00:00Z", "QuantityOrdered": "1", "QuantityRemaining": "0",
            "Symbol": "MNQU26", "Underlying": "MNQ"
          }],
          "OpenedDateTime": now, "OrderID": "999000222", "OrderType": "Market",
          "PriceUsedForBuyingPower": "20100.5", "Status": "FLL", "StatusDescription": "Filled",
          "UnbundledRouteFee": "0"
        })
    }

    async fn mount_empty_open_orders(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(server)
            .await;
    }

    /// `/orders` carrying rows. This is where a JUST-PLACED order actually
    /// lives: the endpoint holds the current trade date in every state, so the
    /// read-back's window (moments ago) is served entirely from here. Measured
    /// 2026-08-03 -- 8 rows, 7 of them already closed.
    async fn mount_open_orders(server: &MockServer, orders: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": orders})),
            )
            .mount(server)
            .await;
    }

    async fn mount_historical_orders(server: &MockServer, orders: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{ACCOUNT}/historicalorders"
            )))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": orders})),
            )
            .mount(server)
            .await;
    }

    /// Every `since=` value the adapter actually put on the wire, in order.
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

    #[tokio::test]
    async fn orders_since_returns_a_filled_snapshot_from_the_historical_half() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{ACCOUNT}/historicalorders"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Errors": [], "Orders": [measured_filled_order_json()]}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let snaps = b.orders_since("token", ACCOUNT, since).await.unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].order_id, "999000111");
        assert_eq!(snaps[0].state, "filled");
        assert_eq!(snaps[0].ref_id, None);
        assert_eq!(snaps[0].legs[0].executions.len(), 1);
        assert_eq!(
            snaps[0].legs[0].executions[0].execution_id.as_deref(),
            Some("999000111:0")
        );
    }

    // ------------------------------------- a terminal PARTIAL fill --

    /// A 3-lot IOC market order that filled 1 and had the remainder cancelled:
    /// v3 `FLP`, "Partial Fill (UROut)". This is not an exotic case for this
    /// adapter -- it is what an IOC market order does on a thin NQ book.
    fn partially_filled_order_json(order_id: &str) -> serde_json::Value {
        let mut row = measured_filled_order_json();
        row["OrderID"] = serde_json::json!(order_id);
        row["Status"] = serde_json::json!("FLP");
        row["StatusDescription"] = serde_json::json!("Partial Fill (UROut)");
        row["Legs"][0]["QuantityOrdered"] = serde_json::json!("3");
        row["Legs"][0]["QuantityRemaining"] = serde_json::json!("0");
        row
    }

    /// Refusing this row would fail the whole `orders_since` pass;
    /// `/historicalorders` re-serves it for the entire 729-day window, so it
    /// would fail every later pass too -- reconcile exhausts its retry budget,
    /// halts, and the node cannot boot again.
    #[tokio::test]
    async fn a_historical_partial_fill_does_not_fail_an_orders_since_pass() {
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(
            &server,
            serde_json::json!([partially_filled_order_json("999000333")]),
        )
        .await;

        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let snaps = broker_at(&server)
            .orders_since("token", ACCOUNT, since)
            .await
            .expect("a partially-filled IOC order is an ordinary thin-book outcome, not a reason to halt");
        assert_eq!(snaps.len(), 1, "reconcile has to be told the order exists");
        assert_eq!(snaps[0].order_id, "999000333");
        assert_eq!(
            snaps[0].state, "cancelled",
            "FLP's remainder was cancelled, and NOT \"filled\": 1 of 3 contracts executed"
        );
        // The executions are CARRIED, not withheld. Stadium's
        // Phase B/C patch journals a `LegFilled` per execution -- withholding
        // them here would journal a terminal for an order whose one executed
        // contract never reached the ledger.
        assert_eq!(
            snaps[0].legs[0].executions.len(),
            1,
            "the contract that DID execute must be reported"
        );
        assert_eq!(
            snaps[0].legs[0].executions[0].execution_id.as_deref(),
            Some("999000333:0")
        );
        assert_eq!(
            snaps[0].legs[0].executions[0].quantity,
            rust_decimal::Decimal::ONE,
            "1 of the 3 ordered contracts"
        );
    }

    /// The half that must NOT have moved: the same row on the TRACKING path is
    /// still refused rather than journaled as `Filled`. One without the other
    /// would trade one defect for another.
    #[tokio::test]
    async fn the_same_partial_fill_still_refuses_on_the_tracking_path() {
        let server = MockServer::start().await;
        mount_open_orders(
            &server,
            serde_json::json!([partially_filled_order_json("999000333")]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let err = broker_at(&server)
            .order_status("token", "999000333")
            .await
            .expect_err("journaling Filled for 1 of 3 contracts reports a quantity the venue never executed");
        let msg = format!("{err}");
        assert!(
            msg.contains("999000333"),
            "the refusal must name the row: {msg}"
        );
        assert!(
            msg.contains("QuantityOrdered of 3"),
            "and the shortfall: {msg}"
        );
        assert!(
            msg.contains("placement/tracking path"),
            "and which question was being asked: {msg}"
        );
    }

    /// The cursor is followed on the futures path too, and `pageSize` is on
    /// every order URL this adapter builds.
    #[tokio::test]
    async fn a_paginated_historical_read_is_followed_and_every_url_carries_page_size() {
        use wiremock::matchers::query_param;
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        let hist = format!("/v3/brokerage/accounts/{ACCOUNT}/historicalorders");
        Mock::given(method("GET"))
            .and(path(hist.clone()))
            .and(query_param("nextToken", "cur-A"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [], "Orders": [measured_filled_order_json()]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(hist))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [], "NextToken": "cur-A", "Orders": []
            })))
            .mount(&server)
            .await;

        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let snaps = broker_at(&server)
            .orders_since("token", ACCOUNT, since)
            .await
            .expect("a cursor is a page boundary");
        assert_eq!(
            snaps.len(),
            1,
            "the row lives on page 2 and must still arrive"
        );

        let reqs = server.received_requests().await.unwrap();
        let order_gets: Vec<_> = reqs
            .iter()
            .filter(|r| r.url.path().contains("orders"))
            .collect();
        assert!(!order_gets.is_empty());
        for r in &order_gets {
            assert!(
                r.url
                    .query_pairs()
                    .any(|(k, v)| k == "pageSize" && v == orders::ORDER_PAGE_SIZE.to_string()),
                "every order URL must carry pageSize or the vendor truncates silently: {}",
                r.url
            );
        }
    }

    /// Fail-closed extends to the MIDDLE of a cursor walk, not just to its first
    /// request. Page 1 of the historical read succeeds and hands back a cursor;
    /// page 2 fails. `orders_since` must Err.
    ///
    /// This is the case that makes pagination safe at all: the
    /// rows from page 1 are in hand and returning them would look exactly like a
    /// complete short list, which is the silent truncation the cursor exists to
    /// close. A partial order list is indistinguishable from a short one, and
    /// `ExecutionOps` reads are fail-closed by contract.
    #[tokio::test]
    async fn a_mid_walk_page_failure_fails_the_whole_orders_since_call() {
        use wiremock::matchers::query_param;
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        let hist = format!("/v3/brokerage/accounts/{ACCOUNT}/historicalorders");
        // Page 2 -- mounted first, so it wins over the general matcher below.
        Mock::given(method("GET"))
            .and(path(hist.clone()))
            .and(query_param("nextToken", "cur-A"))
            .respond_with(
                ResponseTemplate::new(500).set_body_json(
                    serde_json::json!({"Error": "InternalError", "Message": "boom"}),
                ),
            )
            .mount(&server)
            .await;
        // Page 1 -- succeeds, with a row and a cursor.
        Mock::given(method("GET"))
            .and(path(hist))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [], "NextToken": "cur-A", "Orders": [measured_filled_order_json()]
            })))
            .mount(&server)
            .await;

        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let err = broker_at(&server)
            .orders_since("token", ACCOUNT, since)
            .await
            .expect_err("page 1's rows must NOT be returned as if they were the whole list");
        assert!(
            !matches!(err, BrokerageError::NotFound(_)),
            "a failed page is a failed read, never an empty or short answer: {err:?}"
        );
    }

    // ------------------------------------------------------- order_status --

    #[tokio::test]
    async fn order_status_not_found_in_either_endpoint_is_not_found() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{ACCOUNT}/historicalorders"
            )))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Errors": [], "Orders": []})),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let err = b.order_status("token", "no-such-order").await.unwrap_err();
        assert!(matches!(err, BrokerageError::NotFound(_)), "got {err:?}");
    }

    // ------------------------------------------------- GetOrdersByOrderID --

    /// The fast path is REAL, not inert: `order_status` resolves from
    /// `GetOrdersByOrderID` ALONE here -- `/orders` and `/historicalorders`
    /// are deliberately left unmounted, so a regression that stopped calling
    /// the fast path (or stopped trusting its result) would 404 instead of
    /// finding this order.
    #[tokio::test]
    async fn order_status_resolves_from_the_get_orders_by_id_fast_path_alone() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders/999000777")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [],
                "Orders": [{
                    "OrderID": "999000777",
                    "Status": "ACK",
                    "OpenedDateTime": "2026-08-12T17:05:10Z",
                    "Legs": [{"Symbol": "MNQU26", "BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1"}],
                }],
            })))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let snap = b.order_status("token", "999000777").await.unwrap();
        assert_eq!(snap.order_id, "999000777");
        assert_eq!(snap.state, "ack");
    }

    /// A half-bogus `GetOrdersByOrderID` response (`Errors[]` populated) must
    /// not be trusted even for the row that DID resolve -- it falls through
    /// to the existing full-listing scan instead of adopting the row from the
    /// failed fast-path call.
    #[tokio::test]
    async fn a_half_bogus_get_orders_by_id_response_falls_through_to_the_scan() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders/999000888")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Errors": [{"Error": "NotFound", "Message": "Order ID not found.", "OrderID": "999000888"}],
                "Orders": [{
                    "OrderID": "999000888",
                    "Status": "ACK",
                    "OpenedDateTime": "2026-08-12T17:05:10Z",
                    "Legs": [],
                }],
            })))
            .mount(&server)
            .await;
        // The scan is what must actually resolve it -- a DIFFERENT row shape
        // (FLL) than the fast-path's ACK, so the assertion below can only
        // pass if the scan's answer -- not the untrusted fast-path row -- won.
        mount_open_orders(
            &server,
            serde_json::json!([{
                "OrderID": "999000888",
                "Status": "FLL",
                "OpenedDateTime": "2026-08-12T17:05:10Z",
                "ClosedDateTime": "2026-08-12T17:05:10Z",
                "FilledPrice": "20512.5",
                "Legs": [{
                    "Symbol": "MNQU26", "BuyOrSell": "Buy", "ExecQuantity": "1",
                    "ExecutionPrice": "20512.5", "QuantityOrdered": "1",
                }],
            }]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let snap = b.order_status("token", "999000888").await.unwrap();
        assert_eq!(
            snap.state, "filled",
            "the SCAN's row must win, not the half-bogus fast-path row"
        );
    }

    // ----------------------------------------------------------- cancel --

    #[tokio::test]
    async fn cancel_order_calls_delete_on_the_inferred_v3_path() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/v3/orderexecution/orders/999000111"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        assert!(b.cancel_order("token", "999000111").await.is_ok());
    }

    /// A resting future reprices by `PUT orders/{id}` ("valid for `Futures`"
    /// accounts), the id kept (measured on SIM 2026-10-08).
    #[tokio::test]
    async fn a_future_limit_reprices_in_place() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/999000111"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"OrderID": "999000111"})),
            )
            .mount(&server)
            .await;
        let mut row = measured_filled_order_json();
        row["Status"] = "ACK".into();
        row["StatusDescription"] = "Received".into();
        row["OrderType"] = "Limit".into();
        row["LimitPrice"] = "21643.25".into();
        row["Legs"][0]["ExecQuantity"] = "0".into();
        row["Legs"][0]["QuantityRemaining"] = "1".into();
        Mock::given(method("GET"))
            .and(path(format!(
                "/v3/brokerage/accounts/{ACCOUNT}/orders/999000111"
            )))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Orders": [row], "Errors": []})),
            )
            .mount(&server)
            .await;
        let req = ReplaceRequest::new(None, Some(Decimal::new(2164325, 2)), None).unwrap();
        let ack = broker_at(&server)
            .replace_order("token", "999000111", &req)
            .await
            .expect("the PUT replaces");
        assert_eq!(ack.new_order_id, "999000111");
        let reqs = server.received_requests().await.unwrap();
        let put = reqs.iter().find(|r| r.method.as_str() == "PUT").unwrap();
        let body: serde_json::Value = serde_json::from_slice(&put.body).unwrap();
        assert_eq!(body, serde_json::json!({"LimitPrice": "21643.25"}));
    }

    #[test]
    fn only_a_future_declares_replace() {
        let b = dummy_broker();
        assert_eq!(b.supports_replace(InstrumentClass::Future), Tri::Yes);
        assert_eq!(b.supports_replace(InstrumentClass::Equity), Tri::No);
        assert_eq!(b.supports_replace(InstrumentClass::Option), Tri::No);
    }

    /// A filled entry still lists its `OSO` children (SIM 2026-11-04): the
    /// take's `PUT` goes to the `Limit` child, never the parent.
    #[tokio::test]
    async fn a_filled_brackets_take_moves_on_its_own_child() {
        let server = MockServer::start().await;
        let mount_row = |id: &'static str, order_type: &'static str, status: &'static str| {
            let mut row = measured_filled_order_json();
            row["OrderID"] = id.into();
            row["OrderType"] = order_type.into();
            row["Status"] = status.into();
            row["ConditionalOrders"] = if id == "100000069" {
                serde_json::json!([
                    {"Relationship": "OSO", "OrderID": "100000068"},
                    {"Relationship": "OSO", "OrderID": "100000067"}
                ])
            } else {
                serde_json::json!([])
            };
            Mock::given(method("GET"))
                .and(path(format!(
                    "/v3/brokerage/accounts/{ACCOUNT}/orders/{id}"
                )))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(serde_json::json!({"Orders": [row], "Errors": []})),
                )
                .mount(&server)
        };
        mount_row("100000069", "Market", "FLL").await;
        mount_row("100000068", "Limit", "ACK").await;
        mount_row("100000067", "StopMarket", "ACK").await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/100000068"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"OrderID": "100000068"})),
            )
            .mount(&server)
            .await;
        let req = ReplaceRequest::new(
            Some(taji_plugin::vendor::brokerage::order::Leg::Take),
            Some(Decimal::from(28627)),
            None,
        )
        .unwrap();
        let ack = broker_at(&server)
            .replace_order("token", "100000069", &req)
            .await
            .expect("the take moves");
        assert_eq!(ack.replaced_order_id, "100000068");
        assert_eq!(ack.new_order_id, "100000068");
        let reqs = server.received_requests().await.unwrap();
        let puts: Vec<_> = reqs.iter().filter(|r| r.method.as_str() == "PUT").collect();
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].url.path(), "/v3/orderexecution/orders/100000068");
        let body: serde_json::Value = serde_json::from_slice(&puts[0].body).unwrap();
        assert_eq!(body, serde_json::json!({"LimitPrice": "28627"}));
    }

    // -------------------------------------------------------- place_order --

    /// The POST's `OrderID` is the answer: no confirming GET.
    #[tokio::test]
    async fn a_place_replies_on_the_post() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Orders": [{"OrderID": "999000111", "Route": "Intelligent"}]}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        let snap = b.place_order("token", &intent).await.unwrap();
        assert_eq!(snap.order_id, "999000111");
        assert_eq!(snap.native_id.as_deref(), Some("999000111"));
        assert!(snap.cancelable, "an acked order is working");
        let reqs = server.received_requests().await.unwrap();
        assert!(
            reqs.iter().all(|r| r.method.as_str() == "POST"),
            "no confirming GET"
        );
    }

    #[tokio::test]
    async fn place_order_refuses_a_rejected_route_echo_but_never_loses_the_order_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Orders": [{"OrderID": "999000111", "Route": "SomethingElse"}]}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        let err = b.place_order("token", &intent).await.unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "got {err:?}");
        // A mismatched route stays fatal, but the id of the order that IS live
        // at the venue must survive into the error a person reads.
        let msg = format!("{err}");
        assert!(
            msg.contains("999000111"),
            "the live order's id must survive the refusal: {msg}"
        );
        assert!(msg.contains("reconcile will settle it"), "{msg}");
    }

    /// A token fetch that fails before the POST leaves placed nothing: it
    /// answers `NotSent`, never the `Network` stadium reads as maybe live.
    #[tokio::test]
    async fn a_place_whose_token_fetch_fails_is_not_sent() {
        let server = MockServer::start().await;
        let b = TsFuturesBroker::new(
            "test",
            Env::Sim,
            crate::unreachable_signin(),
            Arc::new(RateLimits::new()),
            ACCOUNT.to_string(),
            ACCOUNT.to_string(),
            groups().with_test_base(server.uri()),
        )
        .unwrap()
        .with_test_base(server.uri());
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        assert!(err.to_string().contains("NO ORDER WAS PLACED"), "{err}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// An ABSENT route echo is a warning, not a refusal that throws away a
    /// live order's id. The venue lists 36 routes and zero of them are
    /// futures (measured), so a missing echo withholds nothing an echo would
    /// have supplied.
    #[tokio::test]
    async fn place_order_proceeds_when_the_route_echo_is_absent_rather_than_discarding_a_live_order()
     {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "999000111"}]})),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap();
        assert_eq!(snap.order_id, "999000111");
    }

    /// `Confirmations[0].Route` is where `orderconfirm` echoes the route
    /// (measured, 12/12 cells), so a placement response shaped that way must
    /// not be rejected as "no Route echo" after the order is live.
    #[tokio::test]
    async fn place_order_accepts_the_only_route_echo_location_ever_observed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Orders": [{"OrderID": "999000111"}],
                "Confirmations": [{"Route": "Intelligent", "OrderConfirmID": "Tq7mZ2kWn4Lp/Rx9Ya3vBd"}],
            })))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap();
        assert_eq!(snap.order_id, "999000111");
    }

    // ------------------------------------------ read-back mitigation coverage --

    /// Path 2: a 2xx whose body will not decode. `post_json`
    /// only reaches `serde_json::from_str` after its own 2xx check
    /// (`TsClient::post_json` checks the status before it parses), so this
    /// means the vendor ACCEPTED the order and the read-back must run.
    #[tokio::test]
    async fn place_order_reads_back_when_a_2xx_body_does_not_decode() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
            .mount(&server)
            .await;
        // The candidate sits in `/orders`, where a just-placed order really is,
        // and `/historicalorders` is DELIBERATELY not mounted: the read-back's
        // window is inside today, so asking for it at all would be the defect
        // this models. An unmounted path 404s, so a regression is loud.
        mount_open_orders(&server, serde_json::json!([readback_candidate_json()])).await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap();
        assert_eq!(
            snap.order_id, "999000222",
            "the read-back must adopt the order the vendor actually accepted"
        );
    }

    /// Path 3: a 2xx carrying no `OrderID` at either location
    /// searched. The read-back matches on `(Symbol, TradeAction,
    /// Quantity)` instead, which is exactly the shape a `Confirmations`-only
    /// placement response would produce.
    #[tokio::test]
    async fn place_order_reads_back_when_the_2xx_carries_no_locatable_order_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Confirmations": [{"Route": "Intelligent", "OrderConfirmID": "Tq7mZ2kWn4Lp/Rx9Ya3vBd"}],
            })))
            .mount(&server)
            .await;
        // The candidate sits in `/orders`, where a just-placed order really is,
        // and `/historicalorders` is DELIBERATELY not mounted: the read-back's
        // window is inside today, so asking for it at all would be the defect
        // this models. An unmounted path 404s, so a regression is loud.
        mount_open_orders(&server, serde_json::json!([readback_candidate_json()])).await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap();
        assert_eq!(snap.order_id, "999000222");
    }

    /// A lost-ack stop adopts its own row, not a Limit or another stop on the
    /// same contract, side and size inside the floor.
    #[tokio::test]
    async fn a_lost_ack_stop_reads_back_its_own_row() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;
        let row = |id: &str, order_type: &str, limit: Option<&str>, stop: Option<&str>| {
            let mut r = readback_candidate_json();
            r["OrderID"] = serde_json::json!(id);
            r["OrderType"] = serde_json::json!(order_type);
            r["LimitPrice"] = serde_json::json!(limit);
            r["StopPrice"] = serde_json::json!(stop);
            r
        };
        mount_open_orders(
            &server,
            serde_json::json!([
                row("1", "Limit", Some("20100"), None),
                row("2", "StopMarket", None, Some("20200")),
                row("3", "StopMarket", None, Some("20100")),
            ]),
        )
        .await;
        let snap = broker_at(&server)
            .place_order(
                "token",
                &future_intent(1, Exec::Stop(Decimal::from(20100)), Tif::Gtc),
            )
            .await
            .unwrap();
        assert_eq!(snap.order_id, "3");
    }

    /// Two like orders a moment apart, the second's answer lost: neither the
    /// first's order nor a rejected one is the second's.
    #[tokio::test]
    async fn a_read_back_adopts_no_rejected_order_nor_another_placements() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "999000222"}]})),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let order = || future_intent(1, Exec::Market, Tif::Ioc);
        let mut rejected = readback_candidate_json();
        rejected["OrderID"] = serde_json::json!("999000223");
        rejected["Status"] = serde_json::json!("REJ");
        mount_open_orders(
            &server,
            serde_json::json!([readback_candidate_json(), rejected]),
        )
        .await;
        let first = b.place_order("token", &order()).await.unwrap();
        assert_eq!(first.order_id, "999000222");
        let err = b.place_order("token", &order()).await.unwrap_err();
        assert!(err.to_string().contains("ZERO orders matching"), "{err}");
    }

    /// The venue refuses a DELETE inside a 200 too.
    #[tokio::test]
    async fn a_cancel_refused_inside_a_200_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Error": "FAILED", "Message": "Order is not open.", "OrderID": "999000111"
            })))
            .mount(&server)
            .await;
        let cancelled = broker_at(&server).cancel_order("token", "999000111").await;
        assert!(
            matches!(cancelled, Err(BrokerageError::Refused { .. })),
            "{cancelled:?}"
        );
    }

    /// The read-back's fail-closed direction is unchanged: zero matches is
    /// still an error, because zero is not proof the order did not land.
    #[tokio::test]
    async fn place_order_read_back_with_no_candidate_is_still_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("ZERO orders matching"), "{msg}");
        assert!(msg.contains("reconcile will settle it"), "{msg}");
    }

    #[tokio::test]
    async fn place_order_on_a_4xx_rejection_does_not_attempt_a_read_back() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"Error": "BadRequest", "Message": "Invalid quantity."}),
            ))
            .mount(&server)
            .await;
        // Deliberately NO mock for /orders or /historicalorders: a 4xx must
        // never trigger the read-back mitigation (that order did not land),
        // so if it wrongly did, this test would see an unmounted-path 404
        // surfacing as a DIFFERENT error than the expected Refused(..)
        // carrying the 400, or -- checked directly below -- zero GETs at all.
        // `Refused` is what stadium reads as rejected; `Provider` reads unconfirmed.
        let b = broker_at(&server);
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        let err = b.place_order("token", &intent).await.unwrap_err();
        assert!(
            matches!(err, BrokerageError::Refused { status: 400, .. }),
            "got {err:?}"
        );
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.len(),
            1,
            "only the one POST -- no read-back GETs on a 4xx"
        );
    }

    // ------------------------------------------------ OrderConfirmID dedupe --

    /// The critical direction: a 2xx-with-`Orders[0].Error` refusal is the ONE
    /// shape that would double a LIVE order if it were ever retried, so it
    /// must never trigger one -- proved by counting the actual POSTs the mock
    /// server received. Unchecked, a well-formed-but-refused futures order
    /// would read as an ACK.
    #[tokio::test]
    async fn place_submit_never_retries_a_two_hundred_refusal() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Orders": [{"Error": "FAILED", "Message": "insufficient buying power", "OrderID": "999000444"}]
            })))
            .mount(&server)
            .await;
        // Deliberately no GET mock: the rejected-row lookup 404s immediately
        // (unmounted), so the refusal cannot be decided.
        let b = broker_at(&server);
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "got {err:?}"
        );
        let posts = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .count();
        assert_eq!(
            posts, 1,
            "a 2xx refusal must NEVER be retried -- retrying it risks a genuine second order"
        );
    }

    /// A POST that times out may have landed: it is read back, never sent
    /// again. A futures resend's dedupe on the live host is unmeasured.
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
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let out = broker_at(&server)
            .place_future_order_with_budgets(
                future_intent(1, Exec::Market, Tif::Ioc),
                Duration::from_secs(30),
                Duration::from_secs(10),
            )
            .await;
        assert!(
            !matches!(out, Err(BrokerageError::OrderRejected(_))),
            "{out:?}"
        );
        let posts = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .count();
        assert_eq!(posts, 1, "{out:?}");
    }

    /// The outbound body carries `OrderConfirmID`, and it survives to the
    /// wire byte-for-byte.
    #[tokio::test]
    async fn the_posted_body_carries_an_order_confirm_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "1"}]})),
            )
            .mount(&server)
            .await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        let _ = broker_at(&server).place_order("token", &intent).await;
        let reqs = server.received_requests().await.unwrap();
        let post = reqs
            .iter()
            .find(|r| r.method.as_str() == "POST")
            .expect("a POST was sent");
        let body: serde_json::Value = post.body_json().unwrap();
        let sent_id = body["OrderConfirmID"]
            .as_str()
            .expect("OrderConfirmID must be present");
        assert_eq!(sent_id.len(), 22, "{sent_id:?}");
        assert_eq!(
            sent_id,
            orders::order_confirm_id(*intent.intent_id.as_bytes()),
            "the sent id must be the DETERMINISTIC function of intent_id, not a random one"
        );
    }

    /// The end-to-end recovery path: a refusal whose rejected-attempt row's
    /// `RejectReason` matches `orders::duplicate_order_id`'s exact measured
    /// shape adopts the ORIGINAL order rather than reporting an error. Uses
    /// the real captured `RejectReason` string.
    #[tokio::test]
    async fn a_duplicate_confirm_id_refusal_adopts_the_original_order() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"Orders": [{
                "Error": "FAILED",
                "Message": "Order failed. OrderConfirmID must be unique and no longer than 22 characters.",
                "OrderID": "100000035"}]})))
            .mount(&server)
            .await;
        mount_open_orders(
            &server,
            serde_json::json!([
                {
                    "OrderID": "100000035",
                    "Status": "REJ",
                    "OpenedDateTime": "2026-08-12T17:05:12Z",
                    "ClosedDateTime": "2026-08-12T17:05:12Z",
                    "RejectReason": "duplicate order [100000034]",
                    "Legs": [{"Symbol": "MNQU26", "BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1"}],
                },
                {
                    "OrderID": "100000034",
                    "Status": "ACK",
                    "OpenedDateTime": "2026-08-12T17:05:10Z",
                    "Legs": [{"Symbol": "MNQU26", "BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1"}],
                },
            ]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .expect("a duplicate refusal must ADOPT the original order, not error");
        assert_eq!(
            snap.order_id, "100000034",
            "must adopt the ORIGINAL, never the rejected attempt's own id"
        );
        assert_eq!(
            snap.state, "ack",
            "ACK is non-terminal and lowercases (orders::normalize_state)"
        );
    }

    /// A bracket's 2xx naming the parent alone is not the group: the parent
    /// is cancelled and the place answers unconfirmed, never as a bracket
    /// that rests.
    #[tokio::test]
    async fn a_bracket_answered_without_its_children_is_cancelled_and_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Orders": [{"Message": "Sent order: Buy 1 NQZ26 @ 27671.50 Limit", "OrderID": "100000066"}]
            })))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/v3/orderexecution/orders/100000066"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let row = |status: &str| {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"Errors": [], "Orders": [{
                "OrderID": "100000066", "Status": status, "OrderType": "Limit",
                "OpenedDateTime": "2026-08-12T17:05:12Z",
                "Legs": [{"BuyOrSell": "Buy", "ExecQuantity": "0", "QuantityOrdered": "1",
                    "Symbol": "NQZ26"}],
            }]}))
        };
        for (status, reads) in [("DON", 1), ("OUT", u64::MAX)] {
            Mock::given(method("GET"))
                .and(wiremock::matchers::path_regex("/orders/100000066$"))
                .respond_with(row(status))
                .up_to_n_times(reads)
                .mount(&server)
                .await;
        }
        let px = |s: &str| s.parse::<Decimal>().unwrap();
        let mut intent = future_intent(1, Exec::Limit(px("27671.50")), Tif::Gtc);
        if let OrderKind::Order {
            instrument, exits, ..
        } = &mut intent.kind
        {
            *instrument = Instrument::Future {
                root: "NQ".into(),
                year: 2026,
                month: 12,
            };
            *exits = vec![taji_plugin::vendor::brokerage::intent::Tranche {
                qty: Decimal::ONE,
                take: Some(px("27681.75")),
                stop: taji_plugin::vendor::brokerage::intent::Stop {
                    price: px("27646.75"),
                    limit: None,
                    adjust: None,
                },
                oca: Default::default(),
            }];
        }
        let err = broker_at(&server)
            .place_order("token", &intent)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why)
                if why.contains("named 1 of the 3 members") && why.contains("entry 100000066 ended unfilled (Status OUT)")),
            "{err:?}"
        );
    }

    /// The safety rail: a refusal whose rejected-attempt row's `RejectReason`
    /// does NOT parse as a duplicate must still report `OrderRejected` --
    /// never silently adopt an unrelated order.
    #[tokio::test]
    async fn a_refusal_that_is_not_a_duplicate_still_reports_rejected() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"Orders": [{
                "Error": "FAILED",
                "Message": "Order failed. Reason: insufficient buying power",
                "OrderID": "999000555"}]})),
            )
            .mount(&server)
            .await;
        mount_open_orders(
            &server,
            serde_json::json!([{
                "OrderID": "999000555",
                "Status": "REJ",
                "OpenedDateTime": "2026-08-12T17:05:12Z",
                "ClosedDateTime": "2026-08-12T17:05:12Z",
                "RejectReason": "insufficient buying power",
                "Legs": [],
            }]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "got {err:?}"
        );
        assert!(format!("{err}").contains("insufficient buying power"));
    }

    /// The same refusal in the vendor's documented top-level `Errors[]`
    /// (OpenAPI `OrderResponses`) is read, and its row looked up, the same way.
    #[tokio::test]
    async fn a_refusal_in_the_documented_errors_array_reports_rejected() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"Orders": [], "Errors": [{
                "Error": "FAILED",
                "Message": "Order failed. Reason: insufficient buying power",
                "OrderID": "999000555"}]}),
            ))
            .mount(&server)
            .await;
        mount_open_orders(
            &server,
            serde_json::json!([{
                "OrderID": "999000555",
                "Status": "REJ",
                "OpenedDateTime": "2026-08-12T17:05:12Z",
                "ClosedDateTime": "2026-08-12T17:05:12Z",
                "RejectReason": "insufficient buying power",
                "Legs": [],
            }]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let err = broker_at(&server)
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::OrderRejected(_)),
            "got {err:?}"
        );
        assert!(format!("{err}").contains("insufficient buying power"));
    }

    /// The twin of the options adapter's own arm. A 5xx or a 429 without
    /// `x-ratelimit-*` (a proxy's could follow a landed order) is NOT the
    /// venue answering "no" -- it is the venue not answering, so it reaches
    /// the read-back rather than `Err(other) => return Err(map_err(other))`.
    #[tokio::test]
    async fn a_server_side_or_bare_throttled_placement_post_still_reaches_the_read_back() {
        for status in [500u16, 502, 503, 504, 429] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v3/orderexecution/orders"))
                .respond_with(ResponseTemplate::new(status).set_body_json(
                    serde_json::json!({"Error": "ServerError", "Message": "no verdict"}),
                ))
                .mount(&server)
                .await;
            mount_open_orders(&server, serde_json::json!([readback_candidate_json()])).await;
            let b = broker_at(&server);
            let snap = b
                .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
                .await
                .unwrap_or_else(|e| panic!("HTTP {status}: the read-back must resolve it: {e}"));
            assert_eq!(snap.order_id, "999000222", "HTTP {status}");
            let posts = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| r.method.as_str() == "POST")
                .count();
            assert_eq!(
                posts, 1,
                "HTTP {status}: the recovery is a QUERY, never a second POST"
            );
        }
    }

    /// A place's 429 naming its resource does not prove the order absent
    /// either: it is read back like a bare one, sent once, and the sign-in's
    /// writes are held until the reset, so the next place is refused unsent.
    #[tokio::test]
    async fn a_throttled_placement_naming_its_resource_is_read_back_and_never_resent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(429)
                    .set_body_json(serde_json::json!({"Error": "TooManyRequests"}))
                    .append_header("x-ratelimit-resource", "orderexecution")
                    .append_header("x-ratelimit-reset", "30"),
            )
            .expect(1)
            .mount(&server)
            .await;
        mount_open_orders(&server, serde_json::json!([readback_candidate_json()])).await;
        let b = broker_at(&server);
        let snap = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .expect("the read-back adopts it");
        assert_eq!(snap.order_id, "999000222");
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        // Less the read-back's grace.
        assert!(
            matches!(err, BrokerageError::RateLimited { retry_after_ms } if retry_after_ms > 25_000),
            "{err:?}"
        );
    }

    /// A 2xx refusal whose rejected row cannot be found cannot say whether
    /// it refused a duplicate of a live order: unconfirmed, never rejected.
    #[tokio::test]
    async fn a_refusal_whose_lookup_cannot_decide_is_unconfirmed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"Orders": [{
                "Error": "FAILED",
                "Message": "Order failed. OrderConfirmID must be unique and no longer than 22 characters.",
                "OrderID": "100000035"}]})))
            .expect(1)
            .mount(&server)
            .await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let err = broker_at(&server)
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(
            matches!(err, BrokerageError::AckedUnconfirmed(_)),
            "got {err:?}"
        );
    }

    /// And when the read-back finds nothing, the error says the order may
    /// have landed rather than handed a bare `tradestation 502: ...`.
    #[tokio::test]
    async fn an_unresolvable_server_side_placement_says_the_order_may_have_landed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(502).set_body_json(
                serde_json::json!({"Error": "BadGateway", "Message": "upstream timed out"}),
            ))
            .mount(&server)
            .await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("502"), "the vendor status must survive: {msg}");
        assert!(msg.contains("MAY have landed"), "{msg}");
        assert!(msg.contains("reconcile will settle it"), "{msg}");
    }

    // ------------------------------------------------ two independent budgets --
    //
    // Both tests below use `place_future_order_with_budgets` -- the private
    // test seam `place_future_order` calls with the real production
    // [`PLACE_PHASE_BUDGET`] constant -- with small
    // millisecond-scale budgets, so the "two independent clocks" property is
    // exercised deterministically and fast rather than waiting on the real
    // (many-second) production values.

    /// A SUBMIT-budget expiry after the POST left
    /// the process must fall through to the read-back on phase 2's own budget,
    /// not return `Err` with no recovery attempted.
    ///
    /// The POST is delayed past `submit_budget`, so `place_submit` never
    /// returns and the progress marker is at `PostSent`. The order-listing
    /// mocks below are the proof: if the read-back never ran, zero GETs reach
    /// the server.
    #[tokio::test]
    async fn a_submit_budget_expiry_after_the_post_still_runs_the_read_back() {
        let server = MockServer::start().await;
        let submit_budget = Duration::from_millis(100);
        let resolve_budget = Duration::from_secs(10);

        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(600))
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "00003", "Route": "Intelligent"}]})),
            )
            .mount(&server)
            .await;
        // The order IS there. A read-back that runs finds it; one that never
        // runs cannot.
        mount_open_orders(
            &server,
            serde_json::json!([{
                "OrderID": "00003",
                "Status": "FLL",
                "StatusDescription": "Filled",
                "OpenedDateTime": taji_plugin::clock::now().to_string(),
                "ClosedDateTime": taji_plugin::clock::now().to_string(),
                "Legs": [{
                    "Symbol": "MNQU26",
                    "BuyOrSell": "Buy",
                    "QuantityOrdered": "1",
                    "ExecQuantity": "1",
                    "ExecutionPrice": "20000.00",
                    "AssetType": "FUTURE"
                }]
            }]),
        )
        .await;
        mount_historical_orders(&server, serde_json::json!([])).await;

        let b = broker_at(&server);
        let intent = future_intent(1, Exec::Market, Tif::Ioc);
        let out = b
            .place_future_order_with_budgets(intent, submit_budget, resolve_budget)
            .await;

        let gets = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "GET")
            .count();
        assert!(
            gets > 0,
            "the submit-budget expiry must RESOLVE, not discard: a GET must reach the venue. \
             outcome={out:?}"
        );
        assert!(
            out.is_ok(),
            "the read-back had a matching order to find, so resolution should succeed: {out:?}"
        );

        let posts = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .count();
        assert_eq!(posts, 1, "resolution is a QUERY -- it must never re-POST");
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
                    .set_body_json(serde_json::json!({"Orders": [{"OrderID": "1"}]})),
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
            .place_future_order_with_budgets(
                future_intent(1, Exec::Market, Tif::Ioc),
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

    #[tokio::test]
    async fn a_cancel_the_venue_never_answers_ends_at_its_budget() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let mut broker = broker_at(&server);
        broker.cancel_budget = Duration::from_millis(200);
        let err = broker.cancel_order("token", "1").await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Network(why) if why.contains("cancel_order exceeded")),
            "{err:?}"
        );
    }

    // ------------------------------------- the 730-day lookback clamp --

    #[test]
    fn a_since_older_than_the_vendor_cap_is_clamped_and_one_inside_it_passes_through_untouched() {
        let now: jiff::Timestamp = "2026-08-01T12:00:00Z".parse().unwrap();
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        let (effective, clamped) = clamp_since_to_vendor_cap(epoch, now);
        assert!(
            clamped,
            "the Unix epoch is what BOTH stadium callers pass and it is 56 years past the cap"
        );
        assert_eq!(effective, now.saturating_sub(CLAMPED_LOOKBACK).unwrap());
        assert_eq!(
            effective.to_string(),
            "2024-08-02T12:00:00Z",
            "729 days before now, one day inside the measured 730-day cap"
        );

        let inside: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let (effective, clamped) = clamp_since_to_vendor_cap(inside, now);
        assert!(!clamped);
        assert_eq!(
            effective, inside,
            "a since inside the window must not be moved"
        );
    }

    #[test]
    fn the_clamp_boundary_matches_the_measured_vendor_cap() {
        // Measured: since=today-730 -> 200; since=today-731 -> 400 "maximum
        // lookback is 730 calendar days". The clamp sits one day inside the
        // accepted edge.
        assert_eq!(VENDOR_MAX_LOOKBACK_DAYS, 730);
        assert_eq!(CLAMPED_LOOKBACK, jiff::SignedDuration::from_hours(729 * 24));
    }

    /// The behavioural half of the clamp: what actually reaches the
    /// vendor's query string. An unclamped `since=1970-01-01T00:00:00Z` 400s,
    /// and -- because `reconcile_pass` calls `orders_since` before `positions`
    /// -- the node would never boot.
    #[tokio::test]
    async fn orders_since_never_puts_an_out_of_range_since_on_the_wire() {
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let epoch = jiff::Timestamp::from_second(0).unwrap();
        b.orders_since("token", ACCOUNT, epoch).await.unwrap();

        let sent = since_params_sent(&server).await;
        assert_eq!(sent.len(), 1, "exactly one historicalorders GET: {sent:?}");
        let sent: jiff::Timestamp = sent[0].parse().unwrap();
        assert_ne!(sent, epoch, "the epoch must never reach the query string");
        let floor = taji_plugin::clock::now()
            .saturating_sub(CLAMPED_LOOKBACK)
            .unwrap();
        assert!(
            sent.duration_since(floor).abs() < jiff::SignedDuration::from_secs(60),
            "clamped to ~729 days back, got {sent} against an expected {floor}"
        );
        // And still inside the vendor's measured 730-day cap, from the other side.
        let vendor_edge = taji_plugin::clock::now()
            .saturating_sub(jiff::SignedDuration::from_hours(
                VENDOR_MAX_LOOKBACK_DAYS * 24,
            ))
            .unwrap();
        assert!(
            sent > vendor_edge,
            "{sent} must be inside the vendor's {VENDOR_MAX_LOOKBACK_DAYS}-day cap ({vendor_edge})"
        );
    }

    /// A row whose `OpenedDateTime` will not parse is an `Err`, never dropped
    /// from the reconcile view -- the one place a dropped live order becomes a
    /// position nobody owns.
    #[tokio::test]
    async fn orders_since_errors_on_an_unparseable_open_stamp_rather_than_dropping_the_row() {
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        let mut row = measured_filled_order_json();
        row["OpenedDateTime"] = serde_json::json!("not a timestamp");
        mount_historical_orders(&server, serde_json::json!([row])).await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let err = b.orders_since("token", ACCOUNT, since).await.unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "got {err:?}");
        assert!(format!("{err}").contains("OpenedDateTime"), "{err}");
    }

    // ------------------------------------------------- the order-lookup window --

    /// The status-lookup window is rolling, not midnight UTC of the current
    /// UTC day, which during the CME evening session is in the FUTURE by ET
    /// reckoning -- at 21:00 ET the UTC date has already rolled, so "midnight
    /// UTC today" is 20:00 ET and an order placed at 18:30 ET, half an hour
    /// into the session, would be outside it.
    #[tokio::test]
    async fn the_status_lookup_window_is_a_rolling_span_not_a_civil_date_boundary() {
        let server = MockServer::start().await;
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([])).await;
        let b = broker_at(&server);
        let _ = b.order_status("token", "no-such-order").await;

        let sent = since_params_sent(&server).await;
        assert_eq!(sent.len(), 1, "{sent:?}");
        let sent: jiff::Timestamp = sent[0].parse().unwrap();
        let age = taji_plugin::clock::now().duration_since(sent);
        assert!(
            age > jiff::SignedDuration::from_hours(6 * 24),
            "the lookup window must span the CME weekend closure; got one only {age:?} deep"
        );
        assert_eq!(LOCATE_LOOKBACK, jiff::SignedDuration::from_hours(7 * 24));
    }

    // ---------------------------------------- error mapping --

    /// `TsError::is_recoverable()` already answers this: a bare 429 or 5xx
    /// must not map to `Provider`, a definite failure where the outcome is
    /// unknown.
    #[test]
    fn recoverable_vendor_failures_map_to_network() {
        assert!(matches!(
            map_err(TsError::RateLimited {
                budget: "quotes".into(),
                retry_after_ms: 30_000
            }),
            BrokerageError::RateLimited {
                retry_after_ms: 30_000
            }
        ));
        for status in [429_u16, 500, 502, 503] {
            let mapped = map_err(TsError::Api {
                status,
                message: "vendor said so".into(),
            });
            assert!(
                matches!(mapped, BrokerageError::Network(_)),
                "HTTP {status} mapped to {mapped:?}, a definite failure"
            );
        }
    }

    #[test]
    fn unrecoverable_vendor_failures_still_map_to_provider_and_auth() {
        for status in [400_u16, 404, 307] {
            let mapped = map_err(TsError::Api {
                status,
                message: "vendor said so".into(),
            });
            assert!(
                matches!(mapped, BrokerageError::Provider(_)),
                "HTTP {status} mapped to {mapped:?}"
            );
        }
        assert!(matches!(
            map_err(TsError::Auth("dead token".into())),
            BrokerageError::Auth(_)
        ));
        assert!(matches!(
            map_err(TsError::UnrecognizedValue("ZZZ".into())),
            BrokerageError::Provider(_)
        ));
        assert!(matches!(
            map_err(TsError::InvalidRequest("v2 url".into())),
            BrokerageError::Provider(_)
        ));
    }

    /// A 5xx reaching `orders_since` end to end must not surface as the
    /// abort-shaped error either -- the mapping is only useful if the real
    /// path uses it.
    #[tokio::test]
    async fn a_503_on_a_read_surfaces_as_a_retryable_error_end_to_end() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/v3/brokerage/accounts/{ACCOUNT}/orders")))
            .respond_with(ResponseTemplate::new(503).set_body_json(
                serde_json::json!({"Error": "ServiceUnavailable", "Message": "try later"}),
            ))
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let err = b.orders_since("token", ACCOUNT, since).await.unwrap_err();
        assert!(matches!(err, BrokerageError::Network(_)), "got {err:?}");
    }

    // --------------------------------------------------- order client config --

    #[test]
    fn order_client_timeout_is_pinned_at_10_seconds() {
        assert_eq!(ORDER_CLIENT_TIMEOUT, Duration::from_secs(10));
    }

    #[test]
    fn the_total_operation_budgets_are_pinned() {
        assert_eq!(PLACE_PHASE_BUDGET, Duration::from_secs(4));
        assert_eq!(READ_OP_BUDGET, Duration::from_secs(25));
        assert_eq!(CANCEL_OP_BUDGET, Duration::from_secs(8));
    }

    /// `ORDER_CLIENT_TIMEOUT` bounds a REQUEST. A token mint
    /// on `TokenStore`'s own caller-supplied client (`auth.rs:159`) and a
    /// multi-request operation are both outside it, so the whole operation
    /// carries its own budget. `start_paused` drives the real constant against
    /// a future that never completes; no IO is involved, so the runtime's
    /// auto-advance is safe here.
    #[tokio::test(start_paused = true)]
    async fn a_hung_operation_is_bounded_by_its_total_budget_rather_than_hanging_forever() {
        let err = with_budget(
            READ_OP_BUDGET,
            "order_status",
            std::future::pending::<Result<(), BrokerageError>>(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, BrokerageError::Network(_)),
            "an expired budget is an UNKNOWN outcome, which is what stadium retries: {err:?}"
        );
        assert!(format!("{err}").contains("total-operation budget"), "{err}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_budget_that_is_not_exceeded_returns_the_inner_result_untouched() {
        let ok = with_budget(READ_OP_BUDGET, "order_status", async {
            Ok::<_, BrokerageError>(7)
        })
        .await
        .unwrap();
        assert_eq!(ok, 7);
    }

    /// The constructor builds the order-execution
    /// `reqwest::Client` itself, so a redirect-FOLLOWING client is not
    /// representable here: `TsClient::new`'s default policy would silently
    /// re-POST a 307 to the `Location` header and place a SECOND futures
    /// order. This test drives the constructor's own client.
    #[tokio::test]
    async fn the_constructors_own_client_never_re_posts_a_placement_on_a_307() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(307).insert_header("location", "/v3/orderexecution/orders"),
            )
            .mount(&server)
            .await;
        let b = broker_at(&server);
        let err = b
            .place_order("token", &future_intent(1, Exec::Market, Tif::Ioc))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "got {err:?}");
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.len(),
            1,
            "a 307 must never be re-POSTed -- that is one intent, two orders"
        );
    }

    // ------------------------------------------------- pure helper coverage --

    /// A `since` inside
    /// today must NOT produce a `/historicalorders` request, because the venue
    /// refuses one (`400 "Date is out of range. Since date should be before
    /// today"`) and `/orders` already covers that window in every state.
    #[test]
    fn a_since_inside_today_skips_the_historical_half_entirely() {
        let now: jiff::Timestamp = "2026-08-03T15:23:45Z".parse().unwrap();
        // 10 minutes back -- exactly what TsOptionsBroker's read-back asks for.
        let since = now - jiff::SignedDuration::from_mins(10);
        assert_eq!(historical_since_param(since, now), None);
        // Still inside the same ET day at its very start.
        let et_midnight: jiff::Timestamp = "2026-08-03T04:00:00Z".parse().unwrap();
        assert_eq!(historical_since_param(et_midnight, now), None);
    }

    /// ... while a window that genuinely predates today still asks, in the
    /// measured format. Skipping THAT would silently narrow a reconcile
    /// window, which is the fail-open direction.
    #[test]
    fn a_since_before_today_still_queries_the_historical_half() {
        let now: jiff::Timestamp = "2026-08-03T15:23:45Z".parse().unwrap();
        for (label, raw) in [
            ("yesterday", "2026-08-02T18:00:00Z"),
            ("a week back", "2026-07-27T12:00:00Z"),
        ] {
            let since: jiff::Timestamp = raw.parse().unwrap();
            assert_eq!(
                historical_since_param(since, now),
                Some(raw.to_string()),
                "{label} must still be fetched"
            );
        }
    }

    /// The ET boundary is the one that matters, not UTC: 2026-08-03T02:00:00Z is
    /// 22:00 ET on 2026-08-02, so it belongs to YESTERDAY and must be fetched.
    /// Judging this in UTC would call it "today" and silently drop it.
    #[test]
    fn the_day_boundary_is_eastern_not_utc() {
        let now: jiff::Timestamp = "2026-08-03T15:23:45Z".parse().unwrap();
        let late_last_night: jiff::Timestamp = "2026-08-03T02:00:00Z".parse().unwrap();
        assert_eq!(
            historical_since_param(late_last_night, now),
            Some("2026-08-03T02:00:00Z".to_string()),
            "22:00 ET on the 2nd is not today"
        );
    }

    #[test]
    fn since_query_param_matches_the_measured_working_format() {
        // The measured full-datetime form, verbatim shape.
        let ts: jiff::Timestamp = "2026-04-03T12:00:00Z".parse().unwrap();
        assert_eq!(since_query_param(ts), "2026-04-03T12:00:00Z");
    }

    #[test]
    fn since_query_param_truncates_sub_second_precision() {
        let ts: jiff::Timestamp = "2026-04-03T12:00:00.123456789Z".parse().unwrap();
        assert_eq!(since_query_param(ts), "2026-04-03T12:00:00Z");
    }

    #[test]
    fn trade_action_response_casing_matches_the_measured_legs_shape() {
        assert_eq!(trade_action_response_casing(Side::Buy), "Buy");
        assert_eq!(trade_action_response_casing(Side::Sell), "Sell");
    }

    // ---------------------------------------------- documented-schema end-to-end --

    /// The DOCUMENTED `orders_historical_equity.json`, shaped as it -- the same literal as
    /// `orders::tests::documented_orders_historical_equity_json`, duplicated
    /// here because that helper lives in a private `#[cfg(test)] mod tests` in
    /// a different module and cannot be reused across the crate boundary.
    fn documented_orders_historical_equity_json() -> serde_json::Value {
        serde_json::json!({
          "Orders": [
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-21T19:49:58Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "2.5",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "1000", "ExecQuantity": "1000",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "NAT", "AssetType": "STOCK",
                "ExecutionPrice": "2.5"
              }],
              "LimitPrice": "2.5", "OrderID": "1000000008", "OpenedDateTime": "2025-03-21T19:48:50Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "2.5", "Routing": "Intelligent",
              "Status": "FLL", "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-14T20:25:00Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "0",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "1000", "ExecQuantity": "1000",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "NAT", "AssetType": "STOCK"
              }],
              "LimitPrice": "2.4", "OrderID": "1000000007", "OpenedDateTime": "2025-03-14T16:09:54Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "2.4", "Routing": "Intelligent",
              "Status": "EXP", "StatusDescription": "Expired", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-14T13:41:40Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "8",
              "Legs": [{
                "OpenOrClose": "Open", "QuantityOrdered": "250", "ExecQuantity": "250",
                "QuantityRemaining": "0", "BuyOrSell": "Buy", "Symbol": "AMDY", "AssetType": "STOCK",
                "ExecutionPrice": "8"
              }],
              "LimitPrice": "8", "OrderID": "1000000006", "OpenedDateTime": "2025-03-14T13:41:28Z",
              "OrderType": "Limit", "PriceUsedForBuyingPower": "8", "Routing": "Intelligent",
              "Status": "FLL", "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            },
            {
              "AccountID": "11111111", "CommissionFee": "0", "ClosedDateTime": "2025-03-13T18:02:18Z",
              "Currency": "USD", "Duration": "DAY", "FilledPrice": "20",
              "Legs": [{
                "OpenOrClose": "Close", "QuantityOrdered": "100", "ExecQuantity": "100",
                "QuantityRemaining": "0", "BuyOrSell": "Sell", "Symbol": "S", "AssetType": "STOCK",
                "ExecutionPrice": "20"
              }],
              "OrderID": "1000000005", "OpenedDateTime": "2025-03-13T18:02:18Z", "OrderType": "Market",
              "PriceUsedForBuyingPower": "20.5", "Routing": "Intelligent", "Status": "FLL",
              "StatusDescription": "Filled", "ConversionRate": "1", "UnbundledRouteFee": "0"
            }
          ],
          "Errors": []
        })
    }

    /// End-to-end: tolerated unknown keys and the case-insensitive
    /// `STATUS_TABLE` compose against the DOCUMENTED body's shape.
    ///
    /// `TsOrdersEnvelope::parse_page` succeeds on all four rows (`Routing` and
    /// `OpenOrClose` do not halt the read). Three (`FLL`) also round-trip
    /// through `snapshot_from_order`. The fourth -- `OrderID` `1000000007`,
    /// `Status: "EXP"` -- resolves its code, but its one leg carries
    /// `ExecQuantity: "1000"` with NO `ExecutionPrice` key, an inconsistency
    /// in the documented fixture: `exec_qty > 0` classifies the order
    /// `"filled"`, and `build_legs` correctly refuses to synthesize a fill
    /// with no price. The test below isolates the case lookup on an
    /// internally consistent expired-and-unfilled leg.
    #[test]
    fn documented_equity_orders_end_to_end_through_snapshot_from_order() {
        let (env, cursor) =
            orders::TsOrdersEnvelope::parse_page(&documented_orders_historical_equity_json())
                .unwrap();
        assert_eq!(cursor, None, "the fixture is a whole answer, not a page");
        assert_eq!(
            env.orders.len(),
            4,
            "deny_unknown_fields removal: Routing/OpenOrClose must not halt the read"
        );

        let b = dummy_broker();
        let track = orders::SnapshotPurpose::PlacementOrTracking;

        let filled = b.snapshot_from_order(&env.orders[0], track).unwrap();
        assert_eq!(filled.order_id, "1000000008");
        assert_eq!(filled.state, "filled");

        let expired_err = b.snapshot_from_order(&env.orders[1], track).unwrap_err();
        let msg = format!("{expired_err}");
        assert!(
            msg.contains("ExecutionPrice"),
            "must fail on the pre-existing price-less-fill check, not on an unrecognized Status: {msg}"
        );
        assert!(
            !msg.contains("unrecognized") && !msg.contains("STATUS_TABLE"),
            "STATUS_TABLE must have already accepted \"EXP\" before this row hits the unrelated build_legs check: {msg}"
        );

        assert_eq!(
            b.snapshot_from_order(&env.orders[2], track)
                .unwrap()
                .order_id,
            "1000000006"
        );
        assert_eq!(
            b.snapshot_from_order(&env.orders[3], track)
                .unwrap()
                .order_id,
            "1000000005"
        );
    }

    /// The case-insensitive lookup, isolated from the fixture's leg
    /// inconsistency above: an EXPIRED order whose one leg never filled
    /// (`ExecQuantity: "0"`, no `ExecutionPrice`), carrying the mixed-case
    /// `"Exp"` spelling, resolves to `"expired"` -- never `"cancelled"`, which
    /// would journal a withdrawal stadium never made; reconcile's
    /// `map_broker_terminal` carries a distinct `"expired" =>
    /// TerminalState::Expired` arm.
    #[tokio::test]
    async fn an_expired_order_with_the_pre_fix_mixed_case_spelling_resolves_to_expired_not_a_hard_abort()
     {
        let server = MockServer::start().await;
        let mut order = measured_filled_order_json();
        order["Status"] = serde_json::json!("Exp");
        order["Legs"][0]["ExecQuantity"] = serde_json::json!("0");
        order["Legs"][0]
            .as_object_mut()
            .unwrap()
            .remove("ExecutionPrice");
        mount_empty_open_orders(&server).await;
        mount_historical_orders(&server, serde_json::json!([order])).await;
        let b = broker_at(&server);
        let since: jiff::Timestamp = "2026-07-31T00:00:00Z".parse().unwrap();
        let snaps = b.orders_since("token", ACCOUNT, since).await.unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(
            snaps[0].state, "expired",
            "an expired order must journal as expired, not as a cancellation stadium never made"
        );
    }
}
