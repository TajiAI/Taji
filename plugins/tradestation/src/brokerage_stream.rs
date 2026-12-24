//! Brokerage streams: order and position state pushed over one long-lived HTTP
//! response, as an alternative to REST polling.
//!
//! # What this module is for, and what it is NOT for
//!
//! The push stream is **not** a latency win. Measured on the capture this module
//! is built against, POST -> the first frame naming the new order took **933 ms**,
//! against the refresh pass's 1 s cadence while an order is young. What it is
//! worth is elsewhere:
//!
//! | Property | Why it matters |
//! |---|---|
//! | **A marked snapshot on connect** | initial truth without a separate REST read, and without the "flat or not-yet-arrived?" ambiguity a poll has to resolve by waiting |
//! | No listing to repeat | a state that fails to terminalize costs one frame, not an account listing every pass |
//! | State changes arrive unasked | a terminal transition is one frame |
//! | Rate limit | one long-lived connection per stream instead of N polls/second/order |
//!
//! # Ground truth
//!
//! Everything asserted below is MEASURED in
//! one 40 s connect per stream, `sim-api.tradestation.com`, 2026-08-03 12:40 ET,
//! market open, one account holding 8 open SPXW 0DTE legs. The three `.raw` tapes
//! were captured byte-identically.
//!
//! A claim the capture does not settle is marked **UNMEASURED** and never
//! inferred from a sibling endpoint. There are three of them and they are
//! collected under "What this capture does not settle", below.
//!
//! ## Citation convention
//!
//! Cross-references to `stream.rs`, `barstream.rs`, `error.rs` and `auth.rs`
//! carry `file:NN` line numbers, each verified against the tree this module was
//! written into. References to `orders.rs`, `quotes.rs` and `http.rs` name the
//! **symbol** instead and give no line: all three were being rewritten
//! concurrently while this module was authored (`orders::STATUS_TABLE` grew from
//! 14 rows to 37 mid-way), so a line number here would have been stale before it
//! was ever read. A citation that has silently drifted manufactures confirmation
//! — worse than no citation — and a symbol name stays exactly as checkable
//! (`grep -n`) without the decay.
//!
//! # The end-of-snapshot marker is the entire reason to adopt, so it is a type
//!
//! Every stream replays current state on connect and then sends exactly one
//! `{"StreamStatus":"EndSnapshot"}` frame. Without that marker a consumer cannot
//! distinguish **"you are flat"** from **"your snapshot has not finished
//! arriving"**, and those two license opposite actions — the second one licenses
//! trading.
//!
//! Making the marker *observable* is not enough; a consumer can forget to check
//! it. So the boundary is in the type system instead:
//!
//! ```text
//!   SnapshotPhase<T>  --.snapshot().await-->  (Snapshot<T>, LivePhase<T>)
//!        ^                                          ^            ^
//!        |                                          |            |
//!   all you can do is drive it            the ONLY way to    the ONLY way to
//!   to the marker; it yields nothing      obtain a state     read steady-state
//!   before the marker arrives             set at all         updates
//! ```
//!
//! Three properties follow, and they are the point of the design:
//!
//! 1. **An empty state is unobservable before the snapshot completes.**
//!    [`SnapshotPhase`] has no accessor for the items it is accumulating. The
//!    only value that carries a state set is [`Snapshot`], and the only
//!    constructor of a [`Snapshot`] is the arrival of the marker. So
//!    `Snapshot::is_empty() == true` means *flat*, unconditionally — it is the
//!    one empty-means-flat signal in this module.
//! 2. **A truncated snapshot is an `Err`, never an empty `Ok`.** If the response
//!    ends before the marker, [`SnapshotPhase::snapshot`] returns `Err`; it
//!    cannot return the partial set, because the partial set has no type. This is
//!    the fail-closed rule `taji_plugin::vendor::brokerage::ExecutionOps::positions` /
//!    `orders_since` are held to (`Err` on a failed read, never `Ok(vec![])`),
//!    enforced one layer earlier.
//! 3. **A reconnect cannot skip the snapshot.** There is deliberately no
//!    `reset_for_reconnect` on [`LivePhase`] (contrast
//!    `quotes::QuoteStreamSession::reset_for_reconnect`):
//!    a redial produces a new `reqwest::Response`, and the only thing that
//!    consumes one is [`SnapshotPhase`]. Recovery therefore re-establishes truth
//!    by construction rather than by the caller remembering to.
//!
//! | Stream | marker frame index (0-based) | frames before it |
//! |---|---|---|
//! | orders | 27 of 35 | 27 whole order objects |
//! | positions | 8 of 54 | 8 whole position objects |
//! | positions `?changes=true` | 8 of 53 | 8 whole position objects |
//!
//! # `?changes=true` is not supported, at all
//!
//! The delta stream sends **partial** objects after the snapshot, keyed by
//! `PositionID`. A whole frame can be `{"PositionID":"100000010","Last":"1"}` —
//! `Quantity` **absent, not zero**. 44 of its 53 frames are partial. A consumer
//! that defaults a missing field reads that as a flat position, which is the
//! founding case for the no-silent-defaults rule ("loud-fail on a missing field is correct; silent defaults
//! silently produce wrong answers").
//!
//! Two shapes were weighed:
//!
//! 1. **Expose it behind a distinct `PositionDelta` with `Option` fields and no
//!    conversion into the complete type.** Safe, and useless: correct use needs a
//!    stateful merge that does not exist here, so the type would be dead code on
//!    the money path that nonetheless *looks* adoptable.
//! 2. **Omit it entirely (chosen).** No URL this module can build carries the
//!    parameter, and [`StreamedPosition::decode`] — the only position decoder
//!    here — refuses a partial frame outright, because it decodes through
//!    `orders::parse_positions`, whose row decoder (`orders::parse_position_row`)
//!    loud-fails on an absent `Symbol`/`Quantity`/`LongShort`.
//!    That was checked against all 44
//!    real partial frames.
//!
//! It saved nothing to give up: **53 frames versus 54** in the same window, and
//! the delta stream's own snapshot is full objects anyway, so the bandwidth
//! claim only ever applied to steady state.
//!
//! [`positions_stream_url`] takes no query-string parameter and appends none, so
//! the only way to reach the delta stream through this module would be to smuggle
//! `?changes=true` through the account-id path segment — which
//! `validate_account` refuses.
//!
//! # `FrameReader` is safe here, measured rather than reasoned
//!
//! `stream::Frame::classify` (`src/stream.rs:46-60`) calls any frame carrying
//! `StatusCode` or `Error` a `stream::Frame::Control` — a transport fault. A **rejected
//! order** is a plausible way for that to go wrong: an order the venue refused is
//! data, and misreading it as a fault would halt on a routine business outcome.
//!
//! Measured across all 142 frames of the three tapes, including 9 `REJ` /
//! `Rejected` orders: **0 control frames, 0 decode errors.** Rejected orders
//! carry `RejectReason`; none carries a top-level `Error` key.
//! This was checked on the real bytes,
//! because it is the property that makes reusing the production framer here safe.
//!
//! # Frame taxonomy
//!
//! After `FrameReader` (chunk reassembly) and `Frame::into_data` (control frames
//! become `Err`), four frame classes remain, split by `classify`:
//!
//! | Class | Discriminant | Observed |
//! |---|---|---|
//! | end-of-snapshot | `StreamStatus == "EndSnapshot"` | 1 per stream, exactly |
//! | go-away | `StreamStatus == "GoAway"` | documented, not captured: the server is about to end the stream and the client restarts it |
//! | heartbeat | a `Heartbeat` key | 4 on orders; **0** on both position streams |
//! | payload | neither | 30 orders, 53 + 52 position frames |
//!
//! Any *other* `StreamStatus` value is refused (`Err`), in both phases, and a
//! second `EndSnapshot` in the live phase is refused too: it would mean the
//! vendor restarted the snapshot, which makes the [`Snapshot`] the caller already
//! holds stale. Both are UNMEASURED shapes, and refusing an unmeasured
//! state-affecting frame is this crate's standing choice.
//!
//! # Heartbeats are irregular here — do NOT port the market-data model
//!
//! `quotes.rs` sees a steady 5.0 s heartbeat on the market-data quote stream
//! (`quotes`'s module doc, "The heartbeat payload is now MEASURED"). The
//! brokerage order stream does not behave that way.
//!
//! | Measurement | Value |
//! |---|---|
//! | order-stream heartbeat gaps | 9870 / 7882 / 6427 ms (**n = 3**, from the arrival index) |
//! | position-stream heartbeats | **0 in 40 s** — the streams were never idle |
//!
//! `n = 3`, one 40 s window, one account, one session. That is far too thin to
//! set a timeout from, so [`SUGGESTED_READ_DEADLINE`] is a starting point rather
//! than a validated threshold, the read deadline is a required constructor
//! argument with no default (the same "both answers are wrong in some context"
//! reasoning as `barstream::SessionGate`, `src/barstream.rs:41-49`), and
//! [`LivePhase::since_last_frame`] is exposed so a caller can build its own
//! staleness policy on observation instead of on this constant.
//!
//! # What this capture does not settle
//!
//! - **UNMEASURED: what an IDLE positions stream does.** It emitted 0 heartbeats
//!   in 40 s *because it was never idle* — 8 open option legs, and every re-mark
//!   is a frame. Nothing here shows whether a flat account, or an open account
//!   outside market hours, gets heartbeats at all. If it does not, any armed read
//!   deadline fires on a healthy stream. This is the single largest open risk in
//!   adopting the positions stream and the measurement that closes it is a
//!   connect held across the close on a flat sim account.
//! - **UNMEASURED: reconnect and long-run behaviour.** One 40 s connect per
//!   stream. No disconnect, no mid-stream token expiry, no multi-hour soak.
//! - **UNMEASURED: the multi-account shape.** `{accounts}` is documented as a
//!   comma-separated list and this module builds one, but only a single-account
//!   connection was captured. Every payload frame carries `AccountID`, which is
//!   why [`StreamedOrder`] and [`StreamedPosition`] require it rather than
//!   assuming one account per connection.

use std::time::{Duration, Instant};

use serde_json::Value;
use taji_plugin::vendor::brokerage::InstrumentPosition;

use crate::error::{Result, TsError};
use crate::http::TsClient;
use crate::orders::TsOrder;
// `Frame` itself is named only in this module's tests -- the production path
// reaches it through `FrameReader::push`'s return type and calls `into_data`.
use crate::stream::FrameReader;

// ------------------------------------------------------------------- urls --

/// The exact value of the end-of-snapshot marker's `StreamStatus`.
pub const END_SNAPSHOT: &str = "EndSnapshot";

/// The `StreamStatus` the vendor sends before it ends a stream, documented at
/// <https://api.tradestation.com/docs/fundamentals/http-streaming>: "the client
/// must restart the stream".
pub const GO_AWAY: &str = "GoAway";

/// A starting point for the read deadline. **Not a validated threshold.**
///
/// Derived, not chosen: the mean of the three observed gaps is ~8.1 s and the
/// max is 9.870 s, but n = 3 cannot bound the tail of the distribution the
/// vendor is drawing from. The two errors are asymmetric — too *small* produces
/// a reconnect storm against a perfectly healthy stream (and, on the order
/// stream, re-replays the whole day's snapshot each time), while too *large*
/// only delays detection of a half-open socket. So this sits an order of
/// magnitude above the observed mean and accepts the detection latency.
///
/// It is emphatically not safe for an idle positions stream: see the module
/// doc's "what an IDLE positions stream does", which is unmeasured.
pub const SUGGESTED_READ_DEADLINE: Duration = Duration::from_secs(60);

/// Build the order-stream URL for `accounts`, scoped to `client`'s own
/// [`crate::http::Env`] via [`TsClient::v3_url`] — a
/// brokerage stream is account-scoped and must be reachable on sim, so the
/// crate-level `v3_url` free function (hardcoded to `API_BASE`) is wrong here.
///
/// # Errors
///
/// [`TsError::InvalidRequest`] if `accounts` is empty or any entry fails
/// `validate_account`.
pub fn orders_stream_url(client: &TsClient, accounts: &[&str]) -> Result<String> {
    Ok(client.v3_url(&format!(
        "brokerage/stream/accounts/{}/orders",
        accounts_segment(accounts)?
    )))
}

/// Build the position-stream URL for `accounts`.
///
/// **Takes no options and appends no query string.** That is the enforcement of
/// the module doc's `?changes=true` decision: there is no parameter to pass, so
/// the delta stream is not reachable from here. See `validate_account` for the
/// one remaining way a caller could have tried to append one.
///
/// # Errors
///
/// [`TsError::InvalidRequest`] if `accounts` is empty or any entry fails
/// `validate_account`.
pub fn positions_stream_url(client: &TsClient, accounts: &[&str]) -> Result<String> {
    Ok(client.v3_url(&format!(
        "brokerage/stream/accounts/{}/positions",
        accounts_segment(accounts)?
    )))
}

/// Build the position-group stream URL for one account: `grouptype=custom`,
/// the only type the write endpoints apply to, and no `aggregates` or
/// `automerge`, which a custom stream answers with a 400.
///
/// # Errors
///
/// [`TsError::InvalidRequest`] if `account` fails `validate_account`.
pub fn position_groups_stream_url(client: &TsClient, account: &str) -> Result<String> {
    Ok(client.v3_url(&format!(
        "brokerage/stream/accounts/{}/positiongroups?grouptype=custom",
        accounts_segment(&[account])?
    )))
}

/// The most account ids either brokerage stream accepts in ONE request.
///
/// > "List of valid Account IDs for the authenticated user in comma separated
/// > format; for example `"10000001,68910124"`. **1 to 25 Account IDs can be
/// > specified, comma separated.**"
///
/// (the v3 OpenAPI document, for `StreamOrders` and
/// `StreamPositions` -- the same sentence on
/// both, read directly. The non-stream brokerage reads carry the same 1..25
/// with a trailing "Recommended batch size is 10." that these two omit; this
/// crate builds no multi-account list on those paths, so nothing here encodes
/// that recommendation.)
///
/// The lower bound of the vendor's "1 to 25" is already enforced separately by
/// [`accounts_segment`]'s empty check, which predates this constant and carries
/// its own message.
///
/// Not the same number as any market-data cap -- see [`crate::enforce_batch_cap`].
/// Every caller in this repo passes ONE account, so this is a guard on a margin,
/// not on a live defect.
pub const MAX_STREAM_ACCOUNTS: usize = 25;

fn accounts_segment(accounts: &[&str]) -> Result<String> {
    if accounts.is_empty() {
        return Err(TsError::InvalidRequest(
            "brokerage stream needs at least one account id".into(),
        ));
    }
    crate::enforce_batch_cap(
        accounts.len(),
        MAX_STREAM_ACCOUNTS,
        "/v3/brokerage/stream/accounts/{accounts}",
        "account id",
    )?;
    for account in accounts {
        validate_account(account)?;
    }
    Ok(accounts.join(","))
}

/// Refuse any account id that is not ASCII alphanumeric.
///
/// This is a **query-string injection guard**, not a format check.
/// `TsClient::guard_v3` only anchors the `{base}/v3/`
/// prefix, so `positions_stream_url(c, &["1234?changes=true"])` would sail
/// through it and open the delta stream this module refuses to support — the one
/// remaining path to the `Quantity`-absent frames. `/` would likewise repoint the
/// request at an entirely different resource under the same prefix.
///
/// Every account id this crate has handled is ASCII alphanumeric. Whether the
/// vendor can issue one containing a separator is **UNMEASURED**; if it can, this
/// refuses at URL-build time, loudly and immediately, which is the failure this
/// crate prefers to a silently wrong URL.
///
/// # Errors
///
/// [`TsError::InvalidRequest`], naming the offending position but **never the
/// account id itself** — an id is not logged by this crate.
fn validate_account(account: &str) -> Result<()> {
    if account.is_empty() {
        return Err(TsError::InvalidRequest(
            "brokerage stream account id is empty".into(),
        ));
    }
    if let Some(i) = account.chars().position(|c| !c.is_ascii_alphanumeric()) {
        return Err(TsError::InvalidRequest(format!(
            "brokerage stream account id carries a non-alphanumeric character at index {i} -- \
             refused rather than interpolated into the URL path, because a separator there could \
             append a query string (notably ?changes=true, the partial-object position stream this \
             module deliberately does not support) or repoint the request at another resource. The \
             id itself is not reproduced here."
        )));
    }
    Ok(())
}

// --------------------------------------------------------------- payloads --

/// One order frame off the brokerage order stream.
///
/// # Why `order` is [`TsOrder`] and not a stream-local struct
///
/// The stream serves the same order objects `GET /orders` does — the snapshot is
/// the same population that endpoint returns. `orders::TsOrder` is this crate's
/// one order decoder, and `orders::normalize_state` /
/// `orders::is_terminal_status` are written against it. A second struct over the
/// same keys would be a second thing to keep in step with the venue.
///
/// The two extra fields here are **disjoint from `TsOrder`'s key set**
/// (`orders::ORDER_KNOWN_KEYS`), so they are not a competing decode of anything:
/// `TsOrder` deliberately models only "the fields this crate reads", and neither
/// of these is one of them.
#[derive(Clone, PartialEq)]
pub struct StreamedOrder {
    /// `AccountID` — required, present on all 30 measured order frames.
    ///
    /// Required rather than `Option` because `{accounts}` is a comma-separated
    /// list: on a multi-account connection a frame that does not say which
    /// account it belongs to cannot be routed, and guessing "the only account"
    /// would be right until the day a second one is added. Never logged — see
    /// this type's `Debug`.
    pub account_id: String,
    /// The order itself.
    pub order: TsOrder,
    /// `RejectReason` — present on 9 of 30 measured order frames, all of them
    /// `Status: "REJ"` / `StatusDescription: "Rejected"`.
    ///
    /// `Option` is the measured SHAPE, not a default: an accepted order does not
    /// carry the key at all, and `None` stays distinguishable from a value. It is
    /// **observational only** — nothing in this crate decides on it; the decision
    /// field is `TsOrder::status`, resolved against `orders::STATUS_TABLE`, which
    /// already classifies `REJ`.
    pub reject_reason: Option<String>,
}

/// Redacts `account_id`. A `{:?}` on a wire struct is the classic way an account
/// id reaches a log file — same reasoning as `auth::TokenStore`'s hand-written
/// `Debug`.
impl std::fmt::Debug for StreamedOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamedOrder")
            .field("account_id", &"<redacted>")
            .field("order", &self.order)
            .field("reject_reason", &self.reject_reason)
            .finish()
    }
}

impl StreamedOrder {
    /// Decode one already-classified payload frame.
    ///
    /// `TsOrder` is decoded by its own `serde` impl, unchanged.
    ///
    /// The unknown-key census that `orders::TsOrdersEnvelope::parse_page` runs is
    /// deliberately NOT applied here. Its `ORDER_KNOWN_KEYS` list is scoped to
    /// what the REST decoder reads, so on this wire it would report a dozen of
    /// the stream's *normal* keys (`Spread`, `Routing`, `StatusDescription`,
    /// `CommissionFee`, ...) as vendor drift, once per process — a census that
    /// cries wolf is worse than none, and it would bury a real drift signal.
    /// A stream-scoped census would need `orders::census_and_warn_once` to be
    /// reachable from here; it is private today.
    ///
    /// # Errors
    ///
    /// [`TsError::UnrecognizedValue`] if `AccountID` is absent or not a string,
    /// or if `RejectReason` is present but not a string; whatever `serde` reports
    /// if the order body does not match `TsOrder`.
    pub fn decode(v: &Value) -> Result<Self> {
        let account_id = required_str(v, "AccountID", "order")?.to_string();
        let reject_reason = match v.get("RejectReason") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => {
                return Err(TsError::UnrecognizedValue(format!(
                    "order stream frame carries a non-string RejectReason ({other})"
                )));
            }
        };
        let order: TsOrder = serde_json::from_value(v.clone()).map_err(|e| {
            TsError::UnrecognizedValue(format!(
                "order stream frame did not match TsOrder ({e}) -- decoded through the crate's one \
                 order decoder (orders::TsOrder) rather than a stream-local copy"
            ))
        })?;
        Ok(Self {
            account_id,
            order,
            reject_reason,
        })
    }
}

/// One position frame off the brokerage position stream — always a **complete**
/// position. There is no partial counterpart in this module by design; see the
/// module doc's `?changes=true` section.
#[derive(Clone, PartialEq)]
pub struct StreamedPosition {
    /// `AccountID` — required, present on all 53 measured full position frames.
    /// Required for the same routing reason as [`StreamedOrder::account_id`], and
    /// never logged.
    pub account_id: String,
    /// `PositionID` — the vendor's own key for this position, required.
    ///
    /// Carried because the steady-state phase re-sends whole objects for
    /// positions that already appeared in the snapshot (45 re-marks over 8
    /// distinct ids in the capture), so a consumer maintaining a live book needs
    /// the vendor's identity to replace by, not a symbol it inferred.
    pub position_id: String,
    /// The neutral, signed position (`taji-brokerage/src/execution.rs:66-72`) —
    /// exactly what `ExecutionOps::positions` returns, so a stream-fed book and a
    /// REST-fed book are the same shape.
    pub position: InstrumentPosition,
}

/// Redacts `account_id`; see [`StreamedOrder`]'s `Debug`.
impl std::fmt::Debug for StreamedPosition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamedPosition")
            .field("account_id", &"<redacted>")
            .field("position_id", &self.position_id)
            .field("position", &self.position)
            .finish()
    }
}

impl StreamedPosition {
    /// Decode one already-classified payload frame into a COMPLETE position, or
    /// refuse.
    ///
    /// # Why this routes through `orders::parse_positions`
    ///
    /// The sign/magnitude decode is not mechanical: `LongShort` is the sign
    /// authority and `Quantity.abs()` the magnitude authority, a `"Long"` row
    /// with a negative `Quantity` is a refused contradiction, and a zero
    /// `Quantity` is refused outright (`orders::parse_position_row`, and that
    /// function's own doc for why). Re-deriving any of that here would be a
    /// second decoder for the same JSON that could drift on the money path.
    ///
    /// That row decoder is private, so this wraps the frame in the one-row
    /// envelope its public entry point takes — `{"Errors":[],"Positions":[frame]}`
    /// (`orders::parse_positions`) — rather than copying it. The envelope is an
    /// adaptor, not a synthesized wire shape: `Errors: []` is the measured
    /// success shape of every captured positions read. Making
    /// `parse_position_row` public would remove the wrap; that is a change to a
    /// file this module does not own.
    ///
    /// # Errors
    ///
    /// [`TsError::UnrecognizedValue`] if `AccountID` or `PositionID` is absent or
    /// not a string, or if the row fails the position decode for any reason.
    ///
    /// **A `changes=true` partial frame is refused twice over, and the order
    /// matters to what the test can claim.** All 44 measured partials omit
    /// `AccountID` as well (0 of 44 carry it), so on the real bytes they die at
    /// the FIRST arm above. That alone would be a refusal for an incidental
    /// reason: it says nothing about a hypothetical partial that did carry the
    /// ids. The load-bearing arm is the second one —
    /// `Symbol`/`Quantity`/`LongShort` are all absent from a partial and each is
    /// individually loud-fail in `orders::parse_position_row` — so
    /// a one-off capture check re-attached the ids to
    /// each real partial and found it STILL refused, naming the missing
    /// position field. Neither path can yield a zero-quantity or otherwise
    /// plausible-looking position.
    pub fn decode(v: &Value) -> Result<Self> {
        let account_id = required_str(v, "AccountID", "position")?.to_string();
        let position_id = required_str(v, "PositionID", "position")?.to_string();
        Ok(Self {
            account_id,
            position_id,
            position: decode_position_row(v)?,
        })
    }
}

/// One position object, in a frame or a group's member list, as the neutral
/// position `orders::parse_positions` decodes: the one spelling of an
/// `instrument_id` and a signed quantity.
pub(crate) fn decode_position_row(v: &Value) -> Result<InstrumentPosition> {
    let envelope = serde_json::json!({ "Errors": [], "Positions": [v] });
    let mut rows = crate::orders::parse_positions(&envelope)?;
    if rows.len() != 1 {
        return Err(TsError::UnrecognizedValue(format!(
            "one position object decoded to {} rows, expected exactly 1",
            rows.len()
        )));
    }
    Ok(rows.remove(0))
}

/// Pull a required string field, loud-failing on absence or wrong type. Never
/// reproduces the value in the error — `AccountID` is one of its two call sites.
fn required_str<'a>(v: &'a Value, key: &str, what: &str) -> Result<&'a str> {
    v.get(key).and_then(Value::as_str).ok_or_else(|| {
        TsError::UnrecognizedValue(format!(
            "{what} stream frame is missing a string {key} -- required, never defaulted"
        ))
    })
}

// ------------------------------------------------------------ frame class --

/// A payload-or-control classification of one already-framed, already-non-control
/// JSON value.
#[derive(Debug, Clone, PartialEq)]
enum BrokerageFrame {
    /// An order or position object.
    Payload(Value),
    /// `{"StreamStatus":"EndSnapshot"}`.
    EndSnapshot,
    /// `{"StreamStatus":"GoAway"}`.
    GoAway,
    /// `{"Heartbeat":N,"Timestamp":"..."}` — carried raw, matching
    /// `quotes::QuoteEvent::Heartbeat`: the payload
    /// shape beyond the discriminant key is measured but nothing decides on it,
    /// and a typed struct would be a third place to keep in step for no gain.
    Heartbeat(Value),
}

/// Split one frame into the four classes the module doc's taxonomy names.
///
/// Pulled out as a free function for the same reason `quotes::classify_and_fold`
/// is (`quotes::classify_and_fold`): it makes the whole per-frame contract testable
/// against captured bytes without a live `reqwest::Response`, which cannot be
/// constructed offline.
///
/// # Errors
///
/// [`TsError::UnrecognizedValue`] on a `StreamStatus` whose value is neither
/// [`END_SNAPSHOT`] nor [`GO_AWAY`]: another value would be a state-affecting
/// frame this crate has never seen, and guessing past it is exactly what the
/// no-silent-defaults rule forbids.
fn classify(v: Value) -> Result<BrokerageFrame> {
    if let Some(status) = v.get("StreamStatus") {
        return match status.as_str() {
            Some(END_SNAPSHOT) => Ok(BrokerageFrame::EndSnapshot),
            Some(GO_AWAY) => Ok(BrokerageFrame::GoAway),
            _ => Err(TsError::UnrecognizedValue(format!(
                "brokerage stream carried StreamStatus {status} -- the only values known are \
                 {END_SNAPSHOT:?} and {GO_AWAY:?}, and an unrecognized stream-state frame is \
                 refused rather than ignored: ignoring one would keep a snapshot the vendor may \
                 have just invalidated"
            ))),
        };
    }
    if v.get("Heartbeat").is_some() {
        return Ok(BrokerageFrame::Heartbeat(v));
    }
    Ok(BrokerageFrame::Payload(v))
}

// ---------------------------------------------------------------- session --

/// A completed snapshot: the venue's whole current state for the requested
/// accounts, as of the [`END_SNAPSHOT`] marker.
///
/// **Only constructible by [`SnapshotPhase::snapshot`]**, which only returns one
/// once the marker has arrived. That is what makes [`Snapshot::is_empty`]
/// meaningful: it is the one place in this module where empty means *flat*
/// rather than *not yet known*.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot<T> {
    items: Vec<T>,
    frames: u64,
}

impl<T> Snapshot<T> {
    /// The state set. Empty means **flat** — the snapshot completed and carried
    /// nothing.
    #[must_use]
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Take the state set.
    #[must_use]
    pub fn into_items(self) -> Vec<T> {
        self.items
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The account is **flat**. Not "unknown" — see this type's doc.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Frames consumed reaching the marker, marker and heartbeats included.
    /// Observability only; `len()` is the state.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }
}

/// Byte reader shared by both phases: framing, the read deadline, and staleness.
///
/// The transport loop mirrors `barstream::BarStreamSession::next_batch`
/// (`src/barstream.rs:167-221`) and `quotes::QuoteStreamSession::next_batch` — one network read yields zero or more frames, a
/// partial tail stays buffered, and a `Frame::Control` becomes an `Err` before
/// any decoder sees it.
struct FrameSource {
    resp: reqwest::Response,
    reader: FrameReader,
    read_deadline: Duration,
    /// `"order"` / `"position"`, for error text only.
    what: &'static str,
    last_frame_at: Instant,
    frames: u64,
    /// Frames parsed out of a chunk but not yet delivered.
    ///
    /// **This queue is what makes the phase transition lossless**, and it is not
    /// optional. One network read can complete several frames, and the
    /// end-of-snapshot marker can sit anywhere inside that batch — the venue
    /// happened to end a chunk right after the marker in the capture, but
    /// nothing makes that a rule, and `stream.rs`'s founding measurement is
    /// precisely that chunk boundaries fall wherever they like. Without the
    /// queue, every frame after the marker **in the same chunk** would be
    /// dropped when [`SnapshotPhase::snapshot`] returns: the first steady-state
    /// order updates of the session, silently lost, on the money path. Caught by
    /// a test
    /// serving the whole tape as one chunk.
    pending: std::collections::VecDeque<BrokerageFrame>,
}

impl FrameSource {
    /// Next single classified frame, or `Ok(None)` at end of stream.
    ///
    /// The read deadline is **always armed**, unlike `barstream`'s
    /// caller-managed `SessionGate` (`src/barstream.rs:41-49`). That gate exists
    /// because NQ has a scheduled halt during which the venue legitimately sends
    /// nothing at all; no equivalent quiet window has been measured for a
    /// brokerage stream, and inventing a gate for an unmeasured one would be
    /// choosing a policy from no evidence. The residual risk this leaves is the
    /// module doc's first UNMEASURED item.
    async fn next_frame(&mut self) -> Result<Option<BrokerageFrame>> {
        loop {
            if let Some(f) = self.pending.pop_front() {
                self.frames += 1;
                return Ok(Some(f));
            }

            let chunk = match tokio::time::timeout(self.read_deadline, self.resp.chunk()).await {
                Ok(r) => r?,
                Err(_) => {
                    return Err(TsError::StreamStalled {
                        elapsed_secs: self.read_deadline.as_secs(),
                    });
                }
            };

            let Some(bytes) = chunk else {
                // End of stream. Any buffered tail is half a frame whose other
                // half died with the connection -- dropped, never parsed.
                self.reader.reset();
                return Ok(None);
            };

            let frames = self.reader.push(&bytes)?;
            if frames.is_empty() {
                continue;
            }
            // Liveness is a property of BYTES arriving, so it is stamped here
            // rather than on delivery: a batch drained over several calls must
            // not read as several separate signs of life.
            self.last_frame_at = Instant::now();

            for f in frames {
                // `into_data` is `Frame::Control -> Err(StreamControl)`. This is
                // where an in-band vendor error (an expired token on CONNECT
                // returns HTTP 200 with the refusal as frame one) stops being
                // possible to mistake for an order or a position.
                self.pending.push_back(classify(f.into_data()?)?);
            }
        }
    }

    /// Everything one network read made available: at least one frame, plus
    /// whatever else is already queued behind it.
    async fn next_batch(&mut self) -> Result<Option<Vec<BrokerageFrame>>> {
        let Some(first) = self.next_frame().await? else {
            return Ok(None);
        };
        let mut out = Vec::with_capacity(1 + self.pending.len());
        out.push(first);
        while let Some(f) = self.pending.pop_front() {
            self.frames += 1;
            out.push(f);
        }
        Ok(Some(out))
    }
}

/// The pre-snapshot phase: all a caller can do is drive it to the marker.
///
/// It exposes **no accessor for the state it is accumulating**, which is what
/// makes an empty-because-unknown state unobservable. See the module doc.
pub struct SnapshotPhase<T> {
    src: FrameSource,
    decode: fn(&Value) -> Result<T>,
}

impl<T> std::fmt::Debug for SnapshotPhase<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnapshotPhase")
            .field("what", &self.src.what)
            .field("frames", &self.src.frames)
            .finish_non_exhaustive()
    }
}

impl SnapshotPhase<StreamedOrder> {
    /// Wrap the order stream's response. Pair with [`orders_stream_url`] and
    /// `TsClient::get_stream`; the connect itself stays
    /// at the caller, matching `barstream`/`quotes`.
    ///
    /// `read_deadline` has no default on purpose — see [`SUGGESTED_READ_DEADLINE`].
    #[must_use]
    pub fn orders(resp: reqwest::Response, read_deadline: Duration) -> Self {
        Self {
            src: FrameSource {
                resp,
                reader: FrameReader::new(),
                read_deadline,
                what: "order",
                last_frame_at: Instant::now(),
                frames: 0,
                pending: std::collections::VecDeque::new(),
            },
            decode: StreamedOrder::decode,
        }
    }
}

impl SnapshotPhase<StreamedPosition> {
    /// Wrap the position stream's response. Pair with [`positions_stream_url`],
    /// which cannot request the `?changes=true` variant.
    #[must_use]
    pub fn positions(resp: reqwest::Response, read_deadline: Duration) -> Self {
        Self {
            src: FrameSource {
                resp,
                reader: FrameReader::new(),
                read_deadline,
                what: "position",
                last_frame_at: Instant::now(),
                frames: 0,
                pending: std::collections::VecDeque::new(),
            },
            decode: StreamedPosition::decode,
        }
    }
}

impl SnapshotPhase<crate::groups::Frame> {
    /// Wrap the custom position-group stream's response. Pair with
    /// [`position_groups_stream_url`]. One payload frame carries every group.
    #[must_use]
    pub fn groups(resp: reqwest::Response, read_deadline: Duration) -> Self {
        Self {
            src: FrameSource {
                resp,
                reader: FrameReader::new(),
                read_deadline,
                what: "position group",
                last_frame_at: Instant::now(),
                frames: 0,
                pending: std::collections::VecDeque::new(),
            },
            decode: crate::groups::decode_groups,
        }
    }
}

impl<T> SnapshotPhase<T> {
    /// Drive the stream to the [`END_SNAPSHOT`] marker and hand back the complete
    /// state plus the live phase.
    ///
    /// Consumes `self`: after this returns there is no pre-snapshot value left to
    /// re-read, and on the error paths there is no partial state to be tempted by
    /// — the accumulated items are dropped rather than returned.
    ///
    /// Heartbeats arriving during the snapshot are counted and discarded: they
    /// carry no state. None was observed inside a snapshot (all 4 arrived after
    /// the marker), so tolerating them is UNMEASURED — but a keep-alive cannot
    /// corrupt a state set, which is a different question from tolerating an
    /// unrecognized `StreamStatus`, which `classify` refuses.
    ///
    /// # Errors
    ///
    /// - [`TsError::StreamControl`] with `status: None` if the response **ends
    ///   before the marker**, or a [`GO_AWAY`] arrives before it. This is the fail-closed case the whole design is
    ///   for: a truncated snapshot must never surface as a short-but-complete
    ///   state set, so it is an `Err` and the partial items are discarded.
    ///   `StreamControl` is used because it is this crate's "the stream ended in a
    ///   way that is not data" channel and `is_recoverable()` is `true` for
    ///   `status: None` (`src/error.rs:102-106`), which is the correct policy —
    ///   redial and re-snapshot. Its own doc describes a *control frame* rather
    ///   than an EOF, so the honest fix is a dedicated variant in `error.rs`; that
    ///   is a file this module does not own.
    /// - [`TsError::StreamStalled`] if `read_deadline` elapses with no frame.
    /// - [`TsError::StreamControl`] from `Frame::into_data` on an in-band vendor
    ///   error frame.
    /// - Whatever the payload decoder reports on a frame it refuses. A refusal is
    ///   fatal to the snapshot rather than a skipped row: a silently dropped
    ///   position is a position the consumer does not know exists.
    pub async fn snapshot(self) -> Result<(Snapshot<T>, LivePhase<T>)> {
        let mut src = self.src;
        let decode = self.decode;
        let mut items = Vec::new();
        loop {
            // Frame at a time, deliberately: the marker can sit anywhere inside
            // one network read, and everything after it in that read belongs to
            // the live phase. See `FrameSource::pending` for what a batch-at-a-
            // time loop silently dropped here.
            match src.next_frame().await? {
                // A GoAway before the marker leaves the same truncated set as an EOF.
                None | Some(BrokerageFrame::GoAway) => {
                    return Err(TsError::StreamControl {
                        status: None,
                        message: format!(
                            "the {} stream ended after {} frames without the {END_SNAPSHOT} marker \
                             -- the {} objects received so far are a TRUNCATED snapshot and are \
                             discarded rather than returned, because a short state set is \
                             indistinguishable from a complete one at the consumer and an empty \
                             one licenses trading",
                            src.what,
                            src.frames,
                            items.len()
                        ),
                    });
                }
                Some(BrokerageFrame::Heartbeat(_)) => {}
                Some(BrokerageFrame::Payload(v)) => items.push(decode(&v)?),
                Some(BrokerageFrame::EndSnapshot) => {
                    let frames = src.frames;
                    return Ok((Snapshot { items, frames }, LivePhase { src, decode }));
                }
            }
        }
    }
}

/// One steady-state event, after the snapshot.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamUpdate<T> {
    /// A whole order or position object. On the position stream this REPLACES
    /// any prior state for the same [`StreamedPosition::position_id`]; it is
    /// never a partial merge, because the partial stream is not supported.
    Item(T),
    /// The vendor keep-alive, carried raw — see `BrokerageFrame::Heartbeat`.
    /// Surfaced rather than swallowed so a caller can build a staleness policy on
    /// it; the cadence is thin (n = 3) and irregular, so this module does not
    /// build one for it.
    Heartbeat(Value),
    /// The vendor is about to end this stream ([`GO_AWAY`]); the caller redials.
    /// The connection is proved: it delivered a whole snapshot first.
    GoAway,
}

/// The steady-state phase. **Only obtainable from [`SnapshotPhase::snapshot`]**,
/// so no consumer can read updates without first holding complete initial truth.
pub struct LivePhase<T> {
    src: FrameSource,
    decode: fn(&Value) -> Result<T>,
}

impl<T> std::fmt::Debug for LivePhase<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePhase")
            .field("what", &self.src.what)
            .field("frames", &self.src.frames)
            .field("since_last_frame", &self.since_last_frame())
            .finish_non_exhaustive()
    }
}

impl<T> LivePhase<T> {
    /// Wall-clock time since the last frame of ANY class — payload or heartbeat.
    ///
    /// The staleness signal this module offers instead of a heartbeat-count
    /// model: the order stream's heartbeats are irregular (9870 / 7882 / 6427 ms,
    /// **n = 3**) and both position streams sent none at all in 40 s, so "missed
    /// heartbeats" is not a quantity this evidence can define. Any threshold a
    /// caller sets on this is its own policy; see [`SUGGESTED_READ_DEADLINE`] for
    /// the one number derived here and how thin it is.
    #[must_use]
    pub fn since_last_frame(&self) -> Duration {
        self.src.last_frame_at.elapsed()
    }

    /// Frames consumed on this connection across BOTH phases.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.src.frames
    }

    /// Next batch of updates, or `Ok(None)` when the stream ends.
    ///
    /// An end of stream here is `Ok(None)`, not an error — unlike during the
    /// snapshot. The difference is what the caller already holds: after the
    /// snapshot it has complete truth as of a known point, so a disconnect is a
    /// liveness event to reconnect on; before it, a disconnect means it has
    /// nothing and must not be told otherwise. Reconnecting means a new response
    /// and therefore a new [`SnapshotPhase`] — there is no way to resume this one.
    ///
    /// # Errors
    ///
    /// - [`TsError::UnrecognizedValue`] on a second [`END_SNAPSHOT`]. UNMEASURED
    ///   (exactly one marker per stream was observed), and refused rather than
    ///   ignored: a fresh snapshot would mean the [`Snapshot`] the caller already
    ///   holds has been superseded, and this type cannot hand it a replacement.
    /// - [`TsError::StreamStalled`], [`TsError::StreamControl`], and payload
    ///   decode failures, exactly as in [`SnapshotPhase::snapshot`].
    pub async fn next_batch(&mut self) -> Result<Option<Vec<StreamUpdate<T>>>> {
        let Some(batch) = self.src.next_batch().await? else {
            return Ok(None);
        };
        let mut out = Vec::with_capacity(batch.len());
        for f in batch {
            match f {
                BrokerageFrame::Payload(v) => out.push(StreamUpdate::Item((self.decode)(&v)?)),
                BrokerageFrame::Heartbeat(v) => out.push(StreamUpdate::Heartbeat(v)),
                BrokerageFrame::GoAway => out.push(StreamUpdate::GoAway),
                BrokerageFrame::EndSnapshot => {
                    return Err(TsError::UnrecognizedValue(format!(
                        "the {} stream sent a second {END_SNAPSHOT} marker after {} frames -- the \
                         vendor is replaying state, which supersedes the Snapshot the caller \
                         already holds. Refused rather than ignored: this phase has no way to hand \
                         back a replacement, so continuing would leave the caller merging fresh \
                         state onto a stale base",
                        self.src.what, self.src.frames
                    )));
                }
            }
        }
        Ok(Some(out))
    }
}

// ------------------------------------------------------------------ tests --

#[cfg(test)]
mod tests {
    use super::*;
    // ------------------------------------------------- classify refusals --

    #[test]
    fn an_unrecognized_stream_status_is_refused_rather_than_ignored() {
        // Shape taken from the tape's own marker frame, value changed: the point
        // under test is the VALUE check.
        let e = classify(serde_json::json!({ "StreamStatus": "Restart" })).unwrap_err();
        assert!(matches!(e, TsError::UnrecognizedValue(_)));
        assert!(format!("{e}").contains("EndSnapshot"));
        assert!(
            !e.is_recoverable(),
            "re-reading the frame yields the same value"
        );
        assert_eq!(
            classify(serde_json::json!({ "StreamStatus": "GoAway" })).unwrap(),
            BrokerageFrame::GoAway
        );
    }

    // -------------------------------------------------------------- urls --

    fn client(env: crate::http::Env) -> TsClient {
        TsClient::with_http_and_env(
            "brokerage-stream-test",
            env,
            reqwest::Client::new(),
            crate::auth::TokenStore::new(crate::test_login("tok"), reqwest::Client::new()),
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        )
    }

    /// The `changes=true` decision, enforced at the URL rather than documented.
    #[test]
    fn a_stream_url_is_v3_on_the_clients_own_env_and_cannot_reach_the_partial_position_stream() {
        let c = client(crate::http::Env::Sim);
        for (url, exact) in [
            (
                orders_stream_url(&c, &["00002"]),
                "https://sim-api.tradestation.com/v3/brokerage/stream/accounts/00002/orders",
            ),
            (
                positions_stream_url(&c, &["00002"]),
                "https://sim-api.tradestation.com/v3/brokerage/stream/accounts/00002/positions",
            ),
            (
                positions_stream_url(&client(crate::http::Env::Live), &["00002", "5678DEF"]),
                "https://api.tradestation.com/v3/brokerage/stream/accounts/00002,5678DEF/positions",
            ),
        ] {
            let url = url.expect(exact);
            assert_eq!(url, exact);
            assert!(
                !url.contains('?'),
                "no query string is ever appended: {url}"
            );
            assert!(!url.contains("changes"), "{url}");
        }
        // The one remaining route to it: smuggling the parameter through the path
        // segment, which guard_v3's prefix check would NOT catch.
        for bad in ["1234?changes=true", "1234/positions", "12 34", "1234&x=1"] {
            let e = positions_stream_url(&c, &[bad]).unwrap_err();
            assert!(matches!(e, TsError::InvalidRequest(_)), "{bad:?} -> {e:?}");
            assert!(!format!("{e}").contains(bad), "the id is never reproduced");
        }
        assert!(
            positions_stream_url(&c, &[""]).is_err(),
            "an empty account id is refused too (checked separately: every error \
             message trivially 'contains' the empty string)"
        );
        assert!(positions_stream_url(&c, &[]).is_err(), "no account, no URL");
        assert!(
            positions_stream_url(&c, &["00002", "bad?x"]).is_err(),
            "every entry is validated, not just the first"
        );
    }

    /// The vendor's "1 to 25 Account IDs" on both stream paths, enforced at both
    /// ends. 25 builds; 26 refuses naming the count and the cap. Every caller in
    /// this repo passes one account, so this is a margin guard -- what it buys
    /// is a named error instead of a bare vendor 400, and a place where 25 is
    /// written down as NOT the market-data caps.
    #[test]
    fn an_account_list_over_twenty_five_refuses_on_both_streams() {
        let c = client(crate::http::Env::Sim);
        let ids: Vec<String> = (0..=MAX_STREAM_ACCOUNTS)
            .map(|i| format!("ACCT{i}"))
            .collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();

        assert!(
            orders_stream_url(&c, &refs[..MAX_STREAM_ACCOUNTS]).is_ok(),
            "exactly 25 is a legal request"
        );
        assert!(positions_stream_url(&c, &refs[..MAX_STREAM_ACCOUNTS]).is_ok());

        for err in [
            orders_stream_url(&c, &refs).unwrap_err(),
            positions_stream_url(&c, &refs).unwrap_err(),
        ] {
            let msg = format!("{err}");
            assert!(msg.contains("26 account ids"), "{msg}");
            assert!(msg.contains("at most 25"), "{msg}");
        }
        assert_ne!(
            MAX_STREAM_ACCOUNTS,
            crate::symbols::MAX_SYMBOL_DETAIL_SYMBOLS
        );
        assert_ne!(
            MAX_STREAM_ACCOUNTS,
            crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS
        );
    }

    // --------------------------------------------------------- transport --

    /// What a local test server should do after sending response headers.
    enum Serve {
        /// Send nothing more, ever: the half-open shape, where both sockets are
        /// open, no data arrives, and no lower layer raises an error.
        Silence,
    }

    /// Serve one chunked HTTP/1.1 response from a local socket.
    ///
    /// A local listener rather than `wiremock` for the same reason
    /// `barstream.rs:363-438` uses one: the two shapes under test are a response
    /// that ENDS and a response that never speaks, and a request/response mock
    /// expresses neither. Writes via `writable()`/`try_write` — the same pair
    /// that test uses, so this needs no tokio io-util feature the crate's
    /// dev-dependencies do not already carry.
    async fn serve_once(serve: Serve) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind an ephemeral local port");
        let addr = listener.local_addr().expect("local addr");
        let handle = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.expect("accept the one connection");
            // Read the request head first: closing with it unread resets the
            // connection and the client loses the response (tokio 1.54 starts
            // accepted sockets writable, so nothing else orders the two).
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.ends_with(b"\r\n\r\n") {
                sock.readable().await.expect("socket becomes readable");
                match sock.try_read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    Err(e) => panic!("test server read failed: {e}"),
                }
            }
            let out = b"HTTP/1.1 200 OK\r\n\
                content-type: application/vnd.tradestation.streams.v3+json\r\n\
                transfer-encoding: chunked\r\n\r\n"
                .to_vec();
            let mut written = 0usize;
            while written < out.len() {
                sock.writable().await.expect("socket becomes writable");
                match sock.try_write(&out[written..]) {
                    Ok(n) => written += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    Err(e) => panic!("test server write failed: {e}"),
                }
            }
            match serve {
                // Held open and silent, bounded only so the task terminates.
                Serve::Silence => tokio::time::sleep(Duration::from_secs(30)).await,
            }
        });
        (format!("http://{addr}/"), handle)
    }

    async fn open(serve: Serve) -> (reqwest::Response, tokio::task::JoinHandle<()>) {
        let (url, handle) = serve_once(serve).await;
        let resp = reqwest::Client::new()
            .get(url)
            .send()
            .await
            .expect("headers must resolve even when the body never arrives");
        (resp, handle)
    }

    /// The half-open socket: headers resolve, the body never arrives, no error is
    /// raised by any lower layer. The deadline is the only thing that notices —
    /// and it must not resolve the silence into an empty snapshot.
    #[tokio::test]
    async fn a_silent_stream_stalls_rather_than_reporting_a_flat_account() {
        let (resp, server) = open(Serve::Silence).await;
        let e = tokio::time::timeout(
            Duration::from_secs(5),
            SnapshotPhase::positions(resp, Duration::from_millis(80)).snapshot(),
        )
        .await
        .expect("the read deadline must fire well inside 5s")
        .unwrap_err();
        assert!(matches!(e, TsError::StreamStalled { .. }), "{e:?}");
        server.abort();
    }
}
