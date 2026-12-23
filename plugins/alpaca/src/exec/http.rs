//! Alpaca execution REST client.
//!
//! Every request goes through the login's budgets ([`crate::ratelimit::send`])
//! and is sent once per admit, the pair only as the login's markers. Reads retry
//! a timeout, a failed connect, a 5xx or a body fault, re-admitting each attempt.
//! A 429 is never retried: it holds its budget and answers `RateLimited` (on a
//! placement, outcome unknown: `SubmitError::Ambiguous`). Writes are sent once
//! here; `AlpacaEquityBroker::settle` re-POSTs an ambiguous single order once,
//! after its `client_order_id` lookup finds none, Alpaca refusing a second
//! order under that id.
//! Failures are `Result<_, BrokerageError>` at every boundary.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::{Held, Kind};
use taji_plugin::vendor::brokerage::{
    BrokerageError, Fee, Money, VenueClock, VenueFill, VenueReads,
};
use tokio::time::sleep;

use crate::ratelimit::{self, RateLimits, Scope, Sent};

use super::models::{
    AlpacaAccount, AlpacaClocks, AlpacaFeeActivity, AlpacaFill, AlpacaOptionContracts, AlpacaOrder,
    AlpacaPosition,
};
use super::orders::AlpacaReplaceRequest;

/// Retry cap for the GET retry envelope (mirrors `lib.rs::MAX_RETRIES`;
/// module-local so `exec/` stays decoupled from the data-path root).
const MAX_RETRIES: u32 = 5;

/// The bound on one order write (and the by-`coid` lookup that settles a place): a place
/// whose POST goes unanswered must leave the lookup that settles it time inside the call's
/// budget (`broker::CALL_BUDGET`). Overrides the client's 30 s, which reads keep.
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(4);

/// Pages a paged read (`list_orders`, `order_fills`, `fees_since`) takes before
/// it stops.
const MAX_ORDER_PAGES: usize = 50;

/// The discriminating substring in Alpaca's `POST /v2/orders` error body `message`
/// for a duplicate `client_order_id`. Checked against the MESSAGE, never the `code`:
/// the `code` is NOT unique to the duplicate case (real Alpaca paper transcripts show
/// `40010001` also returned for "qty must be > 0", and `42210000` also returned for
/// "asset not found"). Verified on paper; see `classify_submit_failure`.
const DUPLICATE_COID_MESSAGE: &str = "client_order_id must be unique";

/// Outcome of a failed `POST /v2/orders`, classified by whether the venue
/// definitively rejected the order, already holds one under the same id (duplicate
/// `client_order_id`, open or finished), or the outcome is unknown (transport failure / 5xx). See
/// `classify_submit_failure` for the classification rules; the `place_order`
/// impl decides how each variant is handled downstream (definitive reject -> local
/// terminal reject; duplicate / ambiguous -> retain the order for reconciliation,
/// never a local reject).
#[derive(Debug, Clone)]
pub enum SubmitError {
    /// The venue definitively rejected the order (a non-duplicate 4xx: bad qty,
    /// unknown asset, insufficient buying power, ...). Safe to emit a local
    /// terminal reject -- nothing is live at the venue for this order.
    DefinitiveReject { status: u16, body: String },
    /// The venue already holds an order under this `client_order_id`, open or
    /// finished -- it is not rejected. Emitting a local reject here would desync local
    /// state from the venue's truth.
    Duplicate { body: String },
    /// Outcome unknown: a transport failure (timeout / connection reset) or a 5xx
    /// response. The order may or may not have reached / been processed by the
    /// venue. Must not be treated as a reject.
    Ambiguous { detail: String },
    /// The connection failed before the request was written: nothing reached
    /// the venue.
    NotSent { detail: String },
    /// The key's budget refused it before the send: nothing reached the venue.
    NotAdmitted { held: Held },
}

impl fmt::Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubmitError::DefinitiveReject { status, body } => {
                write!(f, "POST /v2/orders definitive reject ({status}): {body}")
            }
            SubmitError::Duplicate { body } => {
                write!(f, "POST /v2/orders duplicate client_order_id: {body}")
            }
            SubmitError::Ambiguous { detail } => {
                write!(f, "POST /v2/orders ambiguous outcome: {detail}")
            }
            SubmitError::NotSent { detail } => {
                write!(f, "POST /v2/orders not sent: {detail}")
            }
            SubmitError::NotAdmitted { held } => {
                write!(f, "POST /v2/orders not sent: {held}")
            }
        }
    }
}

impl std::error::Error for SubmitError {}

/// Known-DEFINITIVE reject wording substrings, captured from real Alpaca paper
/// transcripts bad qty, insufficient buying power, unknown/untradable
/// asset. Matched case-INSENSITIVELY (needles are lowercase; the body is lowercased
/// once before matching). Used by `is_recognized_reject_body` to detect message-wording
/// DRIFT: a 4xx reject whose body matches NEITHER these NOR the duplicate wording is a
/// possible Alpaca wording change and gets a LOUD warn in `submit_order` (a silently
/// drifted DUPLICATE wording would otherwise become a false `DefinitiveReject` -> strand).
const KNOWN_DEFINITIVE_REJECT_SUBSTRINGS: &[&str] = &[
    "qty must be",
    "insufficient",
    "buying power",
    "not found",
    "asset",
    "not tradable",
    "not tradeable",
    // An option market order with no bid (403 40310000, measured 2026-09-24).
    "no available quote",
];

/// A read's non-success answer: 401 and 403 refuse the key. A write maps only
/// 401 to `Auth`: Alpaca answers 403 for trading refusals too.
fn read_error(context: &str, status: StatusCode, body: String) -> BrokerageError {
    let words = format!("{context} failed: {status} -- {body}");
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        BrokerageError::Auth(words)
    } else {
        BrokerageError::Provider(words)
    }
}

/// Pure (no I/O) classifier for a failed `POST /v2/orders`, so it is unit-testable
/// without a live HTTP server. See `SubmitError` for the three-way taxonomy.
///
/// Rules, in order:
/// 1. `transport_error.is_some()` (the `.send()` call itself failed, e.g. timeout /
///    connection reset) -> `Ambiguous` -- the POST may never have reached the venue.
/// 2. `status` is a 5xx -> `Ambiguous` -- the venue may have accepted the order
///    before failing to return a response.
/// 3. `status` is `408` (Request Timeout) or `429` (Too Many Requests) -> `Ambiguous` --
///    whether the order landed is unknown, and a terminal reject on the OPG flatten
///    path would abandon the flatten while the long is still held -> silent
///    overnight strand.
/// 4. Otherwise (a non-success 4xx, or any other non-success status): the body's
///    `message` is checked (case-insensitively) for the `DUPLICATE_COID_MESSAGE`
///    substring -> `Duplicate`; any other body -> `DefinitiveReject`. The substring
///    check is deliberately a raw string match (not a struct-parse) -- Alpaca's error
///    envelope is a foreign, evolving format and a substring match tolerates any shape.
#[must_use]
pub fn classify_submit_failure(
    transport_error: Option<&str>,
    status: Option<u16>,
    body: &str,
) -> SubmitError {
    if let Some(detail) = transport_error {
        return SubmitError::Ambiguous {
            detail: detail.to_string(),
        };
    }
    if let Some(s) = status
        && s >= 500
    {
        return SubmitError::Ambiguous {
            detail: format!("{s} server error: {body}"),
        };
    }
    if let Some(s) = status
        && (s == 408 || s == 429)
    {
        return SubmitError::Ambiguous {
            detail: format!("{s}, outcome unknown: {body}"),
        };
    }
    if body.to_lowercase().contains(DUPLICATE_COID_MESSAGE) {
        SubmitError::Duplicate {
            body: body.to_string(),
        }
    } else {
        SubmitError::DefinitiveReject {
            status: status.unwrap_or(0),
            body: body.to_string(),
        }
    }
}

/// A replace refused for a status a cancel and a place may route around
/// ([`AlpacaHttpClient::replace_order`]); `pending_cancel` and
/// `pending_replace` are not among them: that would undo the cancel or race the replace.
const NOT_REPLACEABLE_IN_STATUS: [&str; 2] = [
    "cannot replace order in accepted status",
    "cannot replace order in pending_new status",
];

/// A reject `body` in words a person reads: Alpaca's `message`. The orders holding the shares are the kernel's to name,
/// by their lines, never by Alpaca's ids. A body that is no such JSON is returned as it came.
#[must_use]
pub fn venue_words(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|json| json["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.to_string())
}

/// PURE (no I/O) predicate: does this 4xx reject `body` use wording this table recognizes --
/// either the known duplicate wording (`DUPLICATE_COID_MESSAGE`) or any captured
/// definitive-reject wording (`KNOWN_DEFINITIVE_REJECT_SUBSTRINGS`)? Matched
/// case-insensitively. A `false` result means the wording is UNRECOGNIZED (possible
/// Alpaca message drift) and `submit_order` emits a LOUD warn -- classification itself
/// is unchanged (an unrecognized 4xx still classifies as `DefinitiveReject`).
#[must_use]
pub fn is_recognized_reject_body(body: &str) -> bool {
    let lower = body.to_lowercase();
    if lower.contains(DUPLICATE_COID_MESSAGE) {
        return true;
    }
    KNOWN_DEFINITIVE_REJECT_SUBSTRINGS
        .iter()
        .any(|needle| lower.contains(needle))
}

#[derive(Debug, Clone)]
pub struct AlpacaHttpClient {
    client: Client,
    base_url: String,
    /// The pair, sent on every request as the login's markers.
    login: Login,
    /// The login's budgets, shared with every other client on it.
    limits: Arc<RateLimits>,
    /// [`WRITE_TIMEOUT`] but in a test that crosses it.
    pub(crate) write_timeout: Duration,
}

impl AlpacaHttpClient {
    /// Builds the client every request of `login` goes out on.
    ///
    /// # Errors
    /// Returns an error if the underlying client fails to build.
    pub fn new(
        base_url: String,
        login: Login,
        request_timeout_secs: u64,
        limits: Arc<RateLimits>,
    ) -> Result<Self, BrokerageError> {
        let client = taji_plugin::vendor::brokerage::http::order_client(Duration::from_secs(
            request_timeout_secs,
        ))
        .build()
        .map_err(|e| BrokerageError::Provider(format!("build Alpaca reqwest client: {e}")))?;
        Ok(Self {
            client,
            base_url,
            login,
            limits,
            write_timeout: WRITE_TIMEOUT,
        })
    }

    /// The configured REST base URL (e.g. `https://paper-api.alpaca.markets`).
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Open or hold the connection to the trading host: `/v2/clock`, on the
    /// clock's budget.
    pub async fn warm(&self) {
        let url = format!("{}/v2/clock", self.base_url);
        ratelimit::warm(
            &self.limits,
            &self.login,
            Scope::Clock,
            self.client.get(&url),
            &url,
        )
        .await;
    }

    /// One request of `url` through the login's budgets.
    async fn send(
        &self,
        kind: Kind,
        req: reqwest::RequestBuilder,
        url: &str,
    ) -> Result<reqwest::Response, Sent> {
        ratelimit::send(
            &self.limits,
            &self.login,
            kind,
            ratelimit::scope(url, ""),
            req,
        )
        .await
    }

    /// `GET` with retry -- see the module doc comment for the envelope this mirrors
    /// (`plugins/alpaca/src/lib.rs::fetch_json`): network-error, 5xx and body-read-error
    /// retry, re-admitted each attempt and capped at `MAX_RETRIES`; a refusal or a
    /// 429 is `RateLimited` at once, and a body that does not decode is `Provider` at once. `context` is a short label for log lines (e.g.
    /// `"GET /v2/account"`).
    async fn get_json<T: DeserializeOwned>(
        &self,
        kind: Kind,
        context: &str,
        url: &str,
    ) -> Result<T, BrokerageError> {
        let mut retries = 0u32;
        loop {
            let resp = match self.send(kind, self.client.get(url), url).await {
                Ok(r) => r,
                Err(Sent::Held(held) | Sent::Limited(held)) => return Err(held.into()),
                Err(Sent::Refused(why)) => {
                    return Err(BrokerageError::NotSent(format!("{context}: {why}")));
                }
                Err(Sent::Transport(e)) if e.is_timeout() || e.is_connect() => {
                    retries += 1;
                    if retries > MAX_RETRIES {
                        return Err(BrokerageError::Network(format!(
                            "{context}: network error after {MAX_RETRIES} retries: {e}"
                        )));
                    }
                    log::warn!("{context}: network error, retrying ({retries}/{MAX_RETRIES}): {e}");
                    sleep(Duration::from_secs(2)).await;
                    continue;
                }
                Err(Sent::Transport(e)) => {
                    return Err(BrokerageError::Network(format!(
                        "{context}: request failed: {e}"
                    )));
                }
                Err(Sent::Lost(why)) => {
                    return Err(BrokerageError::Network(format!(
                        "{context}: request failed: {why}"
                    )));
                }
            };

            let status = resp.status();

            if status.is_server_error() {
                retries += 1;
                if retries > MAX_RETRIES {
                    return Err(BrokerageError::Provider(format!(
                        "{context}: server error {status} after {MAX_RETRIES} retries"
                    )));
                }
                let backoff = Duration::from_secs(1 << retries);
                log::warn!("{context}: {status}, retrying ({retries}/{MAX_RETRIES})");
                sleep(backoff).await;
                continue;
            }

            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                return Err(read_error(context, status, body));
            }

            let why = match resp.bytes().await {
                Ok(body) => {
                    return serde_json::from_slice(&body).map_err(|e| {
                        BrokerageError::Provider(format!("{context}: parse response: {e}"))
                    });
                }
                Err(e) if e.is_timeout() || e.is_body() || e.is_decode() => e,
                Err(e) => {
                    return Err(BrokerageError::Provider(format!(
                        "{context}: parse response: {e}"
                    )));
                }
            };
            retries += 1;
            if retries > MAX_RETRIES {
                return Err(BrokerageError::Network(format!(
                    "{context}: body read error after {MAX_RETRIES} retries: {why}"
                )));
            }
            log::warn!("{context}: body read error, retrying ({retries}/{MAX_RETRIES}): {why}");
            sleep(Duration::from_secs(2)).await;
        }
    }

    /// `GET /v2/account`.
    ///
    /// # Errors
    /// Returns an error on transport failure (after retry), a non-success HTTP
    /// status (body included), or a response that does not match the account DTO.
    pub async fn get_account(&self) -> Result<AlpacaAccount, BrokerageError> {
        let url = format!("{}/v2/account", self.base_url);
        self.get_json(Kind::Read, "GET /v2/account", &url).await
    }

    /// `POST /v2/orders` — submit the translated auction-market order.
    ///
    /// The body is one of the strict request structs in `exec::orders`
    /// (`AlpacaOrderRequest` for equities, `AlpacaMlegOrderRequest` for an
    /// `order_class=mleg` option combo). Alpaca echoes
    /// our `client_order_id` back on the returned order (the reconciliation key).
    /// For an auction order the returned `status` is `accepted` (queued for the
    /// auction), NOT `filled`.
    ///
    /// SINGLE-SHOT, deliberately NOT wrapped in the retry envelope -- see the module
    /// doc comment.
    ///
    /// # Errors
    /// Returns a classified `SubmitError` (see `classify_submit_failure`) on: a
    /// transport failure, a non-success status, or a 2xx whose body fails to parse as
    /// `AlpacaOrder`. The last case is deliberately `Ambiguous`, not a reject: a 2xx
    /// means the venue DID accept the order, so treating an unparseable body as a
    /// reject would desync local state from the venue's truth. Only the venue id is
    /// lost, not the order's acceptance; recovery (REST reconciliation) finds it by
    /// `client_order_id`.
    pub async fn submit_order<B: serde::Serialize + Sync + ?Sized>(
        &self,
        req: &B,
    ) -> Result<AlpacaOrder, SubmitError> {
        let url = format!("{}/v2/orders", self.base_url);
        let post = self.client.post(&url).json(req).timeout(self.write_timeout);
        let resp = ratelimit::send(&self.limits, &self.login, Kind::Write, Scope::Trading, post)
            .await
            .map_err(unplaced)?;
        if !resp.status().is_success() {
            let status = resp.status();
            let s = status.as_u16();
            let body = resp.text().await.unwrap_or_default();
            // LOUD drift signal: a 4xx that will classify as Duplicate or DefinitiveReject
            // (NOT a 5xx / 408 / 429 transient, which are wording-agnostic Ambiguous) whose
            // body matches no wording this table recognizes is a possible Alpaca message-wording
            // change. Warn so a drifted DUPLICATE wording is caught loudly rather than
            // silently mis-classified as a DefinitiveReject (-> strand). Classification is
            // unchanged -- the warn is the added signal, not a reclassification.
            if s < 500 && s != 408 && s != 429 && !is_recognized_reject_body(&body) {
                log::warn!(
                    "Alpaca POST /v2/orders: UNRECOGNIZED reject wording (possible message drift) status={status}: {}",
                    venue_words(&body)
                );
            }
            return Err(classify_submit_failure(None, Some(s), &body));
        }
        resp.json::<AlpacaOrder>()
            .await
            .map_err(|e| SubmitError::Ambiguous {
                detail: format!(
                    "2xx but response body unparseable -- order accepted, venue id unknown: {e}"
                ),
            })
    }

    /// `DELETE /v2/orders/{id}` — cancel a single order (204 on success). A 404 means
    /// the order is already gone (filled/canceled/expired) and is treated as success
    /// (idempotent cancel), NOT an error. Sent once: the pass resolves an unknown
    /// outcome.
    ///
    /// # Errors
    /// `RateLimited` on a refusal or a 429, `Network` on a transport fault,
    /// `Auth` on a 401, `Refused` on a 422 (the order's status is not
    /// cancelable), else `Provider` for a non-success, non-404 status (body
    /// included).
    pub async fn cancel_order(&self, order_id: &str) -> Result<(), BrokerageError> {
        let url = format!("{}/v2/orders/{order_id}", self.base_url);
        let context = "DELETE /v2/orders/{id}";
        let resp = self
            .send(
                Kind::Write,
                self.client.delete(&url).timeout(self.write_timeout),
                &url,
            )
            .await
            .map_err(|sent| unanswered(context, sent))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND || status.is_success() {
            return Ok(());
        }
        let body = venue_words(&resp.text().await.unwrap_or_default());
        Err(if status == StatusCode::UNAUTHORIZED {
            BrokerageError::Auth(format!("{context} failed: {status} -- {body}"))
        } else if status == StatusCode::UNPROCESSABLE_ENTITY {
            BrokerageError::Refused {
                status: status.as_u16(),
                body,
            }
        } else {
            BrokerageError::Provider(format!("{context} failed: {status} -- {body}"))
        })
    }

    /// `PATCH /v2/orders/{id}` — re-price a working order. Returns the venue's
    /// FULL new order object (Alpaca mints a new id and a new
    /// `client_order_id`; the original gains a `replaced_by`).
    ///
    /// SINGLE-SHOT, deliberately NOT wrapped in the retry envelope, for
    /// `submit_order`'s reason exactly: a PATCH CREATES an order, so it is not
    /// idempotent, and a blind retry after an ambiguous first attempt could mint
    /// a second replacement. The caller (stadium's `handle_replace`) resolves an
    /// `Err` by QUERYING the old order rather than by re-sending.
    ///
    /// Not every working order is replaceable: "Order cannot be replaced when
    /// the status is `accepted`, `pending_new`, `pending_cancel` or
    /// `pending_replace`" (docs.alpaca.markets/reference/patchorderbyorderid-1,
    /// fetched 2026-11-24), answered `422 {"code":42210000,"message":"cannot
    /// replace order in accepted status"}` (paper, 2026-11-24). That refusal,
    /// of the order's state, is [`BrokerageError::NotInPlace`] for `accepted` and
    /// `pending_new` (an order already being cancelled or replaced stays
    /// `Refused`, its own cancel or replace not undone): `accepted` is
    /// the status an order sits in outside regular hours (received, not yet
    /// routed), so native replace is unavailable by SESSION while
    /// `supports_replace` is declared per venue and per asset class and is
    /// timeless, and a caller may cancel and place it again. Any other 4xx
    /// refuses the new terms (`limit_price must be > 0`, `order parameters
    /// are not changed`) and is [`BrokerageError::Refused`]: placed anew they
    /// would be refused too. Neither is a fabricated ack. No pre-flight state
    /// check is made against that list: the venue's answer is the measurement,
    /// and a local guess about it would only be able to be wrong. A 408 or a 5xx
    /// is `Provider`: the venue may have moved the order.
    ///
    /// **`held` is NOT on that list, and 2026-09-01 measured what that silence
    /// means.** A bracket child in status `held` — the parent entry unfilled —
    /// was PATCHed on the paper account and the venue answered **HTTP 200**,
    /// minting a replacement carrying `replaces: <old child id>`, `status:
    /// held`, `order_class: bracket`. So a held child IS replaceable and the
    /// entry does not have to fill first. Frame:
    /// captured by a replace drill, cell A.
    ///
    /// One venue on one day is not a law: the pre-flight check stays absent in both directions.
    ///
    /// # Errors
    /// Transport failure, a non-success status (body included), or a 2xx whose
    /// body does not parse as an order.
    pub async fn replace_order(
        &self,
        order_id: &str,
        req: &AlpacaReplaceRequest,
    ) -> Result<AlpacaOrder, BrokerageError> {
        let url = format!("{}/v2/orders/{order_id}", self.base_url);
        let context = "PATCH /v2/orders/{id}";
        let resp = self
            .send(
                Kind::Write,
                self.client
                    .patch(&url)
                    .json(req)
                    .timeout(self.write_timeout),
                &url,
            )
            .await
            .map_err(|sent| unanswered(context, sent))?;
        let status = resp.status();
        if !status.is_success() {
            let body = venue_words(&resp.text().await.unwrap_or_default());
            return Err(if status == StatusCode::UNAUTHORIZED {
                BrokerageError::Auth(format!("{context} failed: {status} -- {body}"))
            } else if status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT {
                if NOT_REPLACEABLE_IN_STATUS
                    .iter()
                    .any(|words| body.to_lowercase().contains(words))
                {
                    BrokerageError::NotInPlace(body)
                } else {
                    BrokerageError::Refused {
                        status: status.as_u16(),
                        body,
                    }
                }
            } else {
                BrokerageError::Provider(format!("{context} failed: {status} -- {body}"))
            });
        }
        resp.json::<AlpacaOrder>().await.map_err(|e| {
            BrokerageError::Provider(format!(
                "{context}: 2xx but the replacement order body is unparseable: {e}"
            ))
        })
    }

    /// `GET /v2/orders/{id}?nested=true` — fetch one order's current state.
    ///
    /// `nested=true` because `status_impl` —
    /// must see an `order_class=mleg` parent's children: they ARE the combo's
    /// instruments and legs, and the parent's own `symbol`/`side` are `""` on the
    /// wire. It is proven harmless on a simple order: `list_orders` has sent it
    /// for every order.
    ///
    /// `kind` is `Write` for a write's own read (a cancel's, a leg replace's),
    /// which debt never refuses, and which is held to [`WRITE_TIMEOUT`] in all, retries
    /// included.
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status (body included), or a
    /// DTO mismatch.
    pub async fn get_order(
        &self,
        kind: Kind,
        order_id: &str,
    ) -> Result<AlpacaOrder, BrokerageError> {
        let url = format!("{}/v2/orders/{order_id}?nested=true", self.base_url);
        let read = self.get_json(kind, "GET /v2/orders/{id}", &url);
        if !matches!(kind, Kind::Write) {
            return read.await;
        }
        tokio::time::timeout(self.write_timeout, read)
            .await
            .unwrap_or_else(|_| {
                Err(BrokerageError::Network(format!(
                    "GET /v2/orders/{{id}}: no answer in {} s",
                    self.write_timeout.as_secs()
                )))
            })
    }

    /// `GET /v2/orders:by_client_order_id`, sent once on a write's budget:
    /// the order, or `None` on a 404.
    ///
    /// # Errors
    /// `RateLimited` on a refusal or a 429, `Network` on a transport fault,
    /// `Auth` on a 401 or 403, `Provider` on any other status or a DTO mismatch.
    pub async fn order_by_client_id(
        &self,
        client_order_id: &str,
    ) -> Result<Option<AlpacaOrder>, BrokerageError> {
        let url = format!("{}/v2/orders:by_client_order_id", self.base_url);
        let context = "GET /v2/orders:by_client_order_id";
        let get = self
            .client
            .get(&url)
            .query(&[("client_order_id", client_order_id)])
            .timeout(self.write_timeout);
        let resp = self
            .send(Kind::Write, get, &url)
            .await
            .map_err(|sent| unanswered(context, sent))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(read_error(context, status, body));
        }
        resp.json()
            .await
            .map(Some)
            .map_err(|e| BrokerageError::Provider(format!("{context}: parse response: {e}")))
    }

    /// `GET /v2/orders?status=<status>&limit=500&direction=desc&nested=true` —
    /// every order submitted at or after `since`, and possibly some before it.
    /// `status` is one of `open` / `closed` / `all`. Alpaca returns a JSON ARRAY
    /// (not a `{results}` wrap) of at most 500, so this pages back on
    /// `until=<oldest submitted_at + 1µs>` (`until` is exclusive,
    /// docs.alpaca.markets/reference/getallorders-1, and an order sharing the
    /// oldest timestamp may have been cut from the page) until a short page or
    /// one whose oldest row is before `since`, keeping each id once.
    ///
    /// `nested=true` makes Alpaca return a bracket/OCO group as
    /// ONE top-level entry with its venue-minted children under `legs`, instead
    /// of as three sibling top-level orders. That is what lets `orders_impl` list
    /// only the parents: a child leg carries no `client_order_id` this adapter
    /// ever staked, so reconcile would read a flattened child as a FOREIGN order.
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status (body included), a
    /// DTO mismatch, or more than [`MAX_ORDER_PAGES`] pages: never a short answer.
    pub async fn list_orders(
        &self,
        status: &str,
        since: jiff::Timestamp,
    ) -> Result<Vec<AlpacaOrder>, BrokerageError> {
        let first = format!(
            "{}/v2/orders?status={status}&limit=500&direction=desc&nested=true",
            self.base_url
        );
        let mut url = first.clone();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for _ in 0..MAX_ORDER_PAGES {
            let page: Vec<AlpacaOrder> = self.get_json(Kind::Read, "GET /v2/orders", &url).await?;
            let full = page.len() >= 500;
            let before = out.len();
            let mut oldest: Option<jiff::Timestamp> = None;
            for o in page {
                let at = super::broker::order_created_at(&o)?;
                oldest = Some(oldest.map_or(at, |t| t.min(at)));
                if seen.insert(o.id.clone()) {
                    out.push(o);
                }
            }
            match oldest {
                Some(t) if full && out.len() == before => {
                    return Err(BrokerageError::Provider(format!(
                        "GET /v2/orders: more than 500 orders at {t} cannot be paged past; \
                         refusing a short answer"
                    )));
                }
                Some(t) if full && t >= since => {
                    let until = t
                        .checked_add(jiff::SignedDuration::from_micros(1))
                        .map_err(|e| BrokerageError::Provider(format!("GET /v2/orders: {e}")))?;
                    url = format!("{first}&until={until}");
                }
                _ => return Ok(out),
            }
        }
        Err(BrokerageError::Provider(format!(
            "GET /v2/orders: more than {MAX_ORDER_PAGES} pages of orders; refusing a short answer"
        )))
    }

    /// `GET /v2/account/activities/FILL?order_id=<id>&direction=asc&page_size=100`,
    /// paged on `page_token=<last id>` while a page is full
    /// (docs.alpaca.markets/reference/getaccountactivitiesbyactivitytype-1).
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status, a DTO mismatch, or
    /// more than [`MAX_ORDER_PAGES`] full pages: never a short answer.
    pub async fn order_fills(&self, order_id: &str) -> Result<Vec<AlpacaFill>, BrokerageError> {
        let first = format!(
            "{}/v2/account/activities/FILL?order_id={order_id}&direction=asc&page_size=100",
            self.base_url
        );
        let mut url = first.clone();
        let mut out = Vec::new();
        for _ in 0..MAX_ORDER_PAGES {
            let page: Vec<AlpacaFill> = self
                .get_json(Kind::Read, "GET /v2/account/activities/FILL", &url)
                .await?;
            let full = page.len() >= 100;
            let last = page.last().map(|f| f.id.clone());
            out.extend(page);
            match last {
                Some(id) if full => url = format!("{first}&page_token={id}"),
                _ => return Ok(out),
            }
        }
        Err(BrokerageError::Provider(format!(
            "GET /v2/account/activities/FILL: order {order_id} has more than \
             {MAX_ORDER_PAGES} pages of executions; refusing a short answer"
        )))
    }

    /// `GET /v2/account/activities?activity_types=<types>&after=<since>`, paged
    /// as [`Self::order_fills`].
    ///
    /// # Errors
    /// As [`Self::order_fills`].
    async fn activities_since<T: DeserializeOwned>(
        &self,
        types: &str,
        since_utc: i64,
        id: fn(&T) -> &str,
    ) -> Result<Vec<T>, BrokerageError> {
        let after = jiff::Timestamp::from_second(since_utc)
            .map_err(|e| BrokerageError::Provider(format!("{types} since {since_utc}: {e}")))?;
        let first = format!(
            "{}/v2/account/activities?activity_types={types}&after={after}&direction=asc&page_size=100",
            self.base_url
        );
        let what = format!("GET /v2/account/activities {types}");
        let mut url = first.clone();
        let mut out = Vec::new();
        for _ in 0..MAX_ORDER_PAGES {
            let page: Vec<T> = self.get_json(Kind::Read, &what, &url).await?;
            let full = page.len() >= 100;
            let last = page.last().map(|row| id(row).to_string());
            out.extend(page);
            match last {
                Some(last) if full => url = format!("{first}&page_token={last}"),
                _ => return Ok(out),
            }
        }
        Err(BrokerageError::Provider(format!(
            "{what}: more than {MAX_ORDER_PAGES} pages since {after}; refusing a short answer"
        )))
    }

    /// The `FEE` and `CFEE` activities at or after `since_utc`. `after` is a
    /// date on some docs pages, so a row before `since_utc` is dropped here.
    ///
    /// # Errors
    /// As [`Self::order_fills`], and a row whose amount or date does not parse.
    pub async fn fees_since(&self, since_utc: i64) -> Result<Vec<Fee>, BrokerageError> {
        let rows = self
            .activities_since("FEE,CFEE", since_utc, |row: &AlpacaFeeActivity| &row.id)
            .await?;
        let mut out = Vec::new();
        for row in rows {
            let fee = fee_of(row)?;
            if fee.at_utc >= since_utc {
                out.push(fee);
            }
        }
        Ok(out)
    }

    /// The `FILL` activities at or after `since_utc`, whoever placed the order.
    ///
    /// # Errors
    /// As [`Self::order_fills`], and a row whose symbol, side, numbers or time
    /// do not parse.
    pub async fn fills_since(&self, since_utc: i64) -> Result<Vec<VenueFill>, BrokerageError> {
        let rows = self
            .activities_since("FILL", since_utc, |row: &AlpacaFill| &row.id)
            .await?;
        let mut out = Vec::new();
        for row in rows {
            let fill = venue_fill_of(row)?;
            if fill.at >= since_utc {
                out.push(fill);
            }
        }
        Ok(out)
    }

    /// `GET /v2/positions` — all open positions (one call; JSON array).
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status (body included), or a
    /// DTO mismatch.
    pub async fn get_positions(&self) -> Result<Vec<AlpacaPosition>, BrokerageError> {
        let url = format!("{}/v2/positions", self.base_url);
        self.get_json(Kind::Read, "GET /v2/positions", &url).await
    }

    /// `POST /v2/positions/{contract}/exercise` or `/do-not-exercise` (`path`),
    /// no body, 200 with none. Single-shot: an exercise is not idempotent. A 4xx
    /// is the venue's refusal verbatim (`no available position for the
    /// specified contract`, `cannot exercise short position`), but a 408, which
    /// does not say whether the venue took it.
    ///
    /// # Errors
    /// Transport failure, or a non-success status (body included).
    pub async fn position_instruction(
        &self,
        contract: &str,
        path: &str,
    ) -> Result<(), BrokerageError> {
        let url = format!("{}/v2/positions/{contract}/{path}", self.base_url);
        let context = format!("POST /v2/positions/{{contract}}/{path}");
        let resp = self
            .send(Kind::Write, self.client.post(&url), &url)
            .await
            .map_err(|sent| unanswered(&context, sent))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body = venue_words(&resp.text().await.unwrap_or_default());
        Err(if status == StatusCode::UNAUTHORIZED {
            BrokerageError::Auth(format!("{context} failed: {status} -- {body}"))
        } else if status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT {
            BrokerageError::Refused {
                status: status.as_u16(),
                body,
            }
        } else {
            BrokerageError::Provider(format!("{context} failed: {status} -- {body}"))
        })
    }

    /// `GET /v2/options/contracts?<query>` — one page; `query` is the
    /// endpoint's own filters (`underlying_symbols=F&type=call&…`).
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status (body included), or a
    /// DTO mismatch.
    pub async fn option_contracts(
        &self,
        query: &str,
    ) -> Result<AlpacaOptionContracts, BrokerageError> {
        let url = format!("{}/v2/options/contracts?{query}", self.base_url);
        self.get_json(Kind::Read, "GET /v2/options/contracts", &url)
            .await
    }

    /// `GET /v3/clock?markets=NYSE` — the equity session's clock (read-only).
    ///
    /// # Errors
    /// Transport failure (after retry), a non-success status (body included), a
    /// DTO mismatch, or no NYSE row.
    pub async fn get_clock(&self) -> Result<VenueClock, BrokerageError> {
        let url = format!("{}/v3/clock?markets={CLOCK_MARKET}", self.base_url);
        venue_clock(self.get_json(Kind::Read, "GET /v3/clock", &url).await?)
    }
}

/// A place with no reply to read: `NotSent` only where nothing left (the
/// login's refusal, a connect that failed); anything after the bytes may have
/// left is `Ambiguous`.
fn unplaced(sent: Sent) -> SubmitError {
    match sent {
        Sent::Held(held) => SubmitError::NotAdmitted { held },
        Sent::Refused(detail) => SubmitError::NotSent { detail },
        Sent::Limited(_) => SubmitError::Ambiguous {
            detail: "429 after the POST; outcome unknown, the pass reads it back".into(),
        },
        Sent::Transport(e) if e.is_connect() => SubmitError::NotSent {
            detail: e.to_string(),
        },
        Sent::Transport(e) => classify_submit_failure(Some(&e.to_string()), None, ""),
        Sent::Lost(why) => classify_submit_failure(Some(&why), None, ""),
    }
}

/// A write with no reply to read: a refusal or a 429 is `RateLimited`, never
/// `Refused` (that would claim the venue did not act); one the login refused
/// is `NotSent`; a transport fault is `Network`.
fn unanswered(context: &str, sent: Sent) -> BrokerageError {
    match sent {
        Sent::Held(held) | Sent::Limited(held) => held.into(),
        Sent::Refused(why) => BrokerageError::NotSent(format!("{context}: {why}")),
        Sent::Transport(e) => BrokerageError::Network(format!("{context}: request failed: {e}")),
        Sent::Lost(why) => BrokerageError::Network(format!("{context}: request failed: {why}")),
    }
}

/// The reads that are not order flow. `account` is ignored: this client
/// carries the credential, and `/v2/account` answers for whichever account that
/// credential IS -- there is no other one to ask for.
impl VenueReads for AlpacaHttpClient {
    fn money(
        &self,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Money, BrokerageError>> + Send + '_>> {
        Box::pin(async move {
            let a = self.get_account().await?;
            Ok(Money {
                cash: Some(a.cash),
                equity: a.equity,
                buying_power: Some(a.buying_power),
                regt_buying_power: Some(a.regt_buying_power),
                options_buying_power: a.options_buying_power,
                non_marginable_buying_power: a.non_marginable_buying_power,
                maintenance_margin: a.maintenance_margin,
                options_level: a.options_trading_level.map(|level| match level {
                    serde_json::Value::String(level) => level,
                    level => level.to_string(),
                }),
                shorting_enabled: Some(a.shorting_enabled),
                asof_utc: now_utc(),
            })
        })
    }

    fn clock(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<VenueClock>, BrokerageError>> + Send + '_>> {
        Box::pin(async move { self.get_clock().await.map(Some) })
    }

    fn fees(
        &self,
        _account: &str,
        since_utc: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<Fee>>, BrokerageError>> + Send + '_>> {
        Box::pin(async move { self.fees_since(since_utc).await.map(Some) })
    }

    fn fills(
        &self,
        _account: &str,
        since_utc: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<VenueFill>>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move { self.fills_since(since_utc).await.map(Some) })
    }
}

/// A `FILL` activity as a [`VenueFill`]: `sell_short` is a sell.
fn venue_fill_of(row: AlpacaFill) -> Result<VenueFill, BrokerageError> {
    let bad = |what: &str| {
        BrokerageError::Provider(format!("fill activity {}: unreadable {what}", row.id))
    };
    let number =
        |raw: &str, what: &str| raw.parse::<rust_decimal::Decimal>().map_err(|_| bad(what));
    Ok(VenueFill {
        instrument: taji_plugin::vendor::brokerage::intent::Instrument::of_symbol(&row.symbol)
            .ok_or_else(|| bad("symbol"))?,
        side: match row.side.as_str() {
            "buy" => taji_plugin::vendor::brokerage::intent::Side::Buy,
            "sell" | "sell_short" => taji_plugin::vendor::brokerage::intent::Side::Sell,
            _ => return Err(bad("side")),
        },
        qty: number(&row.qty, "qty")?,
        price: number(&row.price, "price")?,
        at: row
            .transaction_time
            .parse::<jiff::Timestamp>()
            .map_err(|_| bad("transaction_time"))?
            .as_second(),
        execution_id: row.id.clone(),
        order_id: row.order_id.clone(),
    })
}

/// A fee activity as a [`Fee`]. A fee paid in the asset (no USD `net_amount`)
/// is `0`: the reconcile's `CryptoFee` adopt already moved the position by it.
fn fee_of(row: AlpacaFeeActivity) -> Result<Fee, BrokerageError> {
    let bad = |what: &str| {
        BrokerageError::Provider(format!("fee activity {}: unreadable {what}", row.id))
    };
    let at_utc = match (&row.created_at, &row.date) {
        (Some(at), _) => at
            .parse::<jiff::Timestamp>()
            .map_err(|_| bad("created_at"))?
            .as_second(),
        (None, Some(date)) => date
            .parse::<jiff::civil::Date>()
            .ok()
            .and_then(|d| d.in_tz("America/New_York").ok())
            .ok_or_else(|| bad("date"))?
            .timestamp()
            .as_second(),
        (None, None) => return Err(bad("time")),
    };
    let in_usd = row.currency.as_deref().is_none_or(|c| c == "USD");
    let amount = match row.net_amount.as_deref() {
        Some(n) if in_usd => n
            .parse::<rust_decimal::Decimal>()
            .map_err(|_| bad("net_amount"))?,
        _ => rust_decimal::Decimal::ZERO,
    };
    Ok(Fee {
        kind: row.activity_sub_type.unwrap_or(row.activity_type),
        id: row.id,
        at_utc,
        symbol: row.symbol,
        amount,
        description: row.description,
    })
}

/// `/v3/clock` answers one row per market (docs.alpaca.markets/reference/clock-1);
/// the regular equity session is NYSE's, and `core` is its open phase.
const CLOCK_MARKET: &str = "NYSE";

fn venue_clock(resp: AlpacaClocks) -> Result<VenueClock, BrokerageError> {
    let c = resp
        .clocks
        .into_iter()
        .find(|c| c.market.acronym == CLOCK_MARKET)
        .ok_or_else(|| {
            BrokerageError::Provider(format!("GET /v3/clock answered no {CLOCK_MARKET} row"))
        })?;
    Ok(VenueClock {
        is_open: c.phase == "core",
        next_open: c.next_market_open,
        next_close: c.next_market_close,
        asof_utc: now_utc(),
    })
}

/// When the venue answered. Stamped here rather than by the caller: the round
/// trip is this function's, and a caller's clock is one of them older.
fn now_utc() -> i64 {
    taji_plugin::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place the login failed after its send may have reached the venue: it
    /// is `Ambiguous`, never `NotSent`.
    #[test]
    fn a_place_lost_in_the_send_is_ambiguous() {
        let lost = unplaced(Sent::Lost("connection closed".into()));
        assert!(matches!(lost, SubmitError::Ambiguous { .. }), "{lost:?}");
    }

    #[tokio::test]
    async fn warm_sends_only_the_clock_get() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let limits = Arc::new(RateLimits::new());
        AlpacaHttpClient::new(server.uri(), crate::test_login(), 5, limits.clone())
            .unwrap()
            .warm()
            .await;
        let sent: Vec<_> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect();
        assert_eq!(sent, ["GET /v2/clock"]);
        assert_eq!(limits.budget(Scope::Clock).spend().used, 1);
    }

    #[tokio::test]
    async fn place_does_not_follow_a_redirect() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", "/elsewhere"))
            .mount(&server)
            .await;
        let client = AlpacaHttpClient::new(
            server.uri(),
            crate::test_login(),
            5,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        let err = client
            .submit_order(&serde_json::json!({"symbol": "AAPL"}))
            .await
            .unwrap_err();
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert!(
            matches!(err, SubmitError::DefinitiveReject { status: 307, .. }),
            "{err}"
        );
    }

    #[test]
    fn transport_error_is_ambiguous() {
        let err = classify_submit_failure(Some("operation timed out"), None, "");
        assert!(matches!(err, SubmitError::Ambiguous { .. }), "{err}");
    }

    #[test]
    fn server_error_5xx_is_ambiguous() {
        for status in [500u16, 502, 503] {
            let err = classify_submit_failure(None, Some(status), "upstream error");
            assert!(
                matches!(err, SubmitError::Ambiguous { .. }),
                "status {status} must classify as Ambiguous, got {err}"
            );
        }
    }

    #[test]
    fn transient_429_too_many_requests_is_ambiguous() {
        // Whether a throttled order landed is unknown -> never a terminal reject.
        let body = r#"{"code":42910000,"message":"too many requests"}"#;
        let err = classify_submit_failure(None, Some(429), body);
        assert!(matches!(err, SubmitError::Ambiguous { .. }), "{err}");
    }

    #[test]
    fn transient_408_request_timeout_is_ambiguous() {
        let err = classify_submit_failure(None, Some(408), "request timeout");
        assert!(matches!(err, SubmitError::Ambiguous { .. }), "{err}");
    }

    #[test]
    fn is_recognized_reject_body_matches_known_wordings_and_flags_drift() {
        // Known duplicate wording -> recognized.
        assert!(is_recognized_reject_body(
            r#"{"code":40010001,"message":"client_order_id must be unique"}"#
        ));
        // Known definitive wordings -> recognized.
        assert!(is_recognized_reject_body(
            r#"{"code":40010001,"message":"qty must be > 0"}"#
        ));
        assert!(is_recognized_reject_body(
            r#"{"code":40310000,"message":"insufficient buying power"}"#
        ));
        // Unrecognized wording -> flagged as drift (false).
        assert!(!is_recognized_reject_body(
            r#"{"code":40010001,"message":"some brand new error"}"#
        ));
    }

    /// An option market order with no bid, measured on paper 2026-09-24.
    #[test]
    fn no_available_quote_is_a_recognized_definitive_reject() {
        let body = r#"{"code":40310000,"message":"order has been rejected due to no available quote for symbol. please reenter with a limit"}"#;
        assert!(is_recognized_reject_body(body));
        let err = classify_submit_failure(None, Some(403), body);
        assert!(
            matches!(err, SubmitError::DefinitiveReject { status: 403, .. }),
            "{err}"
        );
    }

    #[test]
    fn duplicate_matching_is_case_insensitive() {
        // Robust to a future Alpaca wording case change (current wording is lowercase).
        let body = r#"{"code":40010001,"message":"CLIENT_ORDER_ID Must Be Unique"}"#;
        let err = classify_submit_failure(None, Some(422), body);
        assert!(matches!(err, SubmitError::Duplicate { .. }), "{err}");
    }

    #[test]
    fn duplicate_coid_sequential_code_40010001_is_duplicate() {
        // Real captured Alpaca paper transcript: sequential duplicate submit.
        let body = r#"{"code":40010001,"message":"client_order_id must be unique"}"#;
        let err = classify_submit_failure(None, Some(422), body);
        assert!(matches!(err, SubmitError::Duplicate { .. }), "{err}");
    }

    #[test]
    fn duplicate_coid_race_code_42210000_is_duplicate() {
        // Real captured Alpaca paper transcript: near-simultaneous race duplicate.
        // Same MESSAGE, DIFFERENT code from the sequential case above -- proves
        // classification is on the message substring, not the code.
        let body = r#"{"code":42210000,"message":"client_order_id must be unique"}"#;
        let err = classify_submit_failure(None, Some(422), body);
        assert!(matches!(err, SubmitError::Duplicate { .. }), "{err}");
    }

    #[test]
    fn qty_must_be_positive_shares_code_40010001_with_duplicate_is_definitive_reject() {
        // Same `code` as the sequential-duplicate fixture above (40010001) but a
        // DIFFERENT message -- proves the code alone must NOT be used to classify.
        let body = r#"{"code":40010001,"message":"qty must be > 0"}"#;
        let err = classify_submit_failure(None, Some(422), body);
        match err {
            SubmitError::DefinitiveReject { status, .. } => assert_eq!(status, 422),
            other => panic!("expected DefinitiveReject, got {other}"),
        }
    }

    #[test]
    fn asset_not_found_code_42210000_is_definitive_reject_not_duplicate() {
        // Same `code` as the race-duplicate fixture above (42210000) but a DIFFERENT
        // message -- proves the code alone must NOT be used to classify.
        let body = r#"{"code":42210000,"message":"asset not found"}"#;
        let err = classify_submit_failure(None, Some(422), body);
        assert!(matches!(err, SubmitError::DefinitiveReject { .. }), "{err}");
    }

    #[test]
    fn insufficient_buying_power_403_is_definitive_reject() {
        let body = r#"{"code":40310000,"message":"insufficient buying power"}"#;
        let err = classify_submit_failure(None, Some(403), body);
        match err {
            SubmitError::DefinitiveReject { status, .. } => assert_eq!(status, 403),
            other => panic!("expected DefinitiveReject, got {other}"),
        }
    }

    #[test]
    fn not_found_404_is_definitive_reject() {
        let err = classify_submit_failure(None, Some(404), "not found");
        assert!(matches!(err, SubmitError::DefinitiveReject { .. }), "{err}");
    }

    #[test]
    fn display_includes_discriminating_info() {
        let dup = SubmitError::Duplicate {
            body: "client_order_id must be unique".into(),
        };
        assert!(dup.to_string().contains("client_order_id must be unique"));

        let def = SubmitError::DefinitiveReject {
            status: 422,
            body: "qty must be > 0".into(),
        };
        let s = def.to_string();
        assert!(s.contains("422"));
        assert!(s.contains("qty must be > 0"));

        let amb = SubmitError::Ambiguous {
            detail: "timeout".into(),
        };
        assert!(amb.to_string().contains("timeout"));
    }

    fn http_client(server: &wiremock::MockServer) -> AlpacaHttpClient {
        AlpacaHttpClient::new(
            server.uri(),
            crate::test_login(),
            5,
            Arc::new(RateLimits::new()),
        )
        .unwrap()
    }

    /// A body that does not match the DTO will not match on a retry: `Provider`
    /// after one request, not `Network` after six.
    #[tokio::test]
    async fn a_body_that_does_not_decode_is_provider_without_a_retry() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        Mock::given(matchers::path("/v2/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"not":"an array"}"#))
            .mount(&server)
            .await;
        let err = http_client(&server)
            .list_orders("all", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "{err:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// `GET /v2/orders` as Alpaca pages it: newest first, at most 500, `until`
    /// exclusive. Row `i` is order `o{i}` submitted at `at(i)`.
    struct OrdersVenue(Vec<(jiff::Timestamp, serde_json::Value)>);

    impl OrdersVenue {
        fn new(n: usize, at: impl Fn(usize) -> jiff::Timestamp) -> Self {
            Self(
                (0..n)
                    .map(|i| {
                        let t = at(i).to_string();
                        let row = serde_json::json!({
                            "id": format!("o{i}"), "client_order_id": format!("c{i}"),
                            "symbol": "AAPL", "filled_qty": "0", "side": "buy", "type": "market",
                            "time_in_force": "day", "status": "new",
                            "created_at": t, "submitted_at": t,
                        });
                        (at(i), row)
                    })
                    .collect(),
            )
        }

        async fn serve(self) -> wiremock::MockServer {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::path("/v2/orders"))
                .respond_with(self)
                .mount(&server)
                .await;
            server
        }
    }

    impl wiremock::Respond for OrdersVenue {
        fn respond(&self, req: &wiremock::Request) -> wiremock::ResponseTemplate {
            let until = req
                .url
                .query_pairs()
                .find(|(k, _)| k == "until")
                .map(|(_, v)| v.parse::<jiff::Timestamp>().unwrap());
            let page: Vec<_> = self
                .0
                .iter()
                .filter(|(t, _)| until.is_none_or(|u| *t < u))
                .take(500)
                .map(|(_, row)| row.clone())
                .collect();
            wiremock::ResponseTemplate::new(200).set_body_json(page)
        }
    }

    fn second(s: i64) -> jiff::Timestamp {
        jiff::Timestamp::from_second(1_767_312_000 - s).unwrap()
    }

    /// Past the page cap the read is an error, not the newest pages as the whole list.
    #[tokio::test]
    async fn list_orders_errors_at_its_page_cap() {
        let server = OrdersVenue::new(500 * MAX_ORDER_PAGES + 1, |i| second(i as i64))
            .serve()
            .await;
        let err = http_client(&server)
            .list_orders("all", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "{err:?}");
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            MAX_ORDER_PAGES
        );
    }

    /// `until` is exclusive, so an order sharing the oldest timestamp of a full
    /// page but cut from it is on the next page, not skipped.
    #[tokio::test]
    async fn list_orders_keeps_an_order_sharing_the_page_edges_timestamp() {
        let server = OrdersVenue::new(502, |i| second((i.min(499) + i / 501) as i64))
            .serve()
            .await;
        let got = http_client(&server)
            .list_orders("all", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        let mut ids: Vec<_> = got.iter().map(|o| o.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!((got.len(), ids.len()), (502, 502));
        assert!(ids.contains(&"o500"), "o500 shares o499's timestamp");
    }

    /// More than a page of orders under one timestamp cannot be paged past: a
    /// page that adds nothing new is an error at once, not 50 identical reads.
    #[tokio::test]
    async fn list_orders_refuses_a_full_page_that_adds_nothing() {
        let server = OrdersVenue::new(501, |_| second(0)).serve().await;
        let err = http_client(&server)
            .list_orders("all", jiff::Timestamp::UNIX_EPOCH)
            .await
            .map(|orders| orders.len())
            .unwrap_err();
        assert!(matches!(err, BrokerageError::Provider(_)), "{err:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    /// The trading host's 401 and a read's 403 refuse the key: `Auth`. A
    /// write's 403 stays the venue's refusal, as Alpaca answers 403 for
    /// trading refusals too.
    #[tokio::test]
    async fn the_trading_hosts_401_and_a_reads_403_are_auth() {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let server = MockServer::start().await;
        let unauthorized = ResponseTemplate::new(401)
            .set_body_string(r#"{"code":40110000,"message":"request is not authorized"}"#);
        let forbidden = ResponseTemplate::new(403).set_body_string(r#"{"message":"forbidden."}"#);
        Mock::given(matchers::path("/v2/account"))
            .respond_with(forbidden.clone())
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/positions"))
            .respond_with(unauthorized.clone())
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/orders:by_client_order_id"))
            .respond_with(forbidden)
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/orders/o1"))
            .respond_with(unauthorized.clone())
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/positions/C1/exercise"))
            .respond_with(unauthorized)
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/positions/C2/exercise"))
            .respond_with(ResponseTemplate::new(403).set_body_string(
                r#"{"code":40310000,"message":"no available position for the specified contract"}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(matchers::path("/v2/positions/C3/exercise"))
            .respond_with(ResponseTemplate::new(408))
            .mount(&server)
            .await;
        let http = http_client(&server);
        let replace = AlpacaReplaceRequest {
            client_order_id: "taji-r-o1".into(),
            limit_price: Some("100".into()),
            stop_price: None,
        };
        let errs = [
            http.get_account().await.map(drop),
            http.get_positions().await.map(drop),
            http.order_by_client_id("taji-1").await.map(drop),
            http.cancel_order("o1").await,
            http.replace_order("o1", &replace).await.map(drop),
            http.position_instruction("C1", "exercise").await,
        ];
        for err in errs {
            assert!(matches!(err, Err(BrokerageError::Auth(_))), "{err:?}");
        }
        let refused = http.position_instruction("C2", "exercise").await;
        assert!(
            matches!(refused, Err(BrokerageError::Refused { status: 403, .. })),
            "{refused:?}"
        );
        let unanswered = http.position_instruction("C3", "exercise").await;
        assert!(
            matches!(unanswered, Err(BrokerageError::Provider(_))),
            "{unanswered:?}"
        );
    }

    #[test]
    fn client_new_succeeds_with_valid_credentials() {
        let client = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            Arc::new(RateLimits::new()),
        )
        .unwrap();
        assert_eq!(client.base_url(), "https://paper-api.alpaca.markets");
    }
}
