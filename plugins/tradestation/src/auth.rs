//! OAuth: refresh-token → access-token, with proactive renewal.
//!
//! TradeStation fronts auth with Auth0. Access tokens live **1200 s (20 min)**;
//! a refresh answer may carry a new refresh token, which is sealed into the
//! login and sent at the next mint; otherwise the held one is reused.
//!
//! # Why refresh at 15 minutes and not at expiry
//!
//! A token that expires *between* the decision to send a request and the server
//! receiving it produces a 401 the caller did nothing wrong to earn. Renewing at
//! 15 minutes leaves a 5-minute margin, which is wide relative to any request
//! latency here and cheap: the refresh is one round trip.
//!
//! # Streams do not re-authenticate, and that cuts both ways
//!
//! Auth is enforced at CONNECT, not per frame: a chunked stream opened at 16:59Z
//! was still delivering at 17:32Z, well past its token's expiry, with zero error
//! frames. So a long-lived stream does **not** need its token refreshed to stay
//! alive -- but every *reconnect* does, and reconnects are frequent. That is the
//! interaction [`reconnect`](crate::reconnect) sequences: refresh first, then
//! redial.
//!
//! # An EXPIRED token and a CORRUPTED one fail differently -- do not generalise
//!
//! Dialing with an **expired** token yields HTTP 200 and a `StatusCode: 401`
//! control frame, which looks like a healthy stream to anything not parsing the
//! first frame. That is the shape [`TsError::StreamControl`](crate::TsError)
//! exists for.
//!
//! A **corrupted** token does the opposite: a transport-level `HTTP/2 401` on
//! CONNECT, `content-type: application/json`, before any frame is delivered --
//! captured live. The vendor
//! message discriminates the two: `"Access token has expired."` against
//! `"Unauthorized."`.
//!
//! Only the expired case takes the in-band path, so the HTTP-401 retry arm in
//! [`http`](crate::http) is reachable: a corrupted token takes it.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::Spend;

use crate::error::{Result, TsError};
use crate::ratelimit::RateLimits;

/// Renew this long before the token actually expires.
pub const REFRESH_MARGIN: Duration = Duration::from_secs(5 * 60);

/// How long one [`TokenStore::refresh`] may spend retrying a THROTTLED or
/// transiently-failing token endpoint before it gives up and returns the last
/// error.
///
/// The number is pinned by the ORDER PATH, not by the endpoint. Every
/// `ExecutionOps` method on [`crate::options_broker`] runs inside a total
/// operation budget that already contains the mint -- `PLACE_PHASE_BUDGET` 4 s
/// is the tightest -- so a mint that can outlast one of those budgets turns an
/// acked live order into an unresolvable one. 3 s fits inside all of them with
/// room for the round trip itself.
pub const DEFAULT_MINT_RETRY_BUDGET: Duration = Duration::from_secs(3);

/// First retry delay; doubles per attempt. Same base/max idiom as
/// [`crate::reconnect::ReconnectPolicy`].
const MINT_BACKOFF_BASE: Duration = Duration::from_secs(1);

/// Cap on any single COMPUTED sleep: a link waiting on a mint tries again
/// within a second.
///
/// A server-stated `Retry-After` is deliberately NOT capped by this: sleeping
/// less than the server asked for is how a throttle gets extended. That wait is
/// bounded by the retry budget instead -- if it does not fit, the mint gives up
/// rather than overrunning.
const MINT_BACKOFF_MAX: Duration = Duration::from_secs(1);

/// The OAuth record's names (`taji_secrets::oauth::OAuthRecord`), as a login
/// holds them.
pub use taji_plugin::vendor::oauth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};

/// The token answer's fields, moved into the login before the store reads it.
const SEALED: &[&str] = &["/access_token", "/refresh_token", "/id_token"];

#[derive(Deserialize)]
struct TokenResponse {
    expires_in: u64,
}

/// When a token dies, on both clocks: `Instant` stops while the machine sleeps
/// and `SystemTime` can step back, so the token counts as live only while both
/// say so.
#[derive(Clone, Copy)]
struct Expiry {
    mono: Instant,
    wall: SystemTime,
}

impl Expiry {
    fn after(life: Duration) -> Self {
        Self {
            mono: Instant::now() + life,
            wall: taji_plugin::clock::system_now() + life,
        }
    }

    fn left(self) -> Duration {
        let wall = self
            .wall
            .duration_since(taji_plugin::clock::system_now())
            .unwrap_or(Duration::ZERO);
        self.mono
            .saturating_duration_since(Instant::now())
            .min(wall)
    }
}

/// One login's token state, mint turn and budgets, which every store and
/// client on it shares.
struct Shared {
    label: String,
    /// How many mints changed the access token, and when the one held dies.
    current: Mutex<(u64, Option<Expiry>)>,
    /// Held across a mint, so a burst of stores sends one POST.
    mint: Arc<tokio::sync::Mutex<()>>,
    limits: OnceLock<Arc<RateLimits>>,
}

/// Each login's [`Shared`], kept for the process. Holds no `Login`.
static LOGINS: LazyLock<Mutex<BTreeMap<LoginId, Arc<Shared>>>> = LazyLock::new(Mutex::default);

fn shared(login: &Login) -> Arc<Shared> {
    let mut all = LOGINS.lock().unwrap_or_else(PoisonError::into_inner);
    all.entry(login.id().clone())
        .or_insert_with(|| {
            Arc::new(Shared {
                label: login.label().to_owned(),
                current: Mutex::new((0, None)),
                mint: Arc::default(),
                limits: OnceLock::new(),
            })
        })
        .clone()
}

/// The budgets every client of `login` draws on, the arm's and the hub's alike.
pub fn limits(login: &Login) -> Arc<RateLimits> {
    shared(login)
        .limits
        .get_or_init(|| Arc::new(RateLimits::new()))
        .clone()
}

/// Every login's budgets by its label (the client id's last four), once each;
/// a login no client drew on has none.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let all = LOGINS.lock().unwrap_or_else(PoisonError::into_inner);
    (all.values())
        .filter_map(|one| Some((one.label.clone(), one.limits.get()?.spend())))
        .collect()
}

/// Holds a login's access token as a marker and renews it before it lapses.
/// Every store on one login shares its token and takes turns minting, so
/// every client built off one sign-in mints once between them. A token is
/// named by its count: how many mints changed it.
#[derive(Clone)]
pub struct TokenStore {
    login: Login,
    http: reqwest::Client,
    shared: Arc<Shared>,
    /// Wall-clock budget one [`Self::refresh`] may spend retrying a throttle.
    ///
    /// Defaults to [`DEFAULT_MINT_RETRY_BUDGET`] (3 s), which is pinned by
    /// `futures_broker`'s `PLACE_PHASE_BUDGET` -- see that constant. **Raising
    /// this on a store the order path uses is the mistake the default exists to
    /// prevent**: the mint runs INSIDE the operation budget, so a longer retry
    /// does not delay the order, it fails it after the venue has already been
    /// told the order exists. Raise it only on background paths that have
    /// minutes and no order attached (account marks, history hydration).
    retry_budget: Duration,
    /// The token endpoint's base when a test points it at a loopback
    /// ([`Self::with_signin_base`]), since a mock server cannot terminate TLS
    /// for the real `https://` host; production reads `crate::SIGNIN_BASE`.
    #[cfg(any(test, feature = "test-endpoint"))]
    signin_base: Option<String>,
}

impl std::fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenStore")
            .field("has_token", &self.on_file().is_some())
            .field("valid_for", &self.on_file().map(|(_, e)| e.left()))
            .finish()
    }
}

impl TokenStore {
    #[must_use]
    pub fn new(login: Login, http: reqwest::Client) -> Self {
        Self {
            shared: shared(&login),
            login,
            http,
            retry_budget: DEFAULT_MINT_RETRY_BUDGET,
            #[cfg(any(test, feature = "test-endpoint"))]
            signin_base: None,
        }
    }

    #[must_use]
    pub fn login(&self) -> &Login {
        &self.login
    }

    /// `Bearer` and the access token's marker: the one place the header is spelled.
    #[must_use]
    pub fn bearer(&self) -> String {
        format!("Bearer {}", self.login.secret(ACCESS_TOKEN))
    }

    /// Raise (or lower) the mint's retry budget.
    ///
    /// Only for callers with no order in flight. Read `retry_budget`'s field
    /// doc before using this on anything that sits under an `ExecutionOps`
    /// operation budget.
    #[must_use]
    pub fn with_retry_budget(mut self, budget: Duration) -> Self {
        self.retry_budget = budget;
        self
    }

    /// The current access token's count, refreshing if it is absent or close
    /// to expiry.
    pub async fn token(&mut self) -> Result<u64> {
        if let Some(tok) = self.fresh() {
            return Ok(tok);
        }
        let _turn = self.shared.mint.clone().lock_owned().await;
        // Another store may have minted while this one waited its turn.
        if let Some(tok) = self.fresh() {
            return Ok(tok);
        }
        self.mint_with_retry().await
    }

    fn on_file(&self) -> Option<(u64, Expiry)> {
        let (count, expiry) = *self
            .shared
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        expiry.map(|expiry| (count, expiry))
    }

    fn fresh(&self) -> Option<u64> {
        self.on_file()
            .filter(|(_, expiry)| expiry.left() > REFRESH_MARGIN)
            .map(|(tok, _)| tok)
    }

    /// Force a renewal regardless of the current token's remaining life.
    ///
    /// Called by the reconnect path after a 401 control frame: the held token may
    /// look fresh by the local clock yet already be rejected by the server, and
    /// re-presenting it would spin.
    ///
    /// # Retry is for the THROTTLE, not for the credential
    ///
    /// A 429 or a 5xx says "not now"; a 400/401/403 says "not with this". Only
    /// the first pair is retried (plus transport failures, which say nothing at
    /// all). Retrying the second is how a revoked credential turns itself into a
    /// rate-limit incident -- the caller gets the same error on the first
    /// attempt it would have got on the fifth, only later.
    ///
    /// Retries are bounded by `retry_budget`, measured from before the first
    /// attempt, with exponential backoff and FULL jitter (a uniform draw from
    /// `[0, backoff]`, not the backoff itself -- several stores mint from one
    /// credential, and fixed backoff would re-synchronise them into a herd on
    /// every throttle). A server-stated `Retry-After` overrides the computed
    /// wait. When the next wait would not fit in the budget the LAST error is
    /// returned unchanged, so callers see a plain `TsError::Auth`.
    ///
    /// What this does NOT do: it does not stop the next caller from minting. The token
    /// on file is unchanged on failure and there is no negative cache.
    pub async fn refresh(&mut self) -> Result<u64> {
        let _turn = self.shared.mint.clone().lock_owned().await;
        self.mint_with_retry().await
    }

    /// [`Self::refresh`]'s loop, run by whichever store holds the mint turn.
    async fn mint_with_retry(&mut self) -> Result<u64> {
        // Instant, never wall clock: a clock step cannot shorten or extend the
        // retry budget.
        let deadline = Instant::now() + self.retry_budget;
        let mut attempt: u32 = 0;
        loop {
            let (err, cause, retry_after) = match self.mint_once().await {
                MintAttempt::Ok(token) => return Ok(token),
                MintAttempt::Fatal(err) => {
                    log::warn!("tradestation token mint refused: {err}");
                    return Err(err);
                }
                MintAttempt::Retryable {
                    err,
                    cause,
                    retry_after,
                } => (err, cause, retry_after),
            };
            attempt += 1;
            // A server-stated wait beats a computed one, and is not capped by
            // MINT_BACKOFF_MAX -- undercutting it would just earn another 429.
            let wait = retry_after.unwrap_or_else(|| backoff_with_full_jitter(attempt));
            if Instant::now() + wait > deadline {
                log::warn!("tradestation token mint {cause}; giving up (attempt {attempt})");
                return Err(err);
            }
            // Status and wait only. Never the body, the credential or the token.
            log::warn!(
                "tradestation token mint {cause}; retrying in {:.2}s (attempt {attempt})",
                wait.as_secs_f64()
            );
            tokio::time::sleep(wait).await;
        }
    }

    fn signin_base(&self) -> &str {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(base) = &self.signin_base {
            return base;
        }
        crate::SIGNIN_BASE
    }

    /// RFC 7009 on the login's refresh token (the docs: `api.tradestation.com/docs/fundamentals/authentication/refresh-tokens`), best effort: an answer is logged,
    /// never returned. The venue revokes every refresh token of the API key,
    /// not this one alone.
    pub async fn revoke(&self) {
        let url = format!("{}/oauth/revoke", self.signin_base());
        // The page's parameter table says `refresh_token`; its example, and
        // Auth0's `/oauth/revoke`, say `token`.
        let body = serde_json::json!({
            "client_id": self.login.secret(CLIENT_ID).to_string(),
            "client_secret": self.login.secret(CLIENT_SECRET).to_string(),
            "token": self.login.secret(REFRESH_TOKEN).to_string(),
        });
        match self.login.send(self.http.post(&url).json(&body)).await {
            Ok(resp) if resp.status().is_success() => {}
            Ok(resp) => log::info!("tradestation revoke refused ({})", resp.status().as_u16()),
            Err(e) => log::info!("tradestation revoke failed: {e}"),
        }
    }

    /// One POST to the token endpoint, its three values markers the login
    /// substitutes; a 2xx's tokens are sealed into the login before anything
    /// here reads the answer.
    async fn mint_once(&mut self) -> MintAttempt {
        let url = format!("{}/oauth/token", self.signin_base());
        let params = [
            ("grant_type", "refresh_token".to_owned()),
            ("client_id", self.login.secret(CLIENT_ID).to_string()),
            (
                "client_secret",
                self.login.secret(CLIENT_SECRET).to_string(),
            ),
            (
                "refresh_token",
                self.login.secret(REFRESH_TOKEN).to_string(),
            ),
        ];
        let resp = match self.login.send(self.http.post(&url).form(&params)).await {
            Ok(resp) => resp,
            // A send failure carries no verdict about the credential, so it is
            // retryable on the same terms as a 5xx.
            Err(SendError::Wire(e)) => {
                return MintAttempt::Retryable {
                    cause: "request failed to send".to_string(),
                    err: TsError::Transport(e),
                    retry_after: None,
                };
            }
            Err(e) => return MintAttempt::Fatal(TsError::Auth(e.to_string())),
        };
        let status = resp.status();
        let retry_after = retry_after_of(resp.headers());
        let unread = |e: reqwest::Error| MintAttempt::Retryable {
            cause: format!(
                "response body could not be read (status {})",
                status.as_u16()
            ),
            err: TsError::Transport(e),
            retry_after,
        };
        if !status.is_success() {
            let body = match resp.text().await {
                Ok(body) => body,
                Err(e) => return unread(e),
            };
            // The body may echo request parameters, so only its RFC 6749
            // `error` and `error_description` are carried, never the whole
            // text -- an error string tends to end up in a log.
            let words = format!(
                "token endpoint returned {} ({})",
                status.as_u16(),
                oauth_error(&body).unwrap_or_else(|| format!("{} bytes", body.len()))
            );
            return if status.as_u16() == 429 || status.is_server_error() {
                MintAttempt::Retryable {
                    err: TsError::Auth(words),
                    cause: format!("returned {}", status.as_u16()),
                    retry_after,
                }
            } else {
                // 400/401/403: a credential problem. Identical to the
                // pre-retry behaviour, on the first attempt.
                MintAttempt::Fatal(TsError::SignIn(words))
            };
        }
        let sealed = match self.login.seal(resp, SEALED).await {
            Ok(sealed) => sealed,
            Err(SendError::Wire(e)) => return unread(e),
            Err(e) => return MintAttempt::Fatal(TsError::Auth(e.to_string())),
        };
        let Some(changed) = (sealed.fields.iter())
            .find(|(name, _)| name == ACCESS_TOKEN)
            .map(|(_, changed)| *changed)
        else {
            return MintAttempt::Fatal(TsError::Auth(
                "token endpoint returned an empty access_token".into(),
            ));
        };
        let parsed: TokenResponse = match serde_json::from_value(sealed.body) {
            Ok(parsed) => parsed,
            Err(e) => {
                return MintAttempt::Fatal(TsError::Auth(format!(
                    "token response was not the expected shape: {e}"
                )));
            }
        };
        let expiry = Expiry::after(Duration::from_secs(parsed.expires_in));
        let mut current = self
            .shared
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        current.0 += u64::from(changed);
        current.1 = Some(expiry);
        log::debug!(
            "tradestation access token renewed, expires_in={}s",
            parsed.expires_in
        );
        MintAttempt::Ok(current.0)
    }

    /// Refresh, but only if `rejected` is still the token on file --
    /// compare-and-refresh.
    ///
    /// # Why compare, not just refresh
    ///
    /// [`Self::refresh`] renews unconditionally, which is correct for a single
    /// caller. `get_with_auth_retry`'s (`http.rs`) 401 path is reachable from
    /// more than one logical caller sharing one login's token. If N callers all
    /// 401 on the same token and each calls [`Self::refresh`] unconditionally,
    /// N refresh POSTs go out where one would do, each serialising on the turn
    /// behind the last.
    ///
    /// Comparing under the turn fixes that for free: whichever caller reaches
    /// it first refreshes; every caller arriving after it already finds the
    /// token on file has moved past `rejected` and returns its count without a
    /// second network call.
    ///
    /// # The coexistence question this also guards against -- UNVERIFIED
    ///
    /// Whether TradeStation invalidates a prior access token the moment a new
    /// one is minted is **not established either way** by anything captured in
    /// this crate's evidence trail -- it is recorded here as unverified, not
    /// inferred favourably or unfavourably. If it does, unconditional refresh
    /// has a sharper failure mode than wasted round trips: caller A's refresh
    /// could invalidate the token caller B is mid-retry with, and B's own
    /// refresh could invalidate A's replacement right back, each pushing the
    /// other toward the crate-private `MAX_AUTH_ATTEMPTS` and a non-recoverable
    /// [`TsError::Auth`] on a credential that was never actually unhealthy.
    /// Compare-and-refresh closes this regardless of which way the unverified
    /// question resolves, because it only ever issues one refresh per
    /// genuinely-rejected token, never one per caller.
    ///
    /// # Never re-send an identical token
    ///
    /// If the vendor's refresh endpoint hands back the same access token that
    /// was just rejected, the mint changed nothing and the count stands, so
    /// resending is a foregone second 401, not a retry -- that case answers
    /// `None` immediately rather than spending one of the three attempts the
    /// crate-private `MAX_AUTH_ATTEMPTS` allows. The vendor still vouches for
    /// the token, so the 401 refused the request, not the credential: the
    /// caller reports the vendor's own words.
    pub async fn refresh_if_still(&mut self, rejected: u64) -> Result<Option<u64>> {
        let _turn = self.shared.mint.clone().lock_owned().await;
        if let Some((tok, _)) = self.on_file()
            && tok != rejected
        {
            return Ok(Some(tok));
        }
        let fresh = self.mint_with_retry().await?;
        Ok((fresh != rejected).then_some(fresh))
    }

    /// Mark the login's admitted access token as minted, count 1. Test seam.
    #[doc(hidden)]
    pub fn seed_for_test(&mut self, valid_for: Duration) {
        *self
            .shared
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = (1, Some(Expiry::after(valid_for)));
    }

    /// Point the token endpoint at a local mock server: a dependent's
    /// dev-dependency only, so no shipped binary can mint elsewhere.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn with_signin_base(mut self, base: impl Into<String>) -> Self {
        self.signin_base = Some(base.into());
        self
    }
}

/// How one attempt at the token endpoint ended.
///
/// `Fatal` and `Retryable` carry the SAME `TsError` shapes the pre-retry
/// `refresh` returned; the split says only whether trying again could change
/// the answer.
enum MintAttempt {
    Ok(u64),
    /// Retry could change the answer: 429, 5xx, or a transport failure.
    /// `cause` is log text -- status and nothing else, never the body.
    Retryable {
        err: TsError,
        cause: String,
        retry_after: Option<Duration>,
    },
    /// Retry would reproduce this exactly: a rejected credential, or a 2xx
    /// whose body is not a token response.
    Fatal(TsError),
}

/// Exponential backoff with FULL jitter: a uniform draw from `[0, backoff]`.
///
/// `attempt` is 1-based. Base/max follow [`crate::reconnect::ReconnectPolicy`]'s
/// idiom, including its `min(16)` shift clamp so the doubling cannot overflow.
fn backoff_with_full_jitter(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(16);
    let ceiling = MINT_BACKOFF_BASE
        .saturating_mul(1u32 << shift)
        .min(MINT_BACKOFF_MAX);
    ceiling.mul_f64(unit_random())
}

/// A uniform draw from `[0, 1)`.
///
/// `std::hash::RandomState` is seeded from OS entropy once per process and
/// re-keyed per instance, so a fresh hasher's `finish()` is a random `u64`.
/// Deliberately not a new `rand` dependency: this crate is a path dependency of
/// another repo's venue, and jitter for a backoff sleep does not justify
/// widening its dependency surface. Nothing here is used for anything
/// cryptographic.
fn unit_random() -> f64 {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let bits = RandomState::new().build_hasher().finish();
    // Top 53 bits -> exactly representable in f64, the usual [0,1) construction.
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

/// A token endpoint's refusal in its own words: `error` and `error_description`
/// of an RFC 6749 §5.2 body, capped; `None` for a body that is neither.
fn oauth_error(body: &str) -> Option<String> {
    let body: serde_json::Value = serde_json::from_str(body).ok()?;
    let field = |name| body.get(name).and_then(serde_json::Value::as_str);
    let words = match (field("error")?, field("error_description")) {
        (code, Some(why)) => format!("{code}: {why}"),
        (code, None) => code.to_string(),
    };
    Some(words.chars().take(200).collect())
}

/// The `Retry-After` header, in either form RFC 9110 allows.
///
/// Absent, unparseable, or already in the past all yield `None`/zero rather
/// than an error: a malformed hint must not be the reason a mint fails.
///
/// The HTTP-date form is the one place here that touches the wall clock, and it
/// has to -- a date can only be turned into a delay by comparing it against
/// civil time. The budget itself stays on `Instant`.
fn retry_after_of(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let raw = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let when = chrono::DateTime::parse_from_rfc2822(raw)
        .map(|d| d.with_timezone(&chrono::Utc))
        .ok()
        .or_else(|| {
            // IMF-fixdate, the form RFC 9110 requires servers to send.
            chrono::NaiveDateTime::parse_from_str(raw, "%a, %d %b %Y %H:%M:%S GMT")
                .ok()
                .map(|n| n.and_utc())
        })?;
    Some(
        when.signed_duration_since(chrono::DateTime::<chrono::Utc>::from(
            taji_plugin::clock::system_now(),
        ))
        .to_std()
        .unwrap_or(Duration::ZERO),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store on a fresh login holding `tok-A`, its token endpoint
    /// ungranted until a test points it at a loopback.
    fn store() -> TokenStore {
        TokenStore::new(crate::test_login("tok-A"), reqwest::Client::new())
    }

    /// A token endpoint granting `access` for 20 minutes to every mint.
    async fn signin_granting(access: &str) -> wiremock::MockServer {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/token"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"access_token": access, "expires_in": 1200})),
            )
            .mount(&server)
            .await;
        server
    }

    /// Mount a token-endpoint stub that answers `first` once, then `then`.
    async fn mount_token_sequence(
        server: &wiremock::MockServer,
        first: wiremock::ResponseTemplate,
        then: wiremock::ResponseTemplate,
    ) {
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/token"))
            .respond_with(first)
            .up_to_n_times(1)
            .with_priority(1)
            .mount(server)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/token"))
            .respond_with(then)
            .with_priority(2)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_revoke_posts_the_refresh_token_to_the_revoke_endpoint() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/revoke"))
            .and(wiremock::matchers::body_json(
                serde_json::json!({"client_id": "id", "client_secret": "secret", "token": "refresh"}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        store().with_signin_base(server.uri()).revoke().await;
    }

    #[tokio::test]
    async fn a_token_is_reused_without_a_round_trip_until_the_refresh_margin_on_either_clock() {
        let lives = |secs| Expiry::after(Duration::from_secs(secs));
        for (case, held, posts, count) in [
            ("plenty of life", lives(1200), 0, 1),
            // Still valid, but a request could leave here fresh and arrive expired.
            ("inside the refresh margin", lives(60), 1, 2),
            // `Instant` stopped during a sleep, so it says 20 minutes remain.
            (
                "its wall-clock expiry passed in sleep",
                Expiry {
                    wall: taji_plugin::clock::system_now() - Duration::from_secs(60),
                    ..lives(1200)
                },
                1,
                2,
            ),
        ] {
            let server = signin_granting("tok-B").await;
            let mut s = store().with_signin_base(server.uri());
            *s.shared.current.lock().unwrap() = (1, Some(held));
            let got = s.token().await.expect(case);
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                posts,
                "{case}"
            );
            assert_eq!(got, count, "{case}");
        }
    }

    #[test]
    fn the_token_store_does_not_print_the_token() {
        let mut s = TokenStore::new(
            crate::test_login("SECRET-TOKEN-VALUE"),
            reqwest::Client::new(),
        );
        s.seed_for_test(Duration::from_secs(600));
        assert!(!format!("{s:?}").contains("SECRET-TOKEN-VALUE"));
    }

    #[tokio::test]
    async fn a_rejected_token_is_refreshed_once_only_while_current_and_never_resent() {
        for (case, rejected, granted, posts, want) in [
            // Count 0 was never on file: as if another caller refreshed between this one's 401 and its turn.
            ("no longer current", 0, "tok-B", 0, Some(1)),
            ("still current", 1, "tok-B", 1, Some(2)),
            ("still current, the same token granted", 1, "tok-A", 1, None),
        ] {
            let server = signin_granting(granted).await;
            let mut s = store().with_signin_base(server.uri());
            s.seed_for_test(Duration::from_secs(1200));
            let got = s.refresh_if_still(rejected).await.expect(case);
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                posts,
                "{case}"
            );
            assert_eq!(got, want, "{case}");
        }
    }

    /// Without the retry, a burst of 429s becomes a refusal to trade.
    #[tokio::test]
    async fn a_refresh_retries_a_throttle_its_budget_fits_and_never_a_refused_credential() {
        use wiremock::ResponseTemplate;
        let granted = ResponseTemplate::new(200)
            .set_body_json(serde_json::json!({"access_token": "tok-Z", "expires_in": 1200}));
        let fits = Duration::from_secs(2);
        for (case, budget, first, kind, says) in [
            (
                "a throttle, no budget",
                Duration::ZERO,
                ResponseTemplate::new(429),
                "Auth",
                "token endpoint returned 429 (0 bytes)",
            ),
            // Overrunning the budget would sleep the 3600 s: the test would hang, not pass.
            (
                "a throttle whose Retry-After outlasts the budget",
                fits,
                ResponseTemplate::new(429)
                    .insert_header("Retry-After", "3600")
                    .set_body_string("slow down"),
                "Auth",
                "token endpoint returned 429 (9 bytes)",
            ),
            (
                "a refused credential, the production budget to spend",
                DEFAULT_MINT_RETRY_BUDGET,
                ResponseTemplate::new(401),
                "SignIn",
                "token endpoint returned 401 (0 bytes)",
            ),
            (
                "a refused refresh token, in the vendor's words",
                DEFAULT_MINT_RETRY_BUDGET,
                ResponseTemplate::new(403).set_body_json(serde_json::json!({
                    "error": "invalid_grant",
                    "error_description": "Unknown or invalid refresh token."
                })),
                "SignIn",
                "token endpoint returned 403 (invalid_grant: Unknown or invalid refresh token.)",
            ),
        ] {
            eprintln!("case: {case}");
            let server = wiremock::MockServer::start().await;
            mount_token_sequence(&server, first, granted.clone()).await;
            let mut s = store()
                .with_retry_budget(budget)
                .with_signin_base(server.uri());
            let got = s.refresh().await;
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                1,
                "{case}: {got:?}"
            );
            let err = got.expect_err(case);
            let (is, words) = match &err {
                TsError::Auth(words) => ("Auth", words.as_str()),
                TsError::SignIn(words) => ("SignIn", words.as_str()),
                other => panic!("{case}: {other:?}"),
            };
            assert_eq!((is, words), (kind, says), "{case}");
            // The venue's log scrapers match on this exact text.
            assert_eq!(err.to_string(), format!("auth: {says}"), "{case}");
        }

        // One computed backoff, drawn from [0, MINT_BACKOFF_BASE] = [0, 1s], fits the budget whatever the jitter draws.
        let server = wiremock::MockServer::start().await;
        mount_token_sequence(&server, ResponseTemplate::new(429), granted).await;
        let mut s = store()
            .with_retry_budget(fits)
            .with_signin_base(server.uri());
        assert_eq!(s.refresh().await.unwrap(), 1);
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    /// An arm's six clients and a record's four arms mint from one sign-in: the
    /// clones of one store share its token, and a burst of them mints once.
    #[tokio::test]
    async fn clones_of_one_store_mint_once_between_them() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/oauth/token"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(100))
                    .set_body_json(
                        serde_json::json!({"access_token": "tok-S", "expires_in": 1200}),
                    ),
            )
            .mount(&server)
            .await;
        let mut s = store();
        s = s.with_signin_base(server.uri());
        let burst: Vec<_> = (0..6)
            .map(|_| {
                let mut one = s.clone();
                tokio::spawn(async move { one.token().await.unwrap() })
            })
            .collect();
        for one in burst {
            assert_eq!(one.await.unwrap(), 1);
        }
        assert_eq!(s.token().await.unwrap(), 1);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// A refresh answer carrying a new refresh token is sealed into the login,
    /// so the next mint sends it.
    #[tokio::test]
    async fn a_rotated_refresh_token_is_sent_at_the_next_mint() {
        let server = wiremock::MockServer::start().await;
        mount_token_sequence(
            &server,
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "tok-B", "refresh_token": "refresh-2", "expires_in": 1200
            })),
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"access_token": "tok-C", "expires_in": 1200})),
        )
        .await;
        let mut s = store().with_signin_base(server.uri());
        assert_eq!(s.refresh().await.unwrap(), 1);
        assert_eq!(s.refresh().await.unwrap(), 2);
        let sent: Vec<String> = (server.received_requests().await.unwrap().iter())
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .collect();
        assert!(sent[0].ends_with("&refresh_token=refresh"), "{}", sent[0]);
        assert!(sent[1].ends_with("&refresh_token=refresh-2"), "{}", sent[1]);
    }

    #[test]
    fn retry_after_is_read_in_both_forms_and_never_fails_loudly() {
        use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};

        let mut delay_seconds = HeaderMap::new();
        delay_seconds.insert(RETRY_AFTER, HeaderValue::from_static("120"));
        assert_eq!(
            retry_after_of(&delay_seconds),
            Some(Duration::from_secs(120))
        );

        let mut http_date = HeaderMap::new();
        let when = chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now())
            + chrono::Duration::seconds(90);
        http_date.insert(
            RETRY_AFTER,
            HeaderValue::from_str(&when.format("%a, %d %b %Y %H:%M:%S GMT").to_string()).unwrap(),
        );
        let parsed = retry_after_of(&http_date).expect("an HTTP-date Retry-After was not read");
        assert!(
            parsed > Duration::from_secs(60) && parsed <= Duration::from_secs(90),
            "HTTP-date delay came out at {parsed:?}"
        );

        // A date already in the past means "now", not an error.
        let mut past = HeaderMap::new();
        past.insert(
            RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2015 07:28:00 GMT"),
        );
        assert_eq!(retry_after_of(&past), Some(Duration::ZERO));

        // Absent and unparseable are both "no hint", never a mint failure.
        assert_eq!(retry_after_of(&HeaderMap::new()), None);
        let mut junk = HeaderMap::new();
        junk.insert(RETRY_AFTER, HeaderValue::from_static("soonish"));
        assert_eq!(retry_after_of(&junk), None);
    }

    #[test]
    fn full_jitter_stays_inside_the_computed_ceiling_and_is_not_constant() {
        // Full jitter, not fixed backoff: several stores mint from one
        // credential, and identical waits would re-form the herd every throttle.
        let draws: Vec<Duration> = (0..64).map(|_| backoff_with_full_jitter(1)).collect();
        assert!(draws.iter().all(|d| *d <= MINT_BACKOFF_BASE));
        assert!(
            draws.iter().any(|d| *d != draws[0]),
            "64 draws were identical -- the jitter is not random"
        );
        // Doubling, still capped.
        assert!(backoff_with_full_jitter(2) <= MINT_BACKOFF_BASE * 2);
        assert!(backoff_with_full_jitter(30) <= MINT_BACKOFF_MAX);
    }
}
