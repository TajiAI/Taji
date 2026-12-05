//! The authenticated HTTP client: the only place a request leaves this crate.
//!
//! Centralised so that three things are impossible to forget rather than merely
//! easy to remember: the bearer token, the rate-limit accounting, and turning a
//! non-2xx body into an error that still carries the vendor's own explanation.
//!
//! That last one matters more than it looks. TradeStation's 400s are unusually
//! good -- *"a maximum of 57600 intraday bars is allowed"*, *"barsback and
//! firstdate should be mutually exclusive"* -- and each names its own fix.
//! Flattening them to a status code turns a self-explaining failure into a
//! debugging session.

use std::sync::Arc;
use std::time::Duration;

use crate::auth::TokenStore;
use crate::error::{Result, TsError};
use crate::ratelimit::RateLimits;
use reqwest::header::AUTHORIZATION;
use taji_plugin::vendor::brokerage::egress::SendError;
use taji_plugin::vendor::brokerage::queue::{Admitted, Kind};
use taji_plugin::vendor::brokerage::traits::Raw;

/// Which TradeStation host family a [`TsClient`] is scoped to.
///
/// Added for order execution. Every market-data `TsClient` (all market
/// data: bars, streams) is implicitly `Live` and stays that way --
/// [`TsClient::new`]/[`TsClient::with_http`] both default to `Env::Live`.
///
/// # Why this has to be stronger than "check one hardcoded host"
///
/// Swapping which constant `guard_v3` checks against, per-instance, would only
/// ever check ONE direction: a `Sim`-configured client would refuse live URLs (correct), but
/// nothing would stop a `Live`-configured client's `expected_base()` from
/// being pointed at `SIM_API_BASE` by a future refactor that reads the wrong
/// field. `Env` makes the two directions independently assertable: see
/// `a_sim_client_refuses_a_live_url` and `a_live_client_refuses_a_sim_url`
/// below, both of which exercise a real `TsClient` end to end rather than
/// trusting `expected_base()`'s internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Env {
    /// `crate::API_BASE` -- `https://api.tradestation.com`. Real money.
    Live,
    /// `crate::SIM_API_BASE` -- `https://sim-api.tradestation.com`. Paper.
    Sim,
}

impl Env {
    /// The host this `Env` resolves to, ignoring any test base.
    #[must_use]
    fn base(self) -> &'static str {
        match self {
            Env::Live => crate::API_BASE,
            Env::Sim => crate::SIM_API_BASE,
        }
    }
}

/// The only `POST`s outside `orderexecution`: reads the vendor spells as a
/// `POST`, matched as the exact URL.
pub const READ_POSTS: &[&str] = &["/v3/marketdata/options/riskreward"];

/// The only paths a write may target: orders, and a position group's edits.
const WRITE_PATHS: &[&str] = &["/v3/orderexecution/", "/v3/brokerage/positiongroups/groups"];

/// An authenticated v3 client.
pub struct TsClient {
    http: reqwest::Client,
    tokens: tokio::sync::Mutex<TokenStore>,
    limits: Arc<RateLimits>,
    /// The logical consumer this client speaks for, shown in its `Debug`.
    caller: String,
    /// Which host family this client is scoped to. Every guard in
    /// this module resolves against this, not a hardcoded constant.
    env: Env,
    /// Whether a transient 5xx is re-sent inside the client
    /// ([`Self::with_transient_retry`]) or handed straight to the caller.
    ///
    /// Off by default, and the default is the safe one: see that method's doc
    /// for why the execution path must NOT wait here.
    transient_retry: bool,
    /// Test override for the v3 base [`Self::expected_base`] checks against.
    /// `None` in every production client -- `expected_base` then enforces
    /// `self.env`'s host exactly; only [`Self::with_test_base`] sets it.
    ///
    /// Exists so the `get_with_auth_retry` wiremock tests below can point a
    /// real `TsClient` at a local mock server: `wiremock` (this crate's only
    /// mock-HTTP dev-dependency) does not terminate TLS, and every real
    /// TradeStation host is `https://`, so a mock server cannot be resolved to
    /// `crate::API_BASE` -- the base itself has to be swappable, not just
    /// re-resolved. See [`crate::auth::TokenStore::with_signin_base`] for the
    /// same problem on the refresh side.
    api_base_for_test: Option<String>,
    /// Test-only override for [`TRANSIENT_BACKOFF`]; always `None` in
    /// production. See [`Self::with_backoff_for_test`] for why it has to exist.
    #[cfg(test)]
    backoff_for_test: Option<Duration>,
}

impl std::fmt::Debug for TsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsClient")
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}

/// The process's one client with no total timeout, for reads and streams:
/// building one loads the keychain's roots, ~100 ms, which per call paced
/// quote-group reopens (2026-10-19). It follows no redirect: reqwest already
/// drops `Authorization` across hosts, but a redirected request is one the
/// egress host never saw.
#[must_use]
pub fn shared_http() -> reqwest::Client {
    fn build() -> reqwest::Client {
        taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
            .build()
            .expect("static client config")
    }
    // A connection's task lives on the runtime that opened it. The process has
    // one; each `#[tokio::test]` has its own, and wiremock hands a finished
    // test's port to the next, which would ride a connection mid-teardown.
    #[cfg(test)]
    {
        thread_local!(static HTTP: reqwest::Client = build());
        HTTP.with(Clone::clone)
    }
    #[cfg(not(test))]
    {
        static HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        HTTP.get_or_init(build).clone()
    }
}

/// Under the 115–120 s both TradeStation API hosts close an idle connection
/// after (`plugins/tradestation/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(90);

impl TsClient {
    /// On [`shared_http`].
    #[must_use]
    pub fn new(caller: impl Into<String>, tokens: TokenStore, limits: Arc<RateLimits>) -> Self {
        Self::with_http_and_env(caller, Env::Live, shared_http(), tokens, limits)
    }

    /// Build a client with a caller-supplied `reqwest::Client`, `Env::Live`.
    ///
    /// Streaming callers want their own: a read timeout that suits a
    /// request/response round trip is far too short for a stream that is
    /// legitimately quiet, and sharing one would make the stream time out on
    /// healthy silence. Was dead code in production (zero call sites
    /// tree-wide) until order execution, which is also why it kept the pre-`Env`
    /// four-argument shape rather than gaining an `env` parameter itself --
    /// [`Self::with_http_and_env`] is the `Env`-aware constructor order
    /// execution uses; this one is preserved unchanged for whichever
    /// market-data caller reaches for it first.
    #[must_use]
    pub fn with_http(
        caller: impl Into<String>,
        http: reqwest::Client,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
    ) -> Self {
        Self::with_http_and_env(caller, Env::Live, http, tokens, limits)
    }

    /// Build a client scoped to `env`, with a caller-supplied `reqwest::Client`.
    ///
    /// The order-execution constructor: each order broker passes its
    /// `taji_plugin::vendor::brokerage::http::order_client` here alongside `Env::Sim` or
    /// `Env::Live`. [`Self::new`] and [`Self::with_http`] are thin wrappers
    /// around this that both pin `Env::Live`.
    #[must_use]
    pub fn with_http_and_env(
        caller: impl Into<String>,
        env: Env,
        http: reqwest::Client,
        tokens: TokenStore,
        limits: Arc<RateLimits>,
    ) -> Self {
        Self {
            http,
            tokens: tokio::sync::Mutex::new(tokens),
            limits,
            caller: caller.into(),
            env,
            transient_retry: false,
            api_base_for_test: None,
            #[cfg(test)]
            backoff_for_test: None,
        }
    }

    /// The first transient backoff; doubled each round. [`TRANSIENT_BACKOFF`]
    /// in production, always — the override below exists only under `cfg(test)`.
    fn backoff_base(&self) -> Duration {
        #[cfg(test)]
        let base = self.backoff_for_test.unwrap_or(TRANSIENT_BACKOFF);
        #[cfg(not(test))]
        let base = TRANSIENT_BACKOFF;
        base
    }

    /// Shrink the backoff so a test can prove the send loop actually *waits*.
    ///
    /// Not a convenience. The wait is invisible to both clocks under
    /// `#[tokio::test(start_paused = true)]`: `tokio::time::Instant`
    /// auto-advances while the runtime is parked on the mock server's socket
    /// (measured — 266s of virtual "elapsed" across a single 504 with
    /// `sleep(wait)` deleted), and `std::time::Instant` sees ~0 whether the
    /// sleep is there or not, because a paused sleep returns immediately in real
    /// time. A retry test on a paused clock therefore cannot fail when the
    /// backoff is removed. With a millisecond base the tests run on the real clock
    /// and the wait becomes measurable.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_backoff_for_test(mut self, base: Duration) -> Self {
        self.backoff_for_test = Some(base);
        self
    }

    /// Re-send a request the vendor failed to answer, instead of handing the
    /// 5xx to the caller. **Bulk consumers only.**
    ///
    /// # Why this is opt-in rather than always on
    ///
    /// Retrying costs *time inside the client*, and the execution path cannot
    /// pay it. Every order-path read is a GET through
    /// [`Self::get_with_auth_retry`], and each runs under a total-operation
    /// budget: `READ_OP_BUDGET` is 25s and sized as "at most two GETs, so the
    /// 20s worst case plus a token mint"; `PLACE_PHASE_BUDGET` is 4s for a
    /// whole resolve. [`MAX_TRANSIENT_ATTEMPTS`] rounds at
    /// [`TRANSIENT_BACKOFF`] add up to 6s **per GET**, which overruns both.
    ///
    /// Turning a fast retryable error into a budget timeout is a strictly worse
    /// outcome there: a 503 already maps to `BrokerageError::Network` and enters
    /// the caller's own retry arm (the next refresh pass reads again), so the
    /// recovery exists. On `place_resolve` it is worse than slow — that read-back
    /// is the one mechanism that can identify a placement whose POST answer was
    /// lost, and spending its budget on sleep is how a live order becomes
    /// unresolvable.
    ///
    /// So this follows the same bulk/execution seam a bulk [`RateLimits`]
    /// draws (see [`Self::get_with_auth_retry`]'s "Budgets" section): a
    /// backfill opts into both, `TsFuturesBroker` opts into neither. Two knobs
    /// rather than one because they are separable — a bulk consumer may want to
    /// re-send without waiting on budgets — but they are set together in
    /// practice, and the rule for both is the same: **never hand either to an
    /// execution client.**
    #[must_use]
    pub fn with_transient_retry(mut self) -> Self {
        self.transient_retry = true;
        self
    }

    /// Point [`Self::expected_base`] at a local mock server instead of
    /// `self.env`'s real host. Test seam; see `api_base_for_test`'s field doc
    /// for why this exists. Public so the hub's tests can read through a local
    /// mock; no production caller sets it.
    #[must_use]
    pub fn with_test_base(mut self, base: impl Into<String>) -> Self {
        self.api_base_for_test = Some(base.into());
        self
    }

    #[must_use]
    pub fn limits(&self) -> &Arc<RateLimits> {
        &self.limits
    }

    #[must_use]
    pub fn caller(&self) -> &str {
        &self.caller
    }

    /// Whether this client re-sends a transient 5xx. Exposed so a bulk
    /// chokepoint can pin the property the way `RateLimits::waits` lets it pin
    /// waiting — and so an execution path can assert it is off.
    #[must_use]
    pub fn transient_retry(&self) -> bool {
        self.transient_retry
    }

    #[must_use]
    pub fn env(&self) -> Env {
        self.env
    }

    /// Build a `/v3` URL against this client's own `Env` (respecting the
    /// test base, when set) -- the order-execution analog of
    /// the crate-level [`crate::v3_url`] free function, which is hardcoded to
    /// `crate::API_BASE` and therefore wrong for a `Sim`-scoped client.
    ///
    /// `path` is given without a leading slash, matching [`crate::v3_url`]'s
    /// convention: `client.v3_url("orderexecution/orders")`.
    #[must_use]
    pub fn v3_url(&self, path: &str) -> String {
        format!(
            "{}/v3/{}",
            self.expected_base(),
            path.trim_start_matches('/')
        )
    }

    /// Open or hold this client's connection to its host: `GET
    /// /v3/brokerage/accounts`, on the accounts budget. A failure is logged
    /// at debug.
    pub async fn warm(&self) {
        let url = self.v3_url("brokerage/accounts");
        if let Err(e) = self.get_json(&url).await {
            log::debug!("tradestation: warm {url}: {e}");
        }
    }

    /// A current access token's count.
    pub async fn token(&self) -> Result<u64> {
        self.tokens.lock().await.token().await
    }

    /// Force a token renewal. The reconnect path calls this after a 401.
    pub async fn refresh_token(&self) -> Result<u64> {
        self.tokens.lock().await.refresh().await
    }

    /// Force a token renewal, but only if `rejected` is still the token in use.
    ///
    /// What the crate-private `get_with_auth_retry`'s 401 loop calls instead of
    /// [`Self::refresh_token`] -- see
    /// [`TokenStore::refresh_if_still`](crate::auth::TokenStore::refresh_if_still)
    /// for why comparing under the lock matters once more than one caller can
    /// hit a 401 on the same credential. `None`: the vendor re-issued `rejected`.
    pub async fn refresh_token_if_still(&self, rejected: u64) -> Result<Option<u64>> {
        self.tokens.lock().await.refresh_if_still(rejected).await
    }

    /// `rb` with the login's bearer, sent once through the login.
    async fn sent(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let (login, bearer) = {
            let tokens = self.tokens.lock().await;
            (tokens.login().clone(), tokens.bearer())
        };
        login
            .send(rb.header(AUTHORIZATION, bearer))
            .await
            .map_err(unsent)
    }

    /// GET a v3 URL (or an allow-listed v2 one, [`crate::v2`]) and decode JSON.
    ///
    /// Refuses any other URL locally rather than sending it: a source-scanning
    /// test cannot see a URL built at runtime from a string.
    ///
    /// A REST 401 is retried per the crate-private `get_with_auth_retry` rather
    /// than surfaced on the first response -- see that method's doc comment for
    /// why.
    pub async fn get_json(&self, url: &str) -> Result<serde_json::Value> {
        self.get_json_as(Kind::Read, url).await
    }

    /// [`Self::get_json`] admitted as `kind`. A read an order write makes (a
    /// cancel's lookup, a replace's read-back) is [`Kind::Write`]: charged
    /// into debt and refused only during a venue hold, so read budgets other
    /// reads spent cannot strand the write.
    pub async fn get_json_as(&self, kind: Kind, url: &str) -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&self.read(kind, url).await?)?)
    }

    /// [`Self::get_bytes`] as a one-call [`Raw`] of `format`. A test base
    /// re-roots a URL the builders spelled on the live host.
    ///
    /// # Errors
    /// As [`Self::get_bytes`].
    pub async fn get_raw(&self, format: &'static str, url: &str) -> Result<Raw> {
        let url = self.rooted(url);
        Ok(Raw {
            format,
            request: vec![crate::hist::request_entry(&url)],
            pages: vec![self.get_bytes(&url).await?],
        })
    }

    /// [`Self::get_json`]'s answer as the vendor sent it, undecoded.
    pub async fn get_bytes(&self, url: &str) -> Result<bytes::Bytes> {
        self.read(Kind::Read, url).await
    }

    async fn read(&self, kind: Kind, url: &str) -> Result<bytes::Bytes> {
        self.guard_v3(url)?;
        let (resp, status) = self.get_with_auth_retry(url, kind, false).await?;
        let body = resp.bytes().await?;
        if !(200..300).contains(&status) {
            return Err(TsError::Api {
                status,
                message: vendor_message(&String::from_utf8_lossy(&body)),
            });
        }
        Ok(body)
    }

    /// Open a streaming GET. Returns the response for the caller to read
    /// incrementally; framing is [`crate::stream::FrameReader`]'s job.
    ///
    /// Note what is deliberately absent: any check that the stream is *healthy*.
    /// A 200 here means the connection opened, not that data will follow. An
    /// **expired** token produces exactly that: HTTP 200, with the refusal
    /// arriving as the first frame (measured; see [`crate::auth`]'s module doc
    /// and [`TsError::StreamControl`]'s doc).
    /// That in-band failure is [`TsError::StreamControl`]'s problem, handled by
    /// [`crate::reconnect`], not this method's.
    ///
    /// What this method retries is a **true HTTP 401 status returned on the
    /// CONNECT itself** -- a different failure shape from the in-band one above.
    /// A **corrupted** (invalid-signature) access token
    /// sent to this same stream endpoint returns a genuine `401` at the
    /// transport level, no 200 and no in-band frame involved --
    /// captured live
    /// against `api.tradestation.com`. So: an *expired* token 401s in-band: a
    /// *corrupted/invalid* one 401s on CONNECT, and that second shape is what
    /// this helper -- the crate-private `get_with_auth_retry` -- recovers from.
    /// One live capture establishes the CONNECT-401 shape is real and
    /// reachable, not that it is the only shape an invalid token can produce.
    ///
    /// A capped stream (depth, option quotes and chains, orders, positions)
    /// holds one of its cap's opens in the response's extensions, so it is
    /// released when the response drops. A test base re-roots a URL the
    /// builders spelled on the live host.
    pub async fn get_stream(&self, url: &str) -> Result<reqwest::Response> {
        let url = &self.rooted(url);
        self.guard_v3(url)?;
        let opened = self
            .limits
            .cap_for(crate::ratelimit::op(false, url))
            .map(|cap| cap.open())
            .transpose()
            .map_err(|full| TsError::InvalidRequest(full.to_string()))?;
        let (mut resp, status) = self.get_with_auth_retry(url, Kind::Read, true).await?;
        if !(200..300).contains(&status) {
            let body = resp.text().await.unwrap_or_default();
            return Err(TsError::Api {
                status,
                message: vendor_message(&body),
            });
        }
        if let Some(opened) = opened {
            resp.extensions_mut().insert(Arc::new(opened));
        }
        Ok(resp)
    }

    /// Send an authenticated GET, refreshing and re-sending on a REST 401 and
    /// backing off and re-sending on a transient 5xx.
    ///
    /// # Why a 5xx is retried, and why only on this path
    ///
    /// A `500`/`502`/`503`/`504` is the vendor failing to *answer*, not
    /// answering no ([`is_transient`]). Measured on a futures daily backfill: of
    /// ~185 contracts, 8 failed on a transient 5xx (seven `504 Gateway Timeout`,
    /// one `500`), and a re-run fetched all eight from the identical contract
    /// set. The failures were transient, so absorbing them is the right
    /// behaviour.
    ///
    /// The license to re-send is that this helper is GET-only — see the `POST`
    /// section below.
    /// A `GET` is idempotent, so a re-send either fills the gap or fails again;
    /// it cannot double anything. `post_json`/`delete_json` do not route through
    /// here and must never start.
    ///
    /// [`MAX_TRANSIENT_ATTEMPTS`] bounds the rounds and [`TRANSIENT_BACKOFF`]
    /// spaces them, both counted independently of the auth budget below.
    ///
    /// # Why a REST 401 needs its own recovery, on top of the proactive margin
    ///
    /// [`TokenStore::token`](crate::auth::TokenStore::token) already renews inside
    /// [`REFRESH_MARGIN`](crate::auth::REFRESH_MARGIN) of expiry, which covers a
    /// token that is *about* to lapse. It does not cover a token the local clock
    /// still believes in but the server has already rejected -- clock skew, a
    /// server-side revocation, a suspended host. The 401 is the only signal of
    /// that, so it has to be handled after the fact rather than avoided.
    ///
    /// # The cap
    ///
    /// The request is sent **at most 3 times for auth reasons**: the original
    /// send, plus up to 2 refresh-and-retry rounds. [`retry_verdict`] is where
    /// that number is pinned and unit-tested; read it as "the request leaves this
    /// process 3 times *because of a 401*, never a 4th" -- the 4th outcome, if
    /// attempt 3 also comes back 401, is
    /// [`TsError::Auth`] returned directly, with no further send. `TsError::Auth`
    /// is deliberately used rather than `TsError::Api { status: 401, .. }`: per
    /// [`TsError::is_recoverable`](crate::error::TsError::is_recoverable) it is
    /// already non-recoverable, and it points at the credential rather
    /// than reading like a transient vendor error.
    ///
    /// If refresh itself fails, that error is returned immediately, no further
    /// attempts burned retrying an endpoint that is actively refusing. If the
    /// refresh hands back the identical token that was just rejected (see
    /// [`TokenStore::refresh_if_still`](crate::auth::TokenStore::refresh_if_still):
    /// its count stands), the vendor still vouches for the credential and refused the request
    /// itself -- seen on the market-depth stream, whose token served the
    /// option-chain stream the same minute. That returns
    /// [`TsError::Api`] with status 401 and the vendor's `Error`/`Message`,
    /// never resending the token.
    ///
    /// # Compare-and-refresh, not unconditional refresh
    ///
    /// Each `RefreshAndRetry` round calls
    /// [`Self::refresh_token_if_still`], not the unconditional
    /// [`Self::refresh_token`]: it passes the token that just 401'd so a
    /// concurrent caller's already-completed refresh is reused instead of
    /// triggering a second one. See `refresh_if_still`'s doc for the full
    /// reasoning, including the (deliberately unresolved) question of whether
    /// TradeStation invalidates a prior access token when a new one is minted.
    ///
    /// # `POST` must never call this
    ///
    /// This helper is GET-only and must stay that way: retrying a `POST` blind, without an
    /// idempotency key the vendor dedupes on, does not retry the first order, it places a
    /// **second** one, and TradeStation v3's order endpoints honour no client-order-id
    /// (see [`Self::post_json`]). `post_json` calls the vendor exactly once per logical call
    /// and returns `TsError::Api`/`TsError::Auth` straight from that response, never through
    /// this retry loop.
    ///
    /// # Budgets
    ///
    /// Every attempt is a real request against the sign-in's budgets, so each
    /// passes [`Self::admit`] and folds its reply in ([`RateLimits::reply`]):
    /// an auth or transient retry re-admits. A refusal answers
    /// [`TsError::RateLimited`] at once; only a bulk set
    /// ([`RateLimits::bulk`]) waits for the release, so never hand one to an
    /// execution client.
    async fn get_with_auth_retry(
        &self,
        url: &str,
        kind: Kind,
        as_stream: bool,
    ) -> Result<(reqwest::Response, u16)> {
        let op = crate::ratelimit::op(false, url);
        let mut token = self.token().await?;
        let mut auth_attempt: u32 = 1;
        let mut transient_attempt: u32 = 1;
        loop {
            let admitted = self.admit(kind, op, url).await?;
            let mut req = self.http.get(url);
            if as_stream {
                let accept = if url.contains("/v3/brokerage/stream/") {
                    crate::BROKERAGE_STREAM_CONTENT_TYPE
                } else {
                    crate::STREAM_CONTENT_TYPE
                };
                req = req.header(reqwest::header::ACCEPT, accept);
            }
            let resp = self.sent(req).await?;
            let status = resp.status().as_u16();
            self.reply(op, admitted, status, resp.headers())?;

            match retry_verdict(
                status,
                auth_attempt,
                self.backoff_base(),
                if self.transient_retry {
                    transient_attempt
                } else {
                    // Spend the budget before the first send rather than
                    // branching on the flag at the match arm: an exhausted
                    // budget already means Accept, so an execution client gets
                    // no transient retry through the same code path the bulk
                    // client uses, not a parallel one.
                    MAX_TRANSIENT_ATTEMPTS
                },
            ) {
                RetryVerdict::Accept => return Ok((resp, status)),
                RetryVerdict::RefreshAndRetry => {
                    // Read before the refresh: if the vendor re-issues the same
                    // token, this body is the only statement of what it refused.
                    let body = resp.text().await.unwrap_or_default();
                    let Some(fresh) = self.refresh_token_if_still(token).await? else {
                        return Err(TsError::Api {
                            status,
                            message: format!(
                                "{} (refused this request; the refresh re-issued the same \
                                 token, so the credential is good)",
                                refusal(&body)
                            ),
                        });
                    };
                    token = fresh;
                    auth_attempt += 1;
                }
                RetryVerdict::BackoffAndRetry(wait) => {
                    // Logged at `debug` rather than `warn`: a retried 504 that
                    // then succeeds is a non-event. What warrants a warning is
                    // exhaustion, and that surfaces at the
                    // call site as the `TsError::Api` this degrades to.
                    log::debug!(
                        "tradestation {status}: did not answer, re-sending in {}s (round {} of {})",
                        wait.as_secs(),
                        transient_attempt,
                        MAX_TRANSIENT_ATTEMPTS - 1
                    );
                    tokio::time::sleep(wait).await;
                    transient_attempt += 1;
                }
                RetryVerdict::GiveUp => {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(TsError::Auth(format!(
                        "tradestation rejected the access token after {auth_attempt} attempts: {}",
                        vendor_message(&body)
                    )));
                }
            }
        }
    }

    /// Admit one attempt of `op`: its budget, the bar credits a minute bar
    /// request costs, and a bulk set's ceiling. Answers a refusal at once,
    /// except on a bulk set, whose client waits for the release.
    async fn admit(&self, kind: Kind, op: &'static str, url: &str) -> Result<Admitted> {
        let credits = match op {
            "barcharts" | "stream-barcharts" => crate::bars::credits(url),
            _ => 0,
        };
        loop {
            match self.limits.admit(kind, self.env, op, credits) {
                Ok(admitted) => return Ok(admitted),
                Err(held) if self.limits.waits() => tokio::time::sleep_until(held.until).await,
                Err(held) => return Err(held.into()),
            }
        }
    }

    /// Fold a reply into the budgets; a 429 naming its resource is the
    /// caller's `RateLimited` (a place's is its `Api`, [`Self::post_json`]), a
    /// bare one its `Api`; neither is resent here.
    fn reply(
        &self,
        op: &'static str,
        admitted: Admitted,
        status: u16,
        headers: &reqwest::header::HeaderMap,
    ) -> Result<()> {
        admitted.settle(!(200..300).contains(&status));
        match self.limits.reply(self.env, op, status, headers) {
            Some(held) => Err(held.into()),
            None => Ok(()),
        }
    }

    /// The host this client's guards check requests against: `self.env`'s
    /// real host in production, or `api_base_for_test`'s override when one has
    /// been set (the wiremock seam -- see that field's doc). Single source of truth for [`Self::guard_v3`],
    /// [`Self::guard_v3_write`], and [`Self::v3_url`], so the three can never
    /// drift apart on which host is "expected."
    /// `url` under a test base where one is set, else as spelled.
    fn rooted(&self, url: &str) -> String {
        match &self.api_base_for_test {
            Some(base) => url.replacen(crate::API_BASE, base, 1),
            None => url.to_string(),
        }
    }

    fn expected_base(&self) -> &str {
        if let Some(base) = self.api_base_for_test.as_deref() {
            return base;
        }
        self.env.base()
    }

    fn guard_v3(&self, url: &str) -> Result<()> {
        // Production behaviour is exactly the pre-existing check, now resolved
        // through `self.env` rather than hardcoded to `crate::API_BASE`: it
        // branches away from `expected_base()` only for a client given
        // `with_test_base`, which no production caller does. See
        // `api_base_for_test`'s field doc.
        let base = self.expected_base();
        let sent = as_sent(url)?;
        let allowed = |u: &str| {
            let under = |prefix: &str| u.starts_with(&format!("{base}{prefix}"));
            under("/v3/") || crate::v2::V2_PREFIXES.iter().any(|p| under(p))
        };
        if !allowed(url) || !allowed(&sent) {
            return Err(TsError::InvalidRequest(format!(
                "refusing a request that is not a {base}/v3/ URL or an allow-listed v2 one: {url}"
            )));
        }
        Ok(())
    }

    /// The host this client's URLs must start with, so a caller builds the URL
    /// the guards admit (the v2 builders take it).
    #[must_use]
    pub fn base(&self) -> &str {
        self.expected_base()
    }

    /// The write-side guard: confines every `POST`/`PUT`/`DELETE` this
    /// client ever sends to `{base}/v3/orderexecution/*` or the position-group
    /// edits under `{base}/v3/brokerage/positiongroups/groups`. A read method
    /// (`get_json`/`get_stream`) is structurally incapable of writing at all
    /// (`auth_retry_is_get_only.rs` pins that), and this is the mirror
    /// restriction for the write side -- `post_json`/`delete_json` cannot
    /// reach a market-data path (`/v3/marketdata/...`) or the read-side
    /// brokerage paths (`/v3/brokerage/...`) even by a call-site typo.
    fn guard_v3_write(&self, url: &str) -> Result<()> {
        let base = self.expected_base();
        let sent = as_sent(url)?;
        let admitted = |u: &str| {
            WRITE_PATHS
                .iter()
                .any(|p| u.starts_with(&format!("{base}{p}")))
        };
        if !admitted(url) || !admitted(&sent) {
            return Err(TsError::InvalidRequest(format!(
                "refusing a WRITE that is not under {base}{WRITE_PATHS:?}: {url} -- every write \
                 this client sends is confined to the order-execution and position-group families"
            )));
        }
        Ok(())
    }

    /// `POST` a v3 order-execution URL and decode the JSON body, **exactly
    /// once, no retry, ever** -- see `Self::get_with_auth_retry`'s (private)
    /// "POST must never call this" section for the reasoning this method
    /// exists to honor: TradeStation has no confirmed client-order-id /
    /// dedupe-key field (measured: 5 candidate fields tested, none honoured,
    /// none echoed, and two identical bodies mint two distinct
    /// `OrderConfirmID`s), so re-sending an unacknowledged
    /// POST places a **second** order rather than retrying the first.
    ///
    /// Unlike `Self::get_with_auth_retry`, a 401 here is NOT retried --
    /// there is no safe way to re-send a write. [`Self::token`] still
    /// refreshes proactively (within [`crate::auth::REFRESH_MARGIN`] of
    /// expiry on the monotonic or the wall clock, so a sleep counts against
    /// a token's life) before this method's one send, so the common case (a token
    /// that is merely old) never reaches a 401 at all; a token the vendor has
    /// already revoked out from under the proactive margin surfaces as
    /// [`TsError::Api`] with `status: 401` on this single attempt, same as
    /// any other non-2xx.
    ///
    /// **What bounds this call, and what does not.** The caller-supplied
    /// `reqwest::Client` bounds the SEND (`TsFuturesBroker`'s carries
    /// `ORDER_CLIENT_TIMEOUT`). It does NOT bound the `self.token()` await one
    /// line below, which on a refresh POSTs on [`crate::auth::TokenStore`]'s
    /// own caller-supplied client (`auth.rs:159`) -- a different client this
    /// method never sees. Order-execution callers therefore wrap the whole
    /// operation in a budget of their own; see
    /// [`crate::futures_broker::PLACE_PHASE_BUDGET`] (the placement attempt
    /// this method is part of; confirming what it accomplished has a second
    /// of its own).
    ///
    /// A non-2xx status maps straight to [`TsError::Api`] with the vendor's
    /// own `{"Error", "Message"}` body decoded via `vendor_message` --
    /// measured to be the malformed-WRITE rejection shape on 12/12
    /// deliberately-invalid cases. A 2xx body is returned whole: a refusal
    /// inside one is the caller's to read (`crate::orders::placement_members`).
    pub async fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        self.guard_v3_write(url)?;
        let op = crate::ratelimit::op(true, url);
        self.token().await?;
        let admitted = self.admit(Kind::Write, op, url).await?;
        let resp = self.sent(self.http.post(url).json(body)).await?;
        let status = resp.status().as_u16();
        let held = self.reply(op, admitted, status, resp.headers());
        // A place's 429, its resource named or not, does not say the order
        // did not land: the budget is held, and the status answers as `Api`.
        let placing = url.ends_with("/orders") || url.ends_with("/ordergroups");
        if !placing {
            held?;
        }
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(TsError::Api {
                status,
                message: vendor_message(&text),
            });
        }
        Ok(serde_json::from_str(&text)?)
    }

    /// The one read that is a `POST` (`riskreward`): the exact-URL
    /// [`READ_POSTS`] guard, one send, no 401 retry, non-2xx an `Api` error.
    /// Never called from a place path.
    pub async fn post_read_json(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        self.guard_v3_read_post(url)?;
        let op = crate::ratelimit::op(true, url);
        self.token().await?;
        let admitted = self.admit(Kind::Read, op, url).await?;
        let resp = self.sent(self.http.post(url).json(body)).await?;
        let status = resp.status().as_u16();
        self.reply(op, admitted, status, resp.headers())?;
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(TsError::Api {
                status,
                message: vendor_message(&text),
            });
        }
        Ok(serde_json::from_str(&text)?)
    }

    fn guard_v3_read_post(&self, url: &str) -> Result<()> {
        let base = self.expected_base();
        let sent = as_sent(url)?;
        if !READ_POSTS
            .iter()
            .any(|p| url == format!("{base}{p}") && sent == format!("{base}{p}"))
        {
            return Err(TsError::InvalidRequest(format!(
                "refusing a read POST that is not one of {READ_POSTS:?} on {base}: {url}"
            )));
        }
        Ok(())
    }

    /// `DELETE` a v3 order-execution URL, single-shot, same no-retry contract
    /// as [`Self::post_json`] and for the identical reason (a cancel re-sent
    /// after an unacknowledged first attempt is not obviously safe to retry
    /// either -- the vendor's cancel semantics on a re-send are as
    /// undocumented as its placement dedupe is).
    pub async fn delete_json(&self, url: &str) -> Result<serde_json::Value> {
        self.delete(url, None).await
    }

    /// [`Self::delete_json`] with a JSON body: a position group's delete names its `GroupID` there.
    pub async fn delete_json_body(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        self.delete(url, Some(body)).await
    }

    async fn delete(
        &self,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value> {
        self.guard_v3_write(url)?;
        let op = crate::ratelimit::op(true, url);
        self.token().await?;
        let admitted = self.admit(Kind::Write, op, url).await?;
        let request = self.http.delete(url);
        let resp = self
            .sent(match body {
                Some(body) => request.json(body),
                None => request,
            })
            .await?;
        let status = resp.status().as_u16();
        self.reply(op, admitted, status, resp.headers())?;
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(TsError::Api {
                status,
                message: vendor_message(&text),
            });
        }
        Ok(serde_json::from_str(&text)?)
    }

    /// `PUT` a v3 order-execution URL and decode the JSON body, **exactly
    /// once, no retry, ever** -- the IDENTICAL contract as [`Self::post_json`],
    /// for the identical reason.
    ///
    /// `ReplaceOrder` (`PUT /v3/orderexecution/orders/{id}`) is measured to
    /// preserve the target `OrderID`
    /// (a 4-leg spread re-priced in place, on the brokerage stream) -- but preserving the id on
    /// SUCCESS says nothing about what a RE-SENT `PUT` does if the first
    /// one's response is lost. TradeStation's replace semantics on a resend
    /// are exactly as unmeasured as its cancel semantics on a resend
    /// ([`Self::delete_json`]'s own doc says so for `DELETE`, and no probe
    /// has exercised a repeated `PUT` either); the measured response also
    /// carries no `OrderConfirmID`-shaped field, so the dedupe key that makes
    /// [`crate::futures_broker::TsFuturesBroker::place_submit`] /
    /// [`crate::options_broker::TsOptionsBroker::place_submit`]'s retry safe
    /// has no analog to lean on here either. This method therefore inherits
    /// `post_json`'s prohibition rather than re-deriving a weaker one: it is
    /// never called from inside [`Self::get_with_auth_retry`], never retried
    /// on a transport failure, never retried on a 401 -- one send, whatever
    /// it returns. **The `place_submit` layer's retry of a `POST` is safe ONLY because
    /// `OrderConfirmID` makes a re-POST refusable, and lives entirely in
    /// [`crate::futures_broker`]/[`crate::options_broker`], never inside this
    /// method or [`Self::post_json`] itself.**
    ///
    /// Same guard, same body-decode shape, same non-2xx mapping as
    /// [`Self::post_json`]/[`Self::delete_json`] -- reusing
    /// [`Self::guard_v3_write`] is correct because `ReplaceOrder`'s path
    /// (`orderexecution/orders/{id}`) is under the same `/v3/orderexecution/`
    /// prefix every other write this crate makes already is confined to.
    pub async fn put_json(&self, url: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
        self.guard_v3_write(url)?;
        let op = crate::ratelimit::op(true, url);
        self.token().await?;
        let admitted = self.admit(Kind::Write, op, url).await?;
        let resp = self.sent(self.http.put(url).json(body)).await?;
        let status = resp.status().as_u16();
        self.reply(op, admitted, status, resp.headers())?;
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(TsError::Api {
                status,
                message: vendor_message(&text),
            });
        }
        Ok(serde_json::from_str(&text)?)
    }
}

/// How many times a single logical GET is allowed to leave the process *because
/// the vendor rejected the credential*.
///
/// 1 original send + 2 refresh-and-retry rounds. See
/// [`TsClient::get_with_auth_retry`] for the reasoning; this constant is the one
/// place the number is spelled out, and [`retry_verdict`]'s tests pin it.
const MAX_AUTH_ATTEMPTS: u32 = 3;

/// How many times a single logical GET is allowed to leave the process *because
/// the vendor failed to answer it*.
///
/// Counted separately from [`MAX_AUTH_ATTEMPTS`] because the two failures are
/// independent: a 401 says the credential is stale, a 504 says the origin was
/// slow, and burning the auth budget on gateway timeouts would leave a genuinely
/// expired token with no rounds left to recover in. A pathological request that
/// alternates both is bounded by the sum, and every send — retries included —
/// passes through [`RateLimits::admit`], so none of them escape the budget.
const MAX_TRANSIENT_ATTEMPTS: u32 = 3;

/// Wait before the first transient re-send; doubled for each round after.
///
/// Sized on the measured shape of the failure rather than a convention: contracts
/// that 504'd on a backfill, re-requested, typically answered in 0.1–0.6s, with one
/// **10.0s outlier on a request that had just answered in 0.2s**. The origin is not
/// down, its latency has a long tail, and a 504 is that tail crossing the gateway's
/// deadline. Two seconds is enough for the tail to pass; the doubling covers a real
/// but brief origin stall rather than one slow query.
///
/// Deliberately un-jittered. Jitter exists to decorrelate a *fleet* retrying in
/// lockstep; this is one sequential backfill process, so there is no herd to
/// spread and determinism buys testability instead.
const TRANSIENT_BACKOFF: Duration = Duration::from_secs(2);

/// Statuses that mean "the vendor did not answer", as opposed to "the vendor
/// answered no".
///
/// All four are origin/gateway failures that say nothing about the request, so
/// re-sending it is meaningful — and every one of them arrives on a **GET**,
/// which is idempotent by contract. That idempotency is the whole license to
/// retry, and it is why this list must never be consulted from `post_json` or
/// `delete_json`: re-sending an order that may have been accepted places a
/// second one. Those methods are structurally excluded — they do not route
/// through [`TsClient::get_with_auth_retry`] — and must stay that way.
///
/// A `429` is deliberately **not** here. It is the vendor answering, precisely,
/// that we sent too much; the fix is the pacer in [`crate::ratelimit`], and
/// retrying into a throttle is what earns the next one. `400`/`404` are likewise
/// answers — a malformed request and an empty range respectively — and repeat
/// identically however many times they are sent.
///
/// # Deliberately narrower than [`TsError::is_recoverable`]
///
/// That predicate answers `status >= 500 || status == 429` and is about what a
/// *caller* may sensibly re-attempt later. This one decides what this client
/// re-sends *inside a single logical GET*, and diverges twice on purpose: `501`
/// is a permanent "not implemented" no amount of re-sending fixes, and `429` is
/// excluded for the reason above. Both are right for their own question — this
/// is not a duplication waiting to be unified.
fn is_transient(status: u16) -> bool {
    matches!(status, 500 | 502 | 503 | 504)
}

/// What to do with a GET response, as a function of its status and how many times
/// the request has already been sent for each reason. Pure and network-free by
/// construction, so both caps can be pinned by exhaustive unit test instead of by
/// reasoning about a live 401 or a live gateway timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetryVerdict {
    /// Hand the response back as-is, success or vendor error alike. Also where a
    /// transient status lands once its rounds are spent: the caller turns it
    /// into the same [`TsError::Api`] it would have produced with no retry at
    /// all, so exhausting the budget degrades to the old behaviour rather than
    /// to a new error shape.
    Accept,
    /// A 401 with auth attempts remaining: force a token refresh and send again.
    RefreshAndRetry,
    /// A transient 5xx with transient attempts remaining: wait, then send the
    /// identical request again — no refresh, the credential was never in doubt.
    BackoffAndRetry(Duration),
    /// A 401 with the auth cap exhausted: stop. The caller turns this into
    /// [`TsError::Auth`].
    GiveUp,
}

/// `auth_attempt` and `transient_attempt` are each the 1-based count of sends
/// already made *for that reason*, including the one that produced `status`.
///
/// `backoff` is the first wait, doubled per round — [`TRANSIENT_BACKOFF`] in
/// production, threaded through as a parameter only so a test can shrink it.
fn retry_verdict(
    status: u16,
    auth_attempt: u32,
    backoff: Duration,
    transient_attempt: u32,
) -> RetryVerdict {
    if is_transient(status) {
        return if transient_attempt < MAX_TRANSIENT_ATTEMPTS {
            // Doubling, capped by the attempt cap rather than by a max delay:
            // with MAX_TRANSIENT_ATTEMPTS at 3 the longest a single request can
            // spend waiting is TRANSIENT_BACKOFF * 3. `saturating_mul` guards
            // the Duration, but it is NOT what makes a raised cap safe — the
            // `1 <<` shift is a u32 and overflows first (debug panic, masked
            // shift in release). Unreachable at 3; past 32 this needs a
            // different expression, not just a bigger constant.
            RetryVerdict::BackoffAndRetry(backoff.saturating_mul(1 << (transient_attempt - 1)))
        } else {
            RetryVerdict::Accept
        };
    }
    if status != 401 {
        return RetryVerdict::Accept;
    }
    if auth_attempt < MAX_AUTH_ATTEMPTS {
        RetryVerdict::RefreshAndRetry
    } else {
        RetryVerdict::GiveUp
    }
}

/// The URL as reqwest sends it: dot segments, spelled or `%2e`-escaped, are
/// resolved on parse, so a guard reading only the built string could be traversed
/// out of its prefix.
fn as_sent(url: &str) -> Result<String> {
    reqwest::Url::parse(url)
        .map(String::from)
        .map_err(|e| TsError::InvalidRequest(format!("refusing an unparseable URL {url}: {e}")))
}

/// A 401 body's `Error` and `Message`, trimmed and joined, else [`vendor_message`].
fn refusal(body: &str) -> String {
    let v = serde_json::from_str::<serde_json::Value>(body).ok();
    let field = |k| {
        v.as_ref()
            .and_then(|v| v.get(k)?.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    match (field("Error"), field("Message")) {
        (Some(e), Some(m)) => format!("{e}: {m}"),
        (Some(s), None) | (None, Some(s)) => s.to_owned(),
        (None, None) => vendor_message(body).trim().to_owned(),
    }
}

/// A login's send error as this crate's: only its named refusal is unsent,
/// the class `guard_v3_write` answers before a send; any other may follow
/// bytes that left.
fn unsent(e: SendError) -> TsError {
    match e {
        e @ SendError::Refused(_) => TsError::InvalidRequest(e.to_string()),
        SendError::Wire(e) => TsError::Transport(e),
        other => TsError::Lost(other.to_string()),
    }
}

/// Pull the vendor's own message out of an error body, falling back to the body.
fn vendor_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("Message")
                .or_else(|| v.get("Error"))
                .and_then(|m| m.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| body.chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::TokenStore;

    fn client() -> TsClient {
        let mut ts = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        ts.seed_for_test(std::time::Duration::from_secs(1200));
        TsClient::new("test", ts, Arc::new(RateLimits::new()))
    }

    /// A local server answering 200 forever, and how many connections it took.
    fn counted_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = accepted.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                counted.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    while matches!(stream.read(&mut buf), Ok(n) if n > 0) {
                        let ok = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
                        if stream.write_all(ok).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (url, accepted)
    }

    /// Two `new` clients share one pool: the second's request rides the
    /// first's connection.
    #[tokio::test]
    async fn new_clients_share_one_http_pool() {
        use std::sync::atomic::Ordering;
        let (url, accepted) = counted_server();
        for _ in 0..2 {
            let resp = client().http.get(&url).send().await.unwrap();
            resp.bytes().await.unwrap();
            // The pool takes the connection back on its own task.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    }

    /// A test's connection, whose task its runtime owns, is never another
    /// test's: `runtime dropped the dispatch task` was a test reusing one from
    /// a runtime that was being torn down.
    #[test]
    fn a_test_thread_never_rides_another_threads_connection() {
        use std::sync::atomic::Ordering;
        let (url, accepted) = counted_server();
        let held = std::thread::spawn({
            let url = url.clone();
            move || {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                runtime.block_on(async {
                    let resp = client().http.get(&url).send().await.unwrap();
                    resp.bytes().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(50)).await;
                });
                runtime
            }
        })
        .join()
        .unwrap();
        std::thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let resp = client().http.get(&url).send().await.unwrap();
                resp.bytes().await.unwrap();
            });
        })
        .join()
        .unwrap();
        drop(held);
        assert_eq!(accepted.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_non_v3_url_is_refused_before_it_is_sent() {
        let c = client();
        // The URL is bound to a name so the marker below stays on the line
        // immediately above it: the scanner requires adjacency, and rustfmt is
        // free to split a long method chain, which silently unmarks it.
        // no-v2-scan-exempt: negative control -- this URL exists to be REFUSED.
        let v2 = "https://api.tradestation.com/v2/data/quote/NQU26";
        let e = c.get_json(v2).await.unwrap_err();
        assert!(matches!(e, TsError::InvalidRequest(_)));
        // The runtime guard and the source-scanning test cover different holes:
        // one catches a literal in the tree, the other a URL assembled at runtime.
        assert!(format!("{e}").contains("/v3/"));
        let quotes = v2.replace("quote/NQU26", "quotes/AAPL");
        assert!(matches!(
            c.get_json(&quotes).await.unwrap_err(),
            TsError::InvalidRequest(_)
        ));
    }

    /// The read-POST guard admits the one exact URL and nothing beside it.
    #[tokio::test]
    async fn a_read_post_goes_to_riskreward_alone() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(READ_POSTS[0]))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": 1})))
            .mount(&server)
            .await;
        let c = client().with_test_base(server.uri());
        let base = c.base().to_string();
        let body = serde_json::json!({});
        assert_eq!(
            c.post_read_json(&format!("{base}{}", READ_POSTS[0]), &body)
                .await
                .unwrap(),
            serde_json::json!({"ok": 1})
        );
        for refused in [
            format!("{base}{}2", READ_POSTS[0]),
            format!("{base}/v3/orderexecution/orders"),
            crate::v2::suggest_url(&base, "APP", None, None),
        ] {
            assert!(
                matches!(
                    c.post_read_json(&refused, &body).await,
                    Err(TsError::InvalidRequest(_))
                ),
                "{refused}"
            );
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// An allow-listed v2 path is admitted and read like any v3 GET.
    #[tokio::test]
    async fn the_suggest_url_is_admitted() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{}APP", crate::v2::V2_PREFIXES[1])))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([{"Name": "AAPL"}])),
            )
            .mount(&server)
            .await;
        let c = client().with_test_base(server.uri());
        let url = crate::v2::suggest_url(c.base(), "APP", Some(25), Some("Category eq 'Stock'"));
        assert_eq!(
            c.get_json(&url).await.unwrap(),
            serde_json::json!([{"Name": "AAPL"}])
        );
    }

    /// The tick-bar stream is admitted under its prefix; a v2 quote beside it
    /// is not.
    #[tokio::test]
    async fn the_tickbars_url_is_admitted_and_a_v2_quote_is_not() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{}AAPL/1/1", crate::v2::V2_PREFIXES[2])))
            .respond_with(ResponseTemplate::new(200).set_body_string("{\"Heartbeat\":1}\n"))
            .mount(&server)
            .await;
        let c = client().with_test_base(server.uri());
        let url = crate::v2::tickbars_url(c.base(), "AAPL");
        assert_eq!(c.get_stream(&url).await.unwrap().status(), 200);
        let quote = url.replace("stream/tickbars/AAPL/1/1", "data/quote/AAPL");
        assert!(matches!(
            c.get_stream(&quote).await.unwrap_err(),
            TsError::InvalidRequest(_)
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// The guards read the URL as reqwest sends it: a dot segment, spelled or
    /// escaped, that normalizes out of an allowed prefix is refused unsent.
    #[tokio::test]
    async fn a_dot_segment_cannot_leave_an_allowed_prefix() {
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        let c = client().with_test_base(server.uri());
        let base = c.base().to_string();
        let mut admitted = Vec::new();
        for url in [
            crate::v2::suggest_url(&base, "..", None, None),
            format!("{base}{}%2e%2e", crate::v2::V2_PREFIXES[1]),
            format!(
                "{base}/v3/..{}",
                crate::v2::V2_PREFIXES[0].replace("symbols/search/", "quotes/AAPL")
            ),
        ] {
            if !matches!(c.get_json(&url).await, Err(TsError::InvalidRequest(_))) {
                admitted.push(url);
            }
        }
        let write = format!("{base}/v3/orderexecution/../marketdata/options/riskreward");
        if !matches!(
            c.post_json(&write, &serde_json::json!({})).await,
            Err(TsError::InvalidRequest(_))
        ) {
            admitted.push(write);
        }
        assert!(admitted.is_empty(), "admitted: {admitted:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_url_on_another_host_is_refused() {
        let c = client();
        assert!(
            c.get_json("https://evil.example.com/v3/marketdata/quotes/NQU26")
                .await
                .is_err()
        );
        // Substring checks would pass this; the guard anchors on the full prefix.
    }

    // ------------------------------------------------------------- Env --

    fn client_for(env: Env) -> TsClient {
        let mut ts = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        ts.seed_for_test(std::time::Duration::from_secs(1200));
        TsClient::with_http_and_env(
            "test",
            env,
            reqwest::Client::new(),
            ts,
            Arc::new(RateLimits::new()),
        )
    }

    #[tokio::test]
    async fn a_sim_client_refuses_a_live_url() {
        let c = client_for(Env::Sim);
        let e = c
            .get_json("https://api.tradestation.com/v3/brokerage/accounts")
            .await
            .unwrap_err();
        assert!(matches!(e, TsError::InvalidRequest(_)), "got {e:?}");
        assert!(
            format!("{e}").contains("sim-api.tradestation.com"),
            "must name the expected sim host"
        );
    }

    #[tokio::test]
    async fn a_live_client_refuses_a_sim_url() {
        let c = client_for(Env::Live);
        let e = c
            .get_json("https://sim-api.tradestation.com/v3/brokerage/accounts")
            .await
            .unwrap_err();
        assert!(matches!(e, TsError::InvalidRequest(_)), "got {e:?}");
        assert!(
            format!("{e}").contains("api.tradestation.com"),
            "must name the expected live host"
        );
    }

    #[test]
    fn new_and_with_http_both_default_to_env_live_unchanged_from_pre_env_behavior() {
        assert_eq!(client().env(), Env::Live);
        let ts = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        let c = TsClient::with_http(
            "caller",
            reqwest::Client::new(),
            ts,
            Arc::new(RateLimits::new()),
        );
        assert_eq!(c.env(), Env::Live);
    }

    #[test]
    fn v3_url_resolves_against_the_clients_own_env() {
        assert_eq!(
            client_for(Env::Live).v3_url("orderexecution/orders"),
            "https://api.tradestation.com/v3/orderexecution/orders"
        );
        assert_eq!(
            client_for(Env::Sim).v3_url("orderexecution/orders"),
            "https://sim-api.tradestation.com/v3/orderexecution/orders"
        );
    }

    #[test]
    fn the_vendor_message_survives_error_mapping() {
        let body = r#"{"Error":"BadRequest","Message":"Request exceeds history limit: a maximum of 57600 intraday bars is allowed."}"#;
        assert!(vendor_message(body).contains("57600"));
    }

    #[test]
    fn a_non_json_error_body_still_yields_something_readable() {
        assert_eq!(vendor_message("upstream timeout"), "upstream timeout");
    }

    #[test]
    fn the_error_body_is_truncated_rather_than_logged_whole() {
        let long = "x".repeat(5000);
        assert_eq!(vendor_message(&long).len(), 300);
    }

    #[test]
    fn the_client_does_not_print_its_token() {
        assert!(!format!("{:?}", client()).contains("tok"));
    }

    // --------------------------------------------------------- retry_verdict --

    #[test]
    fn a_401_on_the_first_two_attempts_refreshes_and_retries() {
        assert_eq!(
            retry_verdict(401, 1, TRANSIENT_BACKOFF, 1),
            RetryVerdict::RefreshAndRetry
        );
        assert_eq!(
            retry_verdict(401, 2, TRANSIENT_BACKOFF, 1),
            RetryVerdict::RefreshAndRetry
        );
    }

    #[test]
    fn a_401_on_the_third_attempt_gives_up_rather_than_sending_a_fourth_time() {
        // This is the exhaustion boundary MAX_AUTH_ATTEMPTS pins: attempt 3 having
        // already been sent and still coming back 401 means stop, not "try again".
        assert_eq!(
            retry_verdict(401, MAX_AUTH_ATTEMPTS, TRANSIENT_BACKOFF, 1),
            RetryVerdict::GiveUp
        );
    }

    #[test]
    fn a_401_past_the_cap_still_gives_up_rather_than_wrapping_or_retrying_forever() {
        // Not a reachable state via get_with_auth_retry (the loop returns on
        // GiveUp), but a boundary worth pinning: the verdict function itself must
        // never resume retrying once past the cap.
        assert_eq!(
            retry_verdict(401, MAX_AUTH_ATTEMPTS + 1, TRANSIENT_BACKOFF, 1),
            RetryVerdict::GiveUp
        );
    }

    #[test]
    fn a_status_that_is_neither_401_nor_transient_is_accepted_at_every_attempt_index() {
        // 429 is in this list on purpose and is not an oversight: the vendor
        // answering "too many requests" is an ANSWER, and the fix is the pacer,
        // not a re-send. See `is_transient`'s doc.
        for status in [200u16, 201, 400, 404, 429] {
            for attempt in 1..=MAX_AUTH_ATTEMPTS {
                assert_eq!(
                    retry_verdict(status, attempt, TRANSIENT_BACKOFF, attempt),
                    RetryVerdict::Accept,
                    "status {status} at attempt {attempt} must be accepted, not retried"
                );
            }
        }
    }

    #[test]
    fn a_gateway_timeout_backs_off_and_re_sends_rather_than_failing_the_caller() {
        // Literal delays, not `TRANSIENT_BACKOFF * expr`: a test that derives its
        // expectation from the constant under test passes at every value of that
        // constant, including zero -- which would busy-retry a struggling origin
        // as fast as the pacer allows.
        for status in [500u16, 502, 503, 504] {
            assert_eq!(
                retry_verdict(status, 1, TRANSIENT_BACKOFF, 1),
                RetryVerdict::BackoffAndRetry(Duration::from_secs(2)),
                "{status} must be retried, not handed to the caller"
            );
            assert_eq!(
                retry_verdict(status, 1, TRANSIENT_BACKOFF, 2),
                RetryVerdict::BackoffAndRetry(Duration::from_secs(4)),
                "{status} round 2 must wait longer than round 1"
            );
        }
    }

    #[test]
    fn a_transient_status_that_keeps_recurring_degrades_to_the_plain_api_error() {
        // Exhaustion must not invent a new error shape: the caller gets the same
        // TsError::Api it would have got with no retry at all, so a genuinely
        // broken endpoint fails exactly as before, just later.
        assert_eq!(
            retry_verdict(504, 1, TRANSIENT_BACKOFF, MAX_TRANSIENT_ATTEMPTS),
            RetryVerdict::Accept
        );
        assert_eq!(
            retry_verdict(504, 1, TRANSIENT_BACKOFF, MAX_TRANSIENT_ATTEMPTS + 1),
            RetryVerdict::Accept
        );
    }

    #[test]
    fn the_two_budgets_are_independent_so_gateway_failures_cannot_starve_auth_recovery() {
        // A request that burned all three transient rounds and THEN hits a 401
        // must still have its refresh rounds: the token being stale is unrelated
        // to the origin having been slow.
        assert_eq!(
            retry_verdict(401, 1, TRANSIENT_BACKOFF, MAX_TRANSIENT_ATTEMPTS),
            RetryVerdict::RefreshAndRetry
        );
        // And the mirror: auth rounds spent must not stop a 504 being retried.
        assert_eq!(
            retry_verdict(504, MAX_AUTH_ATTEMPTS, TRANSIENT_BACKOFF, 1),
            RetryVerdict::BackoffAndRetry(Duration::from_secs(2))
        );
    }

    #[test]
    fn transient_retry_is_pinned_to_3_rounds_of_2_seconds() {
        // Same contract as `max_auth_attempts_is_pinned_at_3` below, for the same
        // reason: the prose above quotes both numbers as facts.
        assert_eq!(MAX_TRANSIENT_ATTEMPTS, 3);
        assert_eq!(TRANSIENT_BACKOFF, Duration::from_secs(2));
    }

    #[test]
    fn max_auth_attempts_is_pinned_at_3() {
        // Every retry_verdict test above is expressed RELATIVE to MAX_AUTH_ATTEMPTS, so all four stay green even
        // if the constant's VALUE drifts from 3 -- and the doc comments on
        // get_with_auth_retry and MAX_AUTH_ATTEMPTS both assert "at most 3
        // times" as a fact, not a parameter. This is what makes that prose a
        // contract.
        assert_eq!(MAX_AUTH_ATTEMPTS, 3);
    }

    // ------------------------------------------------- get_with_auth_retry --
    //
    // Wiremock-backed tests pinning the retry LOOP's actual behaviour, not just retry_verdict's pure boundary
    // above: a refactor that hoists `attempt += 1` above the send, or
    // `continue`s before incrementing, leaves every retry_verdict test
    // green while the request loops forever against a 401ing endpoint. Only a
    // test that counts real requests against a real (mock) server catches
    // that.
    //
    // `guard_v3` anchors every URL on `crate::API_BASE`, and `TokenStore::
    // refresh` anchors on `crate::SIGNIN_BASE`; both are `https://` and
    // `wiremock` cannot terminate TLS, so neither can be reached by pointing a
    // client at a mock server the ordinary way. `client_at` below uses the
    // base overrides added to `TsClient` and `TokenStore` for exactly this --
    // no production client sets either.

    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A `TsClient` seeded with `seed_token`, with its v3 guard and its token
    /// store's refresh endpoint both pointed at `server`.
    fn client_at(server: &MockServer, seed_token: &str) -> TsClient {
        let mut tokens = TokenStore::new(crate::test_login(seed_token), reqwest::Client::new());
        tokens.seed_for_test(std::time::Duration::from_secs(1200));
        let tokens = tokens.with_signin_base(server.uri());
        TsClient::new("wiremock-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri())
    }

    /// Mount a `POST /oauth/token` stub that returns a fresh, distinct token on
    /// each call (`tok-2`, then `tok-3`, ...), so a test that drives multiple
    /// refreshes never trips `refresh_if_still`'s "identical token" guard by
    /// accident.
    async fn mount_sequential_refresh(server: &MockServer, tokens: &[&str]) {
        for (i, tok) in tokens.iter().enumerate() {
            let mut m =
                Mock::given(method("POST"))
                    .and(path("/oauth/token"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(
                        serde_json::json!({"access_token": tok, "expires_in": 1200}),
                    ));
            m = if i + 1 == tokens.len() {
                m.with_priority((i + 1) as u8)
            } else {
                m.up_to_n_times(1).with_priority((i + 1) as u8)
            };
            m.mount(server).await;
        }
    }

    #[tokio::test]
    async fn warm_sends_only_the_accounts_get() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(&server)
            .await;
        client_at(&server, "tok-1").warm().await;
        let sent: Vec<_> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect();
        assert_eq!(sent, ["GET /v3/brokerage/accounts"]);
    }

    #[tokio::test]
    async fn three_401s_exhaust_the_cap_sending_exactly_3_gets_and_2_refreshes_and_yield_auth_error()
     {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(serde_json::json!({"Message": "nope", "StatusCode": 401})),
            )
            .mount(&server)
            .await;
        mount_sequential_refresh(&server, &["tok-2", "tok-3"]).await;

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        let err = client.get_json(&url).await.unwrap_err();
        assert!(
            matches!(err, TsError::Auth(_)),
            "expected TsError::Auth after exhausting the cap, got {err:?}"
        );

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            3,
            "exactly 3 GETs must leave the process"
        );
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "POST").count(),
            2,
            "refresh must be attempted exactly twice"
        );
    }

    #[tokio::test]
    async fn a_401_then_200_recovers_on_the_second_attempt_sending_exactly_2_requests() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(serde_json::json!({"Message": "nope"})),
            )
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true})))
            .with_priority(2)
            .mount(&server)
            .await;
        mount_sequential_refresh(&server, &["tok-2"]).await;

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        let body = client
            .get_json(&url)
            .await
            .expect("must recover on the second attempt");
        assert_eq!(body, serde_json::json!({"ok": true}));

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            2
        );
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "POST").count(),
            1
        );
    }

    #[tokio::test]
    async fn a_401_whose_refresh_reissues_the_same_token_carries_the_vendors_words() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/stream/marketdepth/aggregates/AAPL"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                serde_json::json!({"Error": "Unauthorized", "Message": "  Market depth is not entitled.  "}),
            ))
            .mount(&server)
            .await;
        mount_sequential_refresh(&server, &["tok-1"]).await;

        let client = client_at(&server, "tok-1");
        let url = format!(
            "{}/v3/marketdata/stream/marketdepth/aggregates/AAPL",
            server.uri()
        );
        let err = client.get_stream(&url).await.unwrap_err().to_string();
        assert!(
            err.contains("Unauthorized: Market depth is not entitled."),
            "{err}"
        );
        assert!(!err.contains("tok-1"), "{err}");
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            1,
            "the same token is never resent"
        );
    }

    /// A backoff short enough to pay for on the real clock, long enough that a
    /// removed `sleep` is unambiguous against scheduler noise.
    ///
    /// The retry tests below run **unpaused** on purpose. See
    /// [`TsClient::with_backoff_for_test`]: under `start_paused` the wait is
    /// invisible to both clocks, so those tests could not fail when the backoff
    /// was deleted — measured, not assumed.
    const TEST_BACKOFF: Duration = Duration::from_millis(40);

    /// [`client_at`], opted into transient retry as a bulk caller builds it, with a
    /// millisecond backoff.
    fn bulk_client_at(server: &MockServer, seed_token: &str) -> TsClient {
        client_at(server, seed_token)
            .with_transient_retry()
            .with_backoff_for_test(TEST_BACKOFF)
    }

    /// The `cfg(test)` arm of [`TsClient::backoff_base`] must still *default*
    /// to the production constant — only [`TsClient::with_backoff_for_test`]
    /// may shorten it.
    ///
    /// Without this, nothing in the suite observes that default at all: every
    /// retry test overrides the base, and the execution-path control never
    /// retries.
    ///
    /// **It cannot pin the `cfg(not(test))` arm**, and an earlier version of
    /// this comment claimed it did. That arm is compiled out of *this crate's
    /// own* test target, so no test here can reach it — proved by setting it to
    /// 1ms and watching the suite stay green. (It compiles normally when the
    /// crate is built as a dependency, e.g. under another crate's tests; the
    /// claim is only that this crate's tests cannot observe it.) The production
    /// arm is a one-line `let base = TRANSIENT_BACKOFF;`.
    #[tokio::test]
    async fn an_un_overridden_client_backs_off_by_the_production_constant() {
        let server = MockServer::start().await;
        assert_eq!(client_at(&server, "t").backoff_base(), TRANSIENT_BACKOFF);
        assert_eq!(
            client_at(&server, "t")
                .with_backoff_for_test(TEST_BACKOFF)
                .backoff_base(),
            TEST_BACKOFF,
            "and the override is what the retry tests are actually measuring"
        );
    }

    /// Mount `GET /v3/resource` returning `504` the first `n` times and `200`
    /// after, so a test can pin exactly how many sends a recovery took.
    async fn mount_gateway_timeouts_then_ok(server: &MockServer, n: u64) {
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(ResponseTemplate::new(504).set_body_string("Gateway Timeout"))
            .up_to_n_times(n)
            .with_priority(1)
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true})))
            .with_priority(2)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_bulk_client_recovers_a_504_on_the_second_send_and_never_refreshes_the_token() {
        // The rebuild defect, end to end.
        let server = MockServer::start().await;
        mount_gateway_timeouts_then_ok(&server, 1).await;

        let client = bulk_client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        let began = std::time::Instant::now();
        let body = client
            .get_json(&url)
            .await
            .expect("a 504 is the vendor failing to answer; the re-send must succeed");
        assert_eq!(body, serde_json::json!({"ok": true}));

        // Counting sends proves a retry happened; only the clock proves it BACKED
        // OFF. Without this, replacing `sleep(wait)` in the send loop with
        // `sleep(Duration::ZERO)` leaves every other assertion here green -- the
        // pure `retry_verdict` tests pin the Duration and the counts below pin
        // the sends, but nothing would pin the wiring between them.
        assert!(
            began.elapsed() >= TEST_BACKOFF,
            "the re-send must wait out the vendor's latency tail, not hammer it: \
             waited {:?}",
            began.elapsed()
        );

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            2,
            "one original send plus one re-send"
        );
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "POST").count(),
            0,
            "a 504 says nothing about the credential -- refreshing it would burn \
             the auth budget on an unrelated failure"
        );
    }

    #[tokio::test]
    async fn a_bulk_client_stops_at_the_transient_cap_and_returns_the_vendors_own_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(ResponseTemplate::new(504).set_body_string("Gateway Timeout"))
            .mount(&server)
            .await;

        let client = bulk_client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        let began = std::time::Instant::now();
        let err = client.get_json(&url).await.unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 504, .. }),
            "exhaustion must degrade to the error a no-retry client would have \
             produced, not to a new shape, got {err:?}"
        );
        // One base then double it. Pins the doubling in the LOOP -- the verdict's
        // own tests cannot see whether the loop honours what it returns.
        assert!(
            began.elapsed() >= TEST_BACKOFF * 3,
            "three sends means two waits that double: {:?}",
            began.elapsed()
        );

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            MAX_TRANSIENT_ATTEMPTS as usize,
            "a persistently failing endpoint must not be hammered past the cap"
        );
    }

    #[tokio::test]
    async fn an_execution_client_hands_a_504_straight_back_without_waiting() {
        // The guard on `with_transient_retry` being opt-in. An order-path read
        // runs under READ_OP_BUDGET / PLACE_PHASE_BUDGET; sleeping 6s inside
        // the client is how a live order becomes unresolvable, so the DEFAULT
        // client must behave exactly as it did before transient retry existed.
        let server = MockServer::start().await;
        mount_gateway_timeouts_then_ok(&server, 1).await;

        let client = client_at(&server, "tok-1");
        assert!(
            !client.transient_retry(),
            "the default must be the safe one"
        );
        let url = format!("{}/v3/resource", server.uri());
        // Deliberately NOT `with_backoff_for_test`: if the default ever flipped
        // to retrying, this must pay the real production backoff, and the
        // threshold below is what catches it.
        let began = std::time::Instant::now();
        let err = client.get_json(&url).await.unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 504, .. }),
            "got {err:?}"
        );
        // The half of this test its name claims and nothing previously checked.
        // A 6s stall inside an order-path read is the actual hazard -- it
        // overruns READ_OP_BUDGET (25s across at most two GETs plus a mint) and
        // spends PLACE_PHASE_BUDGET on sleep, and that read-back is the one
        // mechanism that can identify a placement whose POST answer was lost.
        assert!(
            began.elapsed() < TRANSIENT_BACKOFF,
            "an execution client must hand the status straight back, not sleep \
             on it: waited {:?}",
            began.elapsed()
        );

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            1,
            "exactly one send -- the mock would have answered 200 on a second, \
             so a count of 2 here means the execution path is retrying"
        );
    }

    #[tokio::test]
    async fn a_400_is_accepted_on_the_first_attempt_as_api_error_with_the_vendor_message_intact() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"Message": "barsback=0 is invalid"})),
            )
            .mount(&server)
            .await;
        // Deliberately no /oauth/token stub: a refresh attempt here is exactly
        // the bug this test exists to catch, and an unmounted mock 404s rather
        // than silently succeeding, which would make that bug visible as a
        // panic on the received_requests() count below instead of passing quietly.

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        let err = client.get_json(&url).await.unwrap_err();
        match err {
            TsError::Api { status, message } => {
                assert_eq!(status, 400);
                assert!(
                    message.contains("barsback=0"),
                    "vendor message was not preserved: {message}"
                );
            }
            other => panic!("expected TsError::Api, got {other:?}"),
        }
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.len(),
            1,
            "a non-401 must never trigger a refresh-and-retry round"
        );
    }

    /// The vendor serves the order and position streams as `streams.v3+json`
    /// and the market-data streams as `streams.v2+json`; each asks for its own.
    #[tokio::test]
    async fn each_stream_accepts_the_media_type_the_vendor_documents_for_it() {
        let server = MockServer::start().await;
        let streams = [
            (
                "/v3/brokerage/stream/accounts/00002/orders",
                "application/vnd.tradestation.streams.v3+json",
            ),
            (
                "/v3/marketdata/stream/quotes/MSFT",
                "application/vnd.tradestation.streams.v2+json",
            ),
        ];
        for (at, accept) in streams {
            Mock::given(method("GET"))
                .and(path(at))
                .and(header("accept", accept))
                .respond_with(ResponseTemplate::new(200).set_body_string("stream-ok"))
                .mount(&server)
                .await;
        }
        let client = client_at(&server, "tok-1");
        for (at, accept) in streams {
            let resp = client
                .get_stream(&format!("{}{at}", server.uri()))
                .await
                .expect("the stream opens");
            assert_eq!(resp.status().as_u16(), 200, "{at} asks for {accept}");
        }
    }

    #[tokio::test]
    async fn the_stream_accept_header_is_reapplied_on_the_retry_not_just_the_first_send() {
        let server = MockServer::start().await;
        // Both stubs require the stream Accept header explicitly. If a future
        // refactor hoists the header-setting line out of the retry loop so it
        // only applies on attempt 1, the second (retry) request arrives without
        // it, matches neither mock, and this test fails on a 404 rather than
        // passing by accident.
        Mock::given(method("GET"))
            .and(path("/v3/stream"))
            .and(header("accept", crate::STREAM_CONTENT_TYPE))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(serde_json::json!({"Message": "nope"})),
            )
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/stream"))
            .and(header("accept", crate::STREAM_CONTENT_TYPE))
            .respond_with(ResponseTemplate::new(200).set_body_string("stream-ok"))
            .with_priority(2)
            .mount(&server)
            .await;
        mount_sequential_refresh(&server, &["tok-2"]).await;

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/stream", server.uri());
        let resp = client
            .get_stream(&url)
            .await
            .expect("must recover with the stream header intact on retry");
        assert_eq!(resp.status().as_u16(), 200);
    }

    #[tokio::test]
    async fn every_attempt_of_a_recovered_retry_is_charged() {
        let server = MockServer::start().await;
        let headers_401 = ResponseTemplate::new(401)
            .set_body_json(serde_json::json!({"Message": "nope"}))
            .append_header("x-ratelimit-resource", "marketdata")
            .append_header("x-ratelimit-limit", "500")
            .append_header("x-ratelimit-remaining", "10")
            .append_header("x-ratelimit-period", "300");
        let headers_200 = ResponseTemplate::new(200)
            .set_body_json(serde_json::json!({"ok": true}))
            .append_header("x-ratelimit-resource", "marketdata")
            .append_header("x-ratelimit-limit", "500")
            .append_header("x-ratelimit-remaining", "8")
            .append_header("x-ratelimit-period", "300");
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(headers_401)
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/resource"))
            .respond_with(headers_200)
            .with_priority(2)
            .mount(&server)
            .await;
        mount_sequential_refresh(&server, &["tok-2", "tok-3"]).await;

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/resource", server.uri());
        client
            .get_json(&url)
            .await
            .expect("must recover on the third attempt");

        let used: u32 = client.limits().spend().iter().map(|s| s.used).sum();
        assert_eq!(
            used, 3,
            "each of the 3 attempts is charged, not just the last"
        );
        assert_eq!(
            client.limits().budget_for(Env::Live, "other").spend().name,
            "marketdata",
            "the reply named the op's resource"
        );
    }

    #[tokio::test]
    async fn a_429_on_a_stream_open_holds_its_resource_and_is_never_resent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/stream"))
            .respond_with(
                ResponseTemplate::new(429)
                    .set_body_json(serde_json::json!({"Message": "slow down"}))
                    .append_header("x-ratelimit-resource", "quote-change-stream")
                    .append_header("x-ratelimit-limit", "500")
                    .append_header("x-ratelimit-remaining", "0")
                    .append_header("x-ratelimit-period", "300")
                    .append_header("x-ratelimit-reset", "30"),
            )
            .expect(1)
            .mount(&server)
            .await;

        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/stream", server.uri());
        for _ in 0..2 {
            let err = client.get_stream(&url).await.unwrap_err();
            assert!(
                matches!(&err, TsError::RateLimited { budget, retry_after_ms }
                    if budget == "quote-change-stream" && *retry_after_ms > 29_000),
                "{err:?}"
            );
        }
    }

    // --------------------------------------------- post_json / delete_json --
    //
    // Write path. `client_at` (above) is reused for the guard/shape
    // tests; a couple of tests below need a DIFFERENT underlying
    // `reqwest::Client` (a short timeout, or `redirect::Policy::none()`), so
    // `client_at_with_http` lets the caller supply one instead of always
    // building the plain default `reqwest::Client::new()` `client_at` uses.

    fn client_at_with_http(
        server: &MockServer,
        seed_token: &str,
        http: reqwest::Client,
    ) -> TsClient {
        let mut tokens = TokenStore::new(crate::test_login(seed_token), reqwest::Client::new());
        tokens.seed_for_test(std::time::Duration::from_secs(1200));
        let tokens = tokens.with_signin_base(server.uri());
        TsClient::with_http_and_env(
            "wiremock-test",
            Env::Live,
            http,
            tokens,
            Arc::new(RateLimits::new()),
        )
        .with_test_base(server.uri())
    }

    #[tokio::test]
    async fn post_json_is_confined_to_v3_orderexecution_and_refuses_a_marketdata_path() {
        let server = MockServer::start().await;
        let client = client_at(&server, "tok-1");
        // Deliberately no mock mounted: a correct guard refuses this LOCALLY,
        // before any request reaches the (unmounted) server -- if the guard
        // regressed, this would 404 rather than hitting the InvalidRequest arm.
        let url = format!("{}/v3/marketdata/quotes/MNQU26", server.uri());
        let err = client
            .post_json(&url, &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "got {err:?}");
        assert!(format!("{err}").contains("orderexecution"));
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "the guard must refuse before sending"
        );
    }

    #[tokio::test]
    async fn delete_json_is_confined_to_v3_orderexecution_and_refuses_a_brokerage_read_path() {
        let server = MockServer::start().await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/brokerage/accounts/ACCT/orders/123", server.uri());
        let err = client.delete_json(&url).await.unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "got {err:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_write_admits_the_group_edits_and_not_the_group_mode() {
        let server = MockServer::start().await;
        let client = client_at(&server, "tok-1");
        let mode = format!("{}/v3/brokerage/positiongroups/mode", server.uri());
        let err = client
            .put_json(&mode, &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "got {err:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// The guard admits the URL; the login, granted 127.0.0.1 alone, refuses
    /// `localhost` before a byte leaves, and that refusal is unsent.
    #[tokio::test]
    async fn a_write_to_an_ungranted_host_is_not_sent() {
        let server = MockServer::start().await;
        let base = server.uri().replace("127.0.0.1", "localhost");
        let client = client_at(&server, "tok-1").with_test_base(base.clone());
        let url = format!("{base}/v3/orderexecution/orders");
        let err = client
            .post_json(&url, &serde_json::json!({"Symbol": "MNQU26"}))
            .await
            .unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "got {err:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[test]
    fn a_send_error_other_than_a_refusal_is_never_read_as_unsent() {
        let closed = tokio_tungstenite::tungstenite::Error::ConnectionClosed;
        let err = unsent(SendError::Socket(closed));
        assert!(matches!(err, TsError::Lost(_)), "got {err:?}");
        assert!(err.is_recoverable());
    }

    #[tokio::test]
    async fn post_json_succeeds_on_200_and_returns_the_decoded_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"OrderID": "100000013"})),
            )
            .mount(&server)
            .await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders", server.uri());
        let body = client
            .post_json(&url, &serde_json::json!({"Symbol": "MNQU26"}))
            .await
            .unwrap();
        assert_eq!(body["OrderID"], "100000013");
    }

    #[tokio::test]
    async fn post_json_sends_exactly_once_and_never_retries_even_on_a_401() {
        // The load-bearing property of the whole write path: unlike
        // get_with_auth_retry's up-to-3-attempts loop, a write gets exactly one
        // send. A retried POST does not retry the first order -- there is
        // no dedupe key for the vendor to collapse a resend
        // against (identical bodies mint distinct OrderConfirmIDs).
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                serde_json::json!({"Error": "Unauthorized", "Message": "token expired"}),
            ))
            .mount(&server)
            .await;
        // Deliberately no /oauth/token stub: a refresh-and-retry attempt here
        // is exactly the regression this test exists to catch, and an
        // unmounted mock 404s rather than silently succeeding -- which would
        // surface as a wrong received-request count below, not a silent pass.
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders", server.uri());
        let err = client
            .post_json(&url, &serde_json::json!({"Symbol": "MNQU26"}))
            .await
            .unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 401, .. }),
            "got {err:?}"
        );

        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "POST").count(),
            1,
            "exactly one POST must leave the process, never a retry"
        );
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            0,
            "no refresh round trip either"
        );
    }

    #[tokio::test]
    async fn post_json_preserves_the_vendor_error_message_on_a_400() {
        // Measured shape (12/12 malformed cases): a clean 4xx
        // with {"Error", "Message"}.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"Error": "BadRequest", "Message": "Failed to build order: Invalid quantity."})),
            )
            .mount(&server)
            .await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders", server.uri());
        let err = client
            .post_json(&url, &serde_json::json!({"Quantity": "0"}))
            .await
            .unwrap_err();
        match err {
            TsError::Api { status, message } => {
                assert_eq!(status, 400);
                assert!(
                    message.contains("Invalid quantity"),
                    "vendor message must survive: {message}"
                );
            }
            other => panic!("expected TsError::Api, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn delete_json_sends_exactly_once_and_never_retries_even_on_a_401() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/v3/orderexecution/orders/100000013"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                serde_json::json!({"Error": "Unauthorized", "Message": "token expired"}),
            ))
            .mount(&server)
            .await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders/100000013", server.uri());
        let err = client.delete_json(&url).await.unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 401, .. }),
            "got {err:?}"
        );
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter()
                .filter(|r| r.method.as_str() == "DELETE")
                .count(),
            1,
            "exactly one DELETE, never a retry"
        );
    }

    // --------------------------------------------------------- put_json --
    //
    // ReplaceOrder. Mirrors post_json's own test suite above -- same
    // guard, same no-retry contract, same non-2xx mapping.

    #[tokio::test]
    async fn put_json_is_confined_to_v3_orderexecution_and_refuses_a_marketdata_path() {
        let server = MockServer::start().await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/marketdata/quotes/MNQU26", server.uri());
        let err = client
            .put_json(&url, &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TsError::InvalidRequest(_)), "got {err:?}");
        assert!(format!("{err}").contains("orderexecution"));
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "the guard must refuse before sending"
        );
    }

    #[tokio::test]
    async fn put_json_succeeds_on_200_and_returns_the_decoded_body() {
        // Measured ReplaceOrder response shape:
        // a flat {"Message","OrderID"} object, no Orders[] wrapper.
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/100000042"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Message": "Cancel/Replace order sent.",
                "OrderID": "100000042",
            })))
            .mount(&server)
            .await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders/100000042", server.uri());
        let body = client
            .put_json(&url, &serde_json::json!({"LimitPrice": "-39"}))
            .await
            .unwrap();
        assert_eq!(body["OrderID"], "100000042");
    }

    #[tokio::test]
    async fn put_json_sends_exactly_once_and_never_retries_even_on_a_401() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/100000042"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                serde_json::json!({"Error": "Unauthorized", "Message": "token expired"}),
            ))
            .mount(&server)
            .await;
        // Deliberately no /oauth/token stub -- see post_json's identical test
        // for why a refresh-and-retry attempt here would be the regression.
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders/100000042", server.uri());
        let err = client
            .put_json(&url, &serde_json::json!({"LimitPrice": "-39"}))
            .await
            .unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 401, .. }),
            "got {err:?}"
        );
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "PUT").count(),
            1,
            "exactly one PUT must leave the process, never a retry"
        );
        assert_eq!(
            reqs.iter().filter(|r| r.method.as_str() == "GET").count(),
            0,
            "no refresh round trip either"
        );
    }

    #[tokio::test]
    async fn put_json_preserves_the_vendor_error_message_on_a_400() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v3/orderexecution/orders/100000042"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"Error": "BadRequest", "Message": "Order is not in a replaceable state."})),
            )
            .mount(&server)
            .await;
        let client = client_at(&server, "tok-1");
        let url = format!("{}/v3/orderexecution/orders/100000042", server.uri());
        let err = client
            .put_json(&url, &serde_json::json!({"LimitPrice": "-39"}))
            .await
            .unwrap_err();
        match err {
            TsError::Api { status, message } => {
                assert_eq!(status, 400);
                assert!(message.contains("not in a replaceable state"), "{message}");
            }
            other => panic!("expected TsError::Api, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_post_does_not_follow_a_redirect_when_the_underlying_client_disables_redirects() {
        // Proves the MECHANISM `TsFuturesBroker`'s order client relies on
        // (redirect::Policy::none()): a 307 re-POST would silently double-send
        // an order (the exact hazard the futures_broker module doc names), so
        // the client must return the un-followed 307 itself rather than
        // transparently chasing Location.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("Location", "/v3/orderexecution/orders-moved"),
            )
            .mount(&server)
            .await;
        // Deliberately no mock for orders-moved: if the client DID follow the
        // redirect, the second hop would hit an unmounted path and this test
        // would see status 404, not 307 -- so the assertion below
        // distinguishes "did not follow" from "followed" rather than trusting
        // client construction alone.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let client = client_at_with_http(&server, "tok-1", http);
        let url = format!("{}/v3/orderexecution/orders", server.uri());
        let err = client
            .post_json(&url, &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(
            matches!(err, TsError::Api { status: 307, .. }),
            "expected the UN-followed 307 itself, got {err:?}"
        );
    }

    #[tokio::test]
    async fn a_post_surfaces_a_client_side_timeout_as_a_transport_error() {
        // Proves the MECHANISM `TsFuturesBroker`'s order client relies on (an
        // explicit total timeout, per futures_broker's module doc): this uses
        // a short test-only timeout rather than waiting out the real
        // production duration, which is pinned separately by
        // `futures_broker::ORDER_CLIENT_TIMEOUT`'s own test.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v3/orderexecution/orders"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"OrderID": "x"}))
                    .set_delay(std::time::Duration::from_millis(300)),
            )
            .mount(&server)
            .await;
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(50))
            .build()
            .unwrap();
        let client = client_at_with_http(&server, "tok-1", http);
        let url = format!("{}/v3/orderexecution/orders", server.uri());
        let err = client
            .post_json(&url, &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(
            matches!(err, TsError::Transport(_)),
            "a client-level timeout must surface as TsError::Transport, got {err:?}"
        );
    }
}
