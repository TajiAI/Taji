//! OAuth on the user's own Individual app: the authorization code exchanged
//! once at link, then an access token refreshed unattended for the 7 days the
//! refresh token lives.
//!
//! The model is TradeStation's (`taji-tradestation/src/auth.rs`): the sign-in
//! is a host-admitted [`Login`] whose values this crate holds only as
//! markers; every store on one login shares its token state, its mint turn
//! (a burst of callers sends one POST), its budgets and its streamer; a
//! refresh 5 minutes before the access token dies, and a second try after a
//! 401 ([`TokenStore::refresh_if_still`]).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use reqwest::header::{ACCEPT, AUTHORIZATION};
use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::queue::Spend;

use crate::ratelimit::RateLimits;
use crate::stream::Slot;
use crate::{SchwabError, now_unix};

pub const AUTHORIZE_PATH: &str = "/v1/oauth/authorize";
pub const TOKEN_PATH: &str = "/v1/oauth/token";

/// Renew this long before the access token dies.
pub const REFRESH_MARGIN_SECS: i64 = 5 * 60;

/// The OAuth record's names (`taji_secrets::oauth::OAuthRecord`), as a login
/// holds them.
pub const CLIENT_ID: &str = "client_id";
pub const CLIENT_SECRET: &str = "client_secret";
pub const REFRESH_TOKEN: &str = "refresh_token";
pub const ACCESS_TOKEN: &str = "access_token";

/// The token answer's fields, moved into the login before the store reads it.
const SEALED: &[&str] = &["/access_token", "/refresh_token", "/id_token"];

/// A refresh that has not answered in 10 s will not.
const MINT_TIMEOUT: Duration = Duration::from_secs(10);

/// The refusals that mean the browser consent again: a dead refresh token
/// (`invalid_client` past its seven days, schwab-py's docs/auth.rst:188-193),
/// or one superseded by a newer sign-in.
const RELINK_WORDS: [&str; 3] = [
    "invalid_grant",
    "invalid_client",
    "refresh_token_authentication_error",
];

/// A token endpoint's client: never one that follows a redirect, which
/// would send the Basic credential and the form on.
fn token_http(timeout: Duration) -> reqwest::Client {
    taji_plugin::vendor::brokerage::http::order_client(timeout)
        .build()
        .expect("static client config")
}

/// `Basic base64(key:secret)`, whether those are values or a login's markers.
fn basic(key: &str, secret: &str) -> String {
    format!("Basic {}", B64.encode(format!("{key}:{secret}")))
}

/// A token endpoint's refusal: [`SchwabError::Relink`] when it names a dead
/// refresh token, else its status alone.
async fn refused(answer: reqwest::Response) -> SchwabError {
    let status = answer.status();
    match answer.text().await {
        Ok(text) if relink_refusal(&text) => SchwabError::Relink,
        Ok(_) => SchwabError::Auth(format!("token endpoint returned {}", status.as_u16())),
        Err(e) => SchwabError::Transport(e.without_url().to_string()),
    }
}

/// Whether a token refusal names a dead refresh token, at the outer level or
/// in the JSON its `error_description` nests (`400 Bad Request: {…}`).
fn relink_refusal(text: &str) -> bool {
    let Ok(outer) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let names = |value: &Value| {
        value["error"]
            .as_str()
            .is_some_and(|word| RELINK_WORDS.contains(&word))
    };
    let nested = outer["error_description"]
        .as_str()
        .and_then(|description| description.find('{').map(|at| &description[at..]))
        .and_then(|inner| serde_json::from_str::<Value>(inner).ok());
    names(&outer) || nested.as_ref().is_some_and(names)
}

/// `expires_in`, 1800 s when absent (the measured answer).
fn expires_in(body: &Value) -> i64 {
    body["expires_in"].as_i64().unwrap_or(1800)
}

/// What a send the login refused or could not make reads as: a refusal or a
/// failed connect left nothing on the wire, so it is a definite no; every
/// other failure may have been sent.
pub(crate) fn unsent(e: SendError) -> SchwabError {
    match e {
        e @ SendError::Refused(_) => SchwabError::Auth(e.to_string()),
        SendError::Wire(e) if e.is_connect() => SchwabError::NotSent(e.to_string()),
        e => SchwabError::Transport(e.to_string()),
    }
}

/// A login's access token as it stands: how many mints changed it, when it
/// dies, and the refusals a refresh met.
#[derive(Default)]
struct Held {
    count: u64,
    expires_at_unix: Option<i64>,
    /// A refresh came back [`SchwabError::Relink`]; nothing is sent again.
    relink: bool,
    /// A refresh answered a refresh token other than the one held, once.
    rotated: bool,
}

/// One login's token state, mint turn, budgets and streamer, which every
/// store and client on it shares.
struct Shared {
    label: String,
    /// Its place among the logins this process built a store on: an app's
    /// newest is the one [`rate_limits`], [`relink`] and [`rotated`] read.
    born: u64,
    held: Mutex<Held>,
    mint: tokio::sync::Mutex<()>,
    /// The token endpoint's pool, one per login, never a process's: a pool
    /// shared across runtimes keeps connections a finished runtime drove.
    http: reqwest::Client,
    limits: Arc<RateLimits>,
    /// A second login ends the first (`plugins/schwab/README.md`), so one per login.
    stream: Slot,
}

impl Shared {
    fn new(login: &Login) -> Self {
        static BORN: AtomicU64 = AtomicU64::new(0);
        Self {
            label: login.label().to_owned(),
            born: BORN.fetch_add(1, Ordering::Relaxed),
            held: Mutex::default(),
            mint: tokio::sync::Mutex::new(()),
            http: token_http(MINT_TIMEOUT),
            limits: Arc::default(),
            stream: Slot::default(),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Each login's [`Shared`], held weakly: it lives while a store on the login
/// does, so the login leaves the egress table with its last holder.
static LOGINS: LazyLock<Mutex<BTreeMap<LoginId, Weak<Shared>>>> = LazyLock::new(Mutex::default);

fn shared(login: &Login) -> Arc<Shared> {
    let mut all = LOGINS.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|_, one| one.strong_count() > 0);
    if let Some(one) = all.get(login.id()).and_then(Weak::upgrade) {
        return one;
    }
    let one = Arc::new(Shared::new(login));
    all.insert(login.id().clone(), Arc::downgrade(&one));
    one
}

/// Each app's newest login: a new sign-in on the same app (its client id's
/// last four, the label) supersedes the last, whose `relink` and `rotated`
/// must not linger.
fn newest() -> Vec<Arc<Shared>> {
    let all = LOGINS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut by_app: BTreeMap<String, Arc<Shared>> = BTreeMap::new();
    for one in all.values().filter_map(Weak::upgrade) {
        match by_app.get(&one.label) {
            Some(kept) if kept.born > one.born => {}
            _ => {
                by_app.insert(one.label.clone(), one);
            }
        }
    }
    by_app.into_values().collect()
}

/// The budgets every client of `login` draws on, the arm's and the hub's alike.
#[must_use]
pub fn limits(login: &Login) -> Arc<RateLimits> {
    shared(login).limits.clone()
}

/// Each app's newest login's budgets and its streamer's `stream` row, by its
/// label.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    (newest().into_iter())
        .map(|one| {
            let mut spend = one.limits.spend();
            spend.extend(one.stream.get().map(|stream| stream.spend()));
            (one.label.clone(), spend)
        })
        .collect()
}

/// Whether a refresh of an app's newest login was refused as dead: the
/// browser consent is owed (`taji-link schwab`).
#[must_use]
pub fn relink() -> bool {
    newest().iter().any(|one| one.held().relink)
}

/// Whether a refresh of an app's newest login answered a new refresh token.
#[must_use]
pub fn rotated() -> bool {
    newest().iter().any(|one| one.held().rotated)
}

/// A login's access token, held as a marker and renewed before it lapses.
/// Every store on one login shares it; a token is named by its count: how
/// many mints changed it.
#[derive(Clone)]
pub struct TokenStore {
    login: Login,
    base: String,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenStore")
            .field("login", &self.login)
            .field("relink", &self.relink())
            .finish_non_exhaustive()
    }
}

impl TokenStore {
    /// The token endpoint is on `base`.
    #[must_use]
    pub fn new(login: Login, base: &str) -> Self {
        Self {
            shared: shared(&login),
            login,
            base: base.trim_end_matches('/').to_string(),
        }
    }

    /// A store whose token state, budgets and streamer are its own, never
    /// among the logins [`rate_limits`], [`relink`] and [`rotated`] read: a
    /// link's check of a grant it may yet refuse.
    #[must_use]
    pub fn unlisted(login: Login, base: &str) -> Self {
        Self {
            shared: Arc::new(Shared::new(&login)),
            login,
            base: base.trim_end_matches('/').to_string(),
        }
    }

    /// The access token the login was admitted with, alive until
    /// `expires_at_unix`, is count 1.
    #[must_use]
    pub fn seeded(self, expires_at_unix: i64) -> Self {
        *self.shared.held() = Held {
            count: 1,
            expires_at_unix: Some(expires_at_unix),
            ..Held::default()
        };
        self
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

    /// Whether a refresh was refused as dead.
    #[must_use]
    pub fn relink(&self) -> bool {
        self.shared.held().relink
    }

    /// Whether a refresh answered a refresh token other than the one held.
    #[must_use]
    pub fn rotated(&self) -> bool {
        self.shared.held().rotated
    }

    pub(crate) fn stream(&self) -> &Slot {
        &self.shared.stream
    }

    fn fresh(&self) -> Option<u64> {
        let held = self.shared.held();
        (held.expires_at_unix)
            .filter(|expires| now_unix() + REFRESH_MARGIN_SECS < *expires)
            .map(|_| held.count)
    }

    /// The current access token's count, refreshed when absent or within
    /// [`REFRESH_MARGIN_SECS`] of dying.
    ///
    /// # Errors
    /// [`SchwabError::Relink`] once a refresh was refused as dead, else the
    /// refresh's own.
    pub async fn token(&self) -> Result<u64, SchwabError> {
        if let Some(count) = self.fresh() {
            return Ok(count);
        }
        let _turn = self.shared.mint.lock().await;
        if let Some(count) = self.fresh() {
            return Ok(count);
        }
        self.mint().await
    }

    /// Refresh after a 401, unless another store already replaced `rejected`.
    ///
    /// # Errors
    /// As [`TokenStore::token`].
    pub async fn refresh_if_still(&self, rejected: u64) -> Result<u64, SchwabError> {
        let _turn = self.shared.mint.lock().await;
        {
            let held = self.shared.held();
            if held.expires_at_unix.is_some() && held.count != rejected {
                return Ok(held.count);
            }
        }
        self.mint().await
    }

    /// One refresh grant, its values the login's markers; the answer's tokens
    /// are sealed into the login before anything here reads it. A rotated
    /// refresh token is the login's from then on, and the host's to keep; the
    /// 7 days do not move.
    async fn mint(&self) -> Result<u64, SchwabError> {
        if self.shared.held().relink {
            return Err(SchwabError::Relink);
        }
        let asked = now_unix();
        let refresh = self.login.secret(REFRESH_TOKEN).to_string();
        let request = (self.shared.http)
            .post(format!("{}{TOKEN_PATH}", self.base))
            .header(
                AUTHORIZATION,
                basic(
                    &self.login.secret(CLIENT_ID).to_string(),
                    &self.login.secret(CLIENT_SECRET).to_string(),
                ),
            )
            .header(ACCEPT, "application/json")
            .form(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)]);
        let answer = self.login.send(request).await.map_err(unsent)?;
        if !answer.status().is_success() {
            let err = refused(answer).await;
            if matches!(err, SchwabError::Relink) {
                log::warn!("schwab: the refresh token is dead; relink schwab (taji-link schwab)");
                self.shared.held().relink = true;
            }
            return Err(err);
        }
        let sealed = self.login.seal(answer, SEALED).await.map_err(unsent)?;
        if sealed.body.is_null() {
            return Err(SchwabError::Decode("the token answer is not JSON".into()));
        }
        let changed = |name: &str| {
            (sealed.fields.iter())
                .find(|(field, _)| field == name)
                .map(|(_, changed)| *changed)
        };
        let Some(minted) = changed(ACCESS_TOKEN) else {
            return Err(SchwabError::Decode(
                "the token answer has no access_token".into(),
            ));
        };
        let mut held = self.shared.held();
        if changed(REFRESH_TOKEN) == Some(true) && !held.rotated {
            log::info!("schwab: a refresh answered a new refresh token; holding it");
            held.rotated = true;
        }
        held.count += u64::from(minted);
        held.expires_at_unix = Some(asked + expires_in(&sealed.body));
        Ok(held.count)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use taji_plugin::vendor::brokerage::egress::harness::fixed;
    use wiremock::matchers::{body_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// `base64("test-key:test-secret")`.
    const BASIC: &str = "Basic dGVzdC1rZXk6dGVzdC1zZWNyZXQ=";

    /// A login of the test sign-in, holding `access` if given, toward 127.0.0.1.
    pub(crate) fn login(access: Option<&str>) -> Login {
        let mut fields = vec![
            (CLIENT_ID, "test-key"),
            (CLIENT_SECRET, "test-secret"),
            (REFRESH_TOKEN, "test-refresh"),
        ];
        fields.extend(access.map(|access| (ACCESS_TOKEN, access)));
        fixed("schwab", &[CLIENT_ID, REFRESH_TOKEN], &fields).1
    }

    fn store(server: &MockServer) -> TokenStore {
        TokenStore::new(login(None), &server.uri())
    }

    /// A store holding `test-access` until `expires_at_unix`.
    fn seeded(server: &MockServer, expires_at_unix: i64) -> TokenStore {
        TokenStore::new(login(Some("test-access")), &server.uri()).seeded(expires_at_unix)
    }

    fn tokens(access: &str, refresh: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "expires_in": 1800,
            "token_type": "Bearer",
            "scope": "api",
            "refresh_token": refresh,
            "access_token": access,
            "id_token": "test-id",
        }))
    }

    /// The bearer a GET to `server` carried, swapped by the login.
    async fn bearer_sent(store: &TokenStore, server: &MockServer) -> String {
        Mock::given(method("GET"))
            .and(path("/echo"))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;
        let request = reqwest::Client::new()
            .get(format!("{}/echo", server.uri()))
            .header(AUTHORIZATION, store.bearer());
        store.login().send(request).await.expect("sent");
        let heard = server.received_requests().await.expect("recorded");
        let echo = heard
            .iter()
            .rfind(|r| r.url.path() == "/echo")
            .expect("heard");
        echo.headers[AUTHORIZATION].to_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn a_refresh_mints_once_for_every_store_on_a_login() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(header("Authorization", BASIC))
            .and(body_string(
                "grant_type=refresh_token&refresh_token=test-refresh",
            ))
            .respond_with(tokens("test-access-2", "test-refresh"))
            .expect(1)
            .mount(&server)
            .await;
        let a = store(&server);
        let b = TokenStore::new(a.login().clone(), &server.uri());
        let (one, two) = tokio::join!(a.token(), b.token());
        assert_eq!((one.unwrap(), two.unwrap()), (1, 1));
        assert!(!a.rotated(), "the same refresh token is no rotation");
        assert_eq!(bearer_sent(&b, &server).await, "Bearer test-access-2");
    }

    #[tokio::test]
    async fn a_token_inside_the_margin_is_refreshed_and_a_fresh_one_is_not() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(tokens("test-access-2", "test-refresh"))
            .expect(1)
            .mount(&server)
            .await;
        let fresh = seeded(&server, now_unix() + 1200);
        assert_eq!(fresh.token().await.unwrap(), 1);
        assert_eq!(bearer_sent(&fresh, &server).await, "Bearer test-access");
        let dying = seeded(&server, now_unix() + 200);
        assert_eq!(dying.token().await.unwrap(), 2);
        assert_eq!(bearer_sent(&dying, &server).await, "Bearer test-access-2");
    }

    #[tokio::test]
    async fn a_rotated_refresh_token_replaces_the_held_one() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string(
                "grant_type=refresh_token&refresh_token=test-refresh-2",
            ))
            .respond_with(tokens("test-access-3", "test-refresh-2"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string(
                "grant_type=refresh_token&refresh_token=test-refresh",
            ))
            .respond_with(tokens("test-access-2", "test-refresh-2"))
            .expect(1)
            .mount(&server)
            .await;
        let store = store(&server);
        assert!(!store.rotated());
        assert_eq!(store.token().await.unwrap(), 1);
        assert!(store.rotated());
        assert_eq!(store.refresh_if_still(1).await.unwrap(), 2);
        assert_eq!(bearer_sent(&store, &server).await, "Bearer test-access-3");
    }

    #[tokio::test]
    async fn a_401_refreshes_once_for_the_token_it_rejected() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(tokens("test-access-2", "test-refresh"))
            .expect(1)
            .mount(&server)
            .await;
        let store = seeded(&server, now_unix() + 1200);
        assert_eq!(store.refresh_if_still(1).await.unwrap(), 2);
        // A second caller rejected on the old token takes the new one.
        assert_eq!(store.refresh_if_still(1).await.unwrap(), 2);
        assert_eq!(bearer_sent(&store, &server).await, "Bearer test-access-2");
    }

    /// schwaby's measured answer to a dead refresh token, Schwabdev's
    /// superseded one, and schwab-py's past seven days.
    #[tokio::test]
    async fn a_dead_refresh_token_is_relink_and_nothing_is_sent_again() {
        for body in [
            r#"{"error":"invalid_client","error_description":"refresh token invalid"}"#,
            r#"{"error":"unsupported_token_type","error_description":"400 Bad Request: {\"error_description\":\"Refresh token is invalid, expired or revoked\",\"error\":\"invalid_grant\"}"}"#,
            r#"{"error":"unsupported_token_type","error_description":"400 Bad Request: {\"error\":\"refresh_token_authentication_error\"}"}"#,
            r#"{"error":"invalid_grant"}"#,
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(TOKEN_PATH))
                .respond_with(ResponseTemplate::new(400).set_body_string(body))
                .expect(1)
                .mount(&server)
                .await;
            let store = store(&server);
            let err = store.token().await.unwrap_err();
            assert!(matches!(err, SchwabError::Relink), "{body}");
            assert_eq!(
                err.to_string(),
                "token refresh failed: relink schwab (taji-link schwab)"
            );
            assert!(store.relink());
            assert!(matches!(store.token().await, Err(SchwabError::Relink)));
        }
    }

    #[test]
    fn another_refusal_is_not_relink() {
        assert!(!relink_refusal(r#"{"error":"server_error"}"#));
        assert!(!relink_refusal("not json"));
        assert!(!relink_refusal(
            r#"{"error":"x","error_description":"400 Bad Request: {not json"}"#
        ));
    }

    #[test]
    fn no_credential_reaches_a_formatted_value() {
        let store = TokenStore::new(login(Some("test-access")), "http://x").seeded(1);
        let shown = format!("{store:?} {}", store.bearer());
        for value in ["test-key", "test-secret", "test-refresh", "test-access"] {
            assert!(!shown.contains(value), "{shown}");
        }
    }

    #[test]
    fn a_send_error_that_may_have_left_is_never_read_as_unsent() {
        let closed = tokio_tungstenite::tungstenite::Error::ConnectionClosed;
        let err = unsent(SendError::Socket(closed));
        assert!(matches!(err, SchwabError::Transport(_)), "got {err:?}");
        let err = unsent(SendError::Refused("schwab: not granted".into()));
        assert!(matches!(err, SchwabError::Auth(_)), "got {err:?}");
    }
}
