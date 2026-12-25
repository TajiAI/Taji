//! One access token per process and login: `accesstokenrequest`, renewed
//! before it dies, and the bearer every call carries. The login is the
//! host's `egress::Login`: every value leaves as a marker it substitutes, and
//! the tokens a sign-in or renewal answers are sealed into it before this
//! reads the answer. A penalty answer is an error, never a result; a 429 or
//! captcha lockout holds every call locally for an hour, in memory and in the
//! hold file, and a relink ends a 429's. A 401, 408 or 5xx drops the token
//! only when `GET /auth/me` on it fails too. Every request is admitted on the
//! user's budget, and a login or renew on this machine's /24 ones, before it
//! leaves; a login a write needs is admitted as the write is, so only the
//! venue's own hold stops it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use taji_plugin::vendor::brokerage::number;
use taji_plugin::vendor::brokerage::queue::{self, Admitted, Budget, Charge, Kind, Spend};

use crate::TradovateError;

/// The vault record's fields as the host admits them, a typed login's words
/// named as `accesstokenrequest` takes them.
pub const NAME: &str = "name";
pub const PASSWORD: &str = "password";
/// The API key's id.
pub const CID: &str = "cid";
pub const SEC: &str = "sec";
/// Minted once and kept across relinks: live 401s on `placeOrder` are mostly
/// a device id that moved (V:Access).
pub const DEVICE_ID: &str = "device_id";
/// The fields a sign-in or renewal answer is sealed into the login as.
pub const ACCESS_TOKEN: &str = "accessToken";
pub const MD_ACCESS_TOKEN: &str = "mdAccessToken";
const SEALED: &[&str] = &["/accessToken", "/mdAccessToken"];

/// The token lives 80 minutes (partner docs; measured 2026-10-02); renew
/// inside the last 15 of its `expirationTime`.
const RENEW_BEFORE: SignedDuration = SignedDuration::from_mins(15);
/// A failed renew's wait when the venue names none: its documented back-off.
const RENEW_RETRY: SignedDuration = SignedDuration::from_secs(15);
/// The longest `p-time` a read's login waits out: the link verb blocks its
/// caller and the held-token lock stays taken through the sleep.
const PENALTY_MAX_SECS: u64 = 60;
/// How long a write waits for a sign-in, and the longest `p-time` inside it:
/// the write that follows still fits its call (`broker::CALL_BUDGET`).
const WRITE_SIGN_IN: Duration = Duration::from_secs(3);
const WRITE_PENALTY_MAX_SECS: u64 = 2;
/// A 429 or captcha locks the user out for an hour, restarted by any call.
const HOLD: SignedDuration = SignedDuration::from_hours(1);
const LOGIN: &str = "/auth/accesstokenrequest";
const RENEW: &str = "/auth/renewaccesstoken";
const ME: &str = "/auth/me";
/// Under the 600–900 s both hosts close an idle connection after
/// (`plugins/tradovate/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(30);
/// An order write that has not answered in 4 s: inside the call's budget
/// (`broker::CALL_BUDGET`), which stadium's `VENUE_CALL_WAIT` bounds.
const WRITE_TIMEOUT: Duration = Duration::from_secs(4);
const HOUR: Duration = Duration::from_secs(3600);

/// The /24 subnet's login, renew and sync budgets: every login on this
/// machine shares them. Failed logins alone count (`accesstokenrequest` 5/h).
#[derive(Clone)]
struct Subnet {
    login: Arc<Budget>,
    renew: Arc<Budget>,
    sync: Arc<Budget>,
}

static SUBNET: LazyLock<Subnet> = LazyLock::new(Subnet::new);

impl Subnet {
    fn new() -> Self {
        Self {
            login: Budget::new("tradovate-accesstokenrequest", 5, HOUR).failed_only(),
            renew: Budget::new("tradovate-renewaccesstoken", 15, HOUR),
            sync: Budget::new("tradovate-syncrequest", 300, HOUR),
        }
    }

    fn spend(&self) -> Vec<Spend> {
        vec![
            (self.login.spend()).as_scope("login", &["account"]),
            (self.renew.spend()).as_scope("renew", &["account"]),
            (self.sync.spend()).as_scope("sync", &["orders"]),
        ]
    }

    /// The process's; a test's session gets its own, since tests share the process.
    fn shared() -> Self {
        if cfg!(test) {
            Self::new()
        } else {
            SUBNET.clone()
        }
    }
}

type Result<T> = std::result::Result<T, TradovateError>;

/// Each live session's user budget by its login's label, and the subnet's
/// login and renew budgets as `process` once any is live.
#[must_use]
pub fn rate_limits() -> Vec<(String, Vec<Spend>)> {
    let mut all: Vec<(String, Vec<Spend>)> = (sessions().iter().flatten())
        .filter_map(|(_, (live, _))| live.upgrade())
        .map(|session| (session.login.label().to_string(), session.spend()))
        .collect();
    if !all.is_empty() {
        all.push(("process".to_string(), SUBNET.spend()));
    }
    all
}

/// The token a login holds: its value is in the login's table alone.
#[derive(Clone, Copy)]
struct Token {
    /// Which mint this is: equal serials are one token.
    serial: u64,
    expires: Timestamp,
    user_id: i64,
}

/// The token held, how many mints have changed it, and when a failed renew
/// may be sent again.
#[derive(Default)]
struct Tokens {
    held: Option<Token>,
    minted: u64,
    renew_after: Option<Timestamp>,
}

/// A running lockout: until when, and whether a captcha (else a 429) began it.
#[derive(Clone, Copy)]
struct Lockout {
    until: Timestamp,
    captcha: bool,
}

/// What one login on one host keeps between the sessions built on it: no
/// value, only the token's serial and expiry, the lockout and the budgets.
struct State {
    http: reqwest::Client,
    tokens: tokio::sync::Mutex<Tokens>,
    /// No call leaves before its end; mirrored in `hold_file`.
    lockout: Mutex<Option<Lockout>>,
    hold_file: Option<PathBuf>,
    /// The user's 5,000 an hour; the documented minute and second rows equal
    /// it, so they never refuse first.
    user: Arc<Budget>,
    /// Held by a penalty: this login's on this host alone.
    signing: Arc<Budget>,
    subnet: Subnet,
}

/// A login on one host and the token it holds.
pub struct Session {
    base: String,
    login: Login,
    state: Arc<State>,
}

/// Every login's session on each host, while a holder keeps it, and its
/// state for the process: a link's check and the arm it boots share one
/// token, since each login may evict another of the user's two.
static SESSIONS: Mutex<Option<Sessions>> = Mutex::new(None);

type Sessions = HashMap<(String, LoginId), (Weak<Session>, Arc<State>)>;

fn sessions() -> std::sync::MutexGuard<'static, Option<Sessions>> {
    SESSIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Session {
    /// The process's session for `login` on `base`, on the token a session
    /// of it before held. `hold_file` keeps a lockout across restarts: a
    /// future one is honoured, an expired one removed.
    #[must_use]
    pub fn shared(base: &str, login: Login, hold_file: Option<PathBuf>) -> Arc<Self> {
        let mut sessions = sessions();
        let sessions = sessions.get_or_insert_with(HashMap::new);
        let key = (base.to_string(), login.id().clone());
        let state = match sessions.get(&key) {
            Some((live, state)) => match live.upgrade() {
                Some(live) => return live,
                None => state.clone(),
            },
            None => Arc::new(State {
                http: taji_plugin::vendor::brokerage::http::order_client(TIMEOUT)
                    .build()
                    .expect("a client with a timeout builds"),
                tokens: tokio::sync::Mutex::default(),
                lockout: Mutex::new(hold_file.as_deref().and_then(read_hold)),
                hold_file,
                user: Budget::new("tradovate-user", 5000, HOUR),
                signing: Budget::unlimited("tradovate-login"),
                subnet: Subnet::shared(),
            }),
        };
        let session = Arc::new(Self {
            base: base.to_string(),
            login,
            state: state.clone(),
        });
        sessions.insert(key, (Arc::downgrade(&session), state));
        session
    }

    /// `login`'s session while a holder (a bound arm, a link's check) keeps
    /// it; never one this builds.
    #[must_use]
    pub fn of(login: &Login) -> Option<Arc<Self>> {
        (sessions().iter().flatten())
            .filter(|((_, id), _)| id == login.id())
            .find_map(|(_, (live, _))| live.upgrade())
    }

    /// The user's budget and what it serves: every call.
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        vec![(self.state.user.spend()).as_scope("user", &["orders", "account", "quotes"])]
    }

    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The login every call and the sync socket send through.
    #[must_use]
    pub fn login(&self) -> &Login {
        &self.login
    }

    pub async fn user_id(&self) -> Result<i64> {
        Ok(self.token(Kind::Read).await?.user_id)
    }

    /// The token held, renewed or signed in for as a `kind`: a write waits
    /// [`WRITE_SIGN_IN`] for one, and then never left.
    async fn token(&self, kind: Kind) -> Result<Token> {
        match kind {
            Kind::Read => self.live_token(kind).await,
            Kind::Write => tokio::time::timeout(WRITE_SIGN_IN, self.live_token(kind))
                .await
                .unwrap_or_else(|_| {
                    Err(TradovateError::Connect(format!(
                        "no sign-in in {} s",
                        WRITE_SIGN_IN.as_secs()
                    )))
                }),
        }
    }

    async fn live_token(&self, kind: Kind) -> Result<Token> {
        let mut tokens = self.state.tokens.lock().await;
        let now = taji_plugin::clock::now();
        let token = match tokens.held.take() {
            Some(t) if t.expires.duration_since(now) > RENEW_BEFORE => t,
            Some(t) if t.expires > now && tokens.renew_after.is_some_and(|at| at > now) => t,
            Some(t) if t.expires > now => match self.renew(&mut tokens.minted).await {
                Ok(renewed) => renewed,
                // A fresh login spends one of the user's two sessions: only
                // when the venue refused the token.
                Err(e @ (TradovateError::Http { status: 401, .. } | TradovateError::Shape(_))) => {
                    log::warn!("tradovate: renew refused ({e}); one fresh login");
                    self.sign_in(kind, &mut tokens.minted).await?
                }
                // The token still lives: calls carry it, and renew waits out
                // the venue's wait, since retrying inside `p-time` lengthens it.
                Err(e) => {
                    log::warn!("tradovate: renew failed ({e}); the held token serves on");
                    let wait = e.wait_secs().map_or(RENEW_RETRY, |s| {
                        SignedDuration::from_secs(i64::try_from(s).unwrap_or(i64::MAX))
                    });
                    tokens.renew_after = Some(now.checked_add(wait).unwrap_or(t.expires));
                    t
                }
            },
            _ => self.sign_in(kind, &mut tokens.minted).await?,
        };
        tokens.held = Some(token);
        Ok(token)
    }

    /// One login for a `kind`, retried once after `p-time` with its ticket when
    /// its wait is at most [`PENALTY_MAX_SECS`], a write's
    /// [`WRITE_PENALTY_MAX_SECS`]. A penalty not waited out here holds this
    /// login until it ends: one sent inside it lengthens it.
    async fn sign_in(&self, kind: Kind, minted: &mut u64) -> Result<Token> {
        let l = &self.login;
        let mut body = json!({
            "name": l.secret(NAME),
            "password": l.secret(PASSWORD),
            "appId": "Taji",
            "appVersion": env!("CARGO_PKG_VERSION"),
            "deviceId": l.secret(DEVICE_ID),
            "cid": l.secret(CID),
            "sec": l.secret(SEC),
        });
        let most = match kind {
            Kind::Read => PENALTY_MAX_SECS,
            Kind::Write => WRITE_PENALTY_MAX_SECS,
        };
        loop {
            let answer = self.login_once(kind, &body).await?;
            let Some(ticket) = self.held_on_captcha(penalty(&answer.body))? else {
                return token_of(&answer, minted);
            };
            let wait = answer.body["p-time"].as_u64().unwrap_or(0);
            if wait > most || !body["p-ticket"].is_null() {
                (self.state.signing).hold(tokio::time::Instant::now() + Duration::from_secs(wait));
                return Err(TradovateError::Penalized(wait));
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            body["p-ticket"] = ticket;
        }
    }

    /// One `accesstokenrequest`, charged to the user and, when it fails, to
    /// the subnet's five an hour.
    async fn login_once(&self, kind: Kind, body: &Value) -> Result<Answer> {
        let admitted = self.admit(
            kind,
            vec![
                Charge::one(&self.state.user),
                Charge::one(&self.state.subnet.login),
                Charge::one(&self.state.signing),
            ],
        )?;
        let request = self.state.http.post(self.url(LOGIN)).json(body);
        let answer = self.exchange(LOGIN, request, SEALED).await;
        let token = answer.as_ref().is_ok_and(|a| {
            penalty(&a.body).is_ok_and(|ticket| ticket.is_none()) && token_of(a, &mut 0).is_ok()
        });
        admitted.settle(!token);
        answer
    }

    async fn renew(&self, minted: &mut u64) -> Result<Token> {
        let charges = vec![
            Charge::one(&self.state.user),
            Charge::one(&self.state.subnet.renew),
        ];
        let request = self.bearer(self.state.http.get(self.url(RENEW)));
        let answer = self
            .send(RENEW, charges, Kind::Read, request, SEALED)
            .await?;
        token_of(&answer, minted)
    }

    /// One `user/syncrequest`, on the subnet's 300 an hour and behind any
    /// lockout.
    pub(crate) fn admit_sync(&self) -> Result<()> {
        self.admit(Kind::Read, vec![Charge::one(&self.state.subnet.sync)])
            .map(drop)
    }

    /// Open or hold the connection to this session's host: `GET /auth/me` on
    /// the token held, on the user's budget. Never logs in, since a login
    /// spends one of the user's two sessions: with no live token it sends
    /// nothing. A failure is logged at debug.
    pub async fn warm(&self) {
        let token = self.state.tokens.lock().await.held;
        let Some(token) = token.filter(|t| t.expires > taji_plugin::clock::now()) else {
            return;
        };
        let request = self.bearer(self.state.http.get(self.url(ME)));
        if let Err(e) = self.authed(ME, Kind::Read, token.serial, request).await {
            log::debug!("tradovate: warm: {e}");
        }
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        self.get_as(path, Kind::Read).await
    }

    /// A read a write makes is `Kind::Write`, charged into the budget's debt
    /// like the write: a spent read budget never stops one halfway.
    pub async fn get_as(&self, path: &str, kind: Kind) -> Result<Value> {
        let token = self.token(kind).await?;
        let request = self.bearer(self.state.http.get(self.url(path)));
        self.authed(path, kind, token.serial, request).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.post_as(path, Kind::Read, body).await
    }

    /// An order write (`placeorder`, `placeoso`, `placeoco`, `modifyorder`,
    /// `cancelorder`): admitted into the user budget's debt, refused only by
    /// a hold.
    pub async fn post_write(&self, path: &str, body: &Value) -> Result<Value> {
        self.post_as(path, Kind::Write, body).await
    }

    async fn post_as(&self, path: &str, kind: Kind, body: &Value) -> Result<Value> {
        let token = match self.token(kind).await {
            // The login failed, so the write never left.
            Err(
                e @ (TradovateError::Denied(_)
                | TradovateError::Http { .. }
                | TradovateError::Transport(_)
                | TradovateError::Shape(_)),
            ) if kind == Kind::Write => return Err(TradovateError::Connect(e.to_string())),
            token => token?,
        };
        let mut request = self.bearer(self.state.http.post(self.url(path))).json(body);
        if kind == Kind::Write {
            request = request.timeout(WRITE_TIMEOUT);
        }
        self.authed(path, kind, token.serial, request).await
    }

    /// `request` carrying the access token's marker.
    fn bearer(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request.bearer_auth(self.login.secret(ACCESS_TOKEN))
    }

    /// A 401, 408 or 5xx is the token's death when another login closed the
    /// session, or the call's alone (Tradovate answers 401 for business
    /// refusals): one `GET /auth/me` on the token decides. It is dropped
    /// when that fails too and it is still the one `serial` read, so the
    /// next call logs in once however many calls carried it; a renewal
    /// between the read and the send leaves the renewed token held.
    async fn authed(
        &self,
        path: &str,
        kind: Kind,
        serial: u64,
        request: reqwest::RequestBuilder,
    ) -> Result<Value> {
        let answer = self.unprobed(path, kind, request).await;
        if matches!(answer, Err(TradovateError::Http { status, .. })
            if status == 401 || status == 408 || status >= 500)
        {
            let mut tokens = self.state.tokens.lock().await;
            if !tokens.held.is_some_and(|t| t.serial == serial) {
                return answer;
            }
            let dead = path == ME || {
                let probe = self.bearer(self.state.http.get(self.url(ME)));
                let probed = self.unprobed(ME, kind, probe).await;
                matches!(probed, Err(TradovateError::Http { .. }))
            };
            if dead {
                tokens.held = None;
            }
        }
        answer
    }

    /// One call on the user's budget, its token fault unexamined.
    async fn unprobed(
        &self,
        path: &str,
        kind: Kind,
        request: reqwest::RequestBuilder,
    ) -> Result<Value> {
        self.send(
            path,
            vec![Charge::one(&self.state.user)],
            kind,
            request,
            &[],
        )
        .await
        .map(|answer| answer.body)
    }

    /// A link's check of this login: a 429's lockout ends and its token is
    /// dropped, since a fresh login is how a session another login closed
    /// comes back. A captcha's stands: a login inside it is refused again.
    pub async fn relink(&self) {
        let mut tokens = self.state.tokens.lock().await;
        let mut lockout = self.state.lockout.lock().expect("never poisoned");
        if lockout.is_some_and(|l| !l.captcha && l.until > taji_plugin::clock::now()) {
            tokens.held = None;
            self.end(&mut lockout);
        }
    }

    /// The hold file outranks every budget; then all of `charges` or none.
    fn admit(&self, kind: Kind, charges: Vec<Charge>) -> Result<Admitted> {
        if let Some(Lockout { until, captcha }) = self.lockout() {
            return Err(TradovateError::Held { until, captcha });
        }
        queue::admit(kind, charges).map_err(TradovateError::Budget)
    }

    /// [`Self::exchange`] for every call but the login, admitted on
    /// `charges`: a `p-ticket` answer was not handled, so it is the error,
    /// never retried.
    async fn send(
        &self,
        path: &str,
        charges: Vec<Charge>,
        kind: Kind,
        request: reqwest::RequestBuilder,
        sealed: &[&str],
    ) -> Result<Answer> {
        let admitted = self.admit(kind, charges)?;
        let answer = self.exchange(path, request, sealed).await;
        admitted.settle(answer.is_err());
        let answer = answer?;
        if self.held_on_captcha(penalty(&answer.body))?.is_some() {
            return Err(TradovateError::Penalized(
                answer.body["p-time"].as_u64().unwrap_or(0),
            ));
        }
        Ok(answer)
    }

    /// The one send, through the login, behind [`Self::admit`]; a success's
    /// fields at `sealed` are moved into the login before its answer is read.
    /// No error carries the body: one can hold a token or an account number.
    /// A refusal keeps the venue's `errorText` alone. A 429 or 423 starts a
    /// lockout.
    async fn exchange(
        &self,
        path: &str,
        request: reqwest::RequestBuilder,
        sealed: &[&str],
    ) -> Result<Answer> {
        let response = self.login.send(request).await.map_err(unsent)?;
        let status = response.status();
        // The captcha's lock: a retry carried no solved captcha.
        if status.as_u16() == 423 {
            self.lock_out(true);
            return Err(TradovateError::Captcha);
        }
        if !status.is_success() {
            let text = response
                .text()
                .await
                .map_err(|e| TradovateError::Transport(e.without_url().to_string()))?;
            if status.as_u16() == 429 {
                self.hold();
            }
            let said = serde_json::from_str::<Value>(&text).ok();
            return Err(TradovateError::Http {
                status: status.as_u16(),
                text: said
                    .as_ref()
                    .and_then(|v| v["errorText"].as_str())
                    .map(str::to_string),
            });
        }
        if sealed.is_empty() {
            let text = response
                .text()
                .await
                .map_err(|e| TradovateError::Transport(e.without_url().to_string()))?;
            self.release();
            // serde's error names the line and column, never the text.
            let body = serde_json::from_str(&text)
                .map_err(|e| TradovateError::Shape(format!("{path}: {e}")))?;
            return Ok(Answer { body, access: None });
        }
        let sealed = self.login.seal(response, sealed).await.map_err(unread)?;
        self.release();
        if let Some(e) = sealed.unreadable {
            return Err(TradovateError::Shape(format!("{path}: {e}")));
        }
        if sealed.body.is_null() {
            return Err(TradovateError::Shape(format!("{path}: null")));
        }
        let access = (sealed.fields.iter())
            .find(|(name, _)| name == ACCESS_TOKEN)
            .map(|(_, changed)| *changed);
        Ok(Answer {
            body: sealed.body,
            access,
        })
    }

    fn lockout(&self) -> Option<Lockout> {
        let lockout = *self.state.lockout.lock().expect("never poisoned");
        lockout.filter(|l| l.until > taji_plugin::clock::now())
    }

    /// Lock every call out for an hour: a REST or socket 429.
    pub(crate) fn hold(&self) {
        self.lock_out(false);
    }

    fn lock_out(&self, captcha: bool) {
        let until = taji_plugin::clock::now() + HOLD;
        *self.state.lockout.lock().expect("never poisoned") = Some(Lockout { until, captcha });
        if let Some(file) = &self.state.hold_file {
            let written = file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| {
                    let record = json!({"until": until.to_string(), "captcha": captcha});
                    std::fs::write(file, record.to_string())
                });
            if let Err(e) = written {
                log::warn!("tradovate: hold file not written ({e})");
            }
        }
    }

    /// The first answer after a lockout ran out ends it; one that left
    /// before a lockout began does not.
    fn release(&self) {
        let mut lockout = self.state.lockout.lock().expect("never poisoned");
        if lockout.is_some_and(|l| l.until <= taji_plugin::clock::now()) {
            self.end(&mut lockout);
        }
    }

    fn end(&self, lockout: &mut Option<Lockout>) {
        *lockout = None;
        if let Some(file) = &self.state.hold_file {
            let _ = std::fs::remove_file(file);
        }
    }

    fn held_on_captcha<T>(&self, answer: Result<T>) -> Result<T> {
        if matches!(answer, Err(TradovateError::Captcha)) {
            self.lock_out(true);
        }
        answer
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// An answer, its sealed fields gone; `access` whether a new access token was
/// sealed, where one was.
struct Answer {
    body: Value,
    access: Option<bool>,
}

/// A login's send error as this crate's: a refusal left nothing, so it is
/// unsent; any other may follow bytes that left.
fn unsent(e: SendError) -> TradovateError {
    match e {
        SendError::Wire(e) if e.is_connect() => TradovateError::Connect(e.to_string()),
        SendError::Wire(e) => TradovateError::Transport(e.to_string()),
        e @ SendError::Refused(_) => TradovateError::Connect(e.to_string()),
        other => TradovateError::Transport(other.to_string()),
    }
}

/// A seal's failure: the request it reads had left.
fn unread(e: SendError) -> TradovateError {
    TradovateError::Transport(e.to_string())
}

/// The ticket of a penalised answer, `None` for any other; a captcha is the
/// error itself.
fn penalty(answer: &Value) -> Result<Option<Value>> {
    if answer["p-captcha"].as_bool() == Some(true) {
        return Err(TradovateError::Captcha);
    }
    Ok(answer.get("p-ticket").cloned())
}

/// The lockout a hold file records, if still running; an expired file is
/// removed.
fn read_hold(file: &std::path::Path) -> Option<Lockout> {
    let record = serde_json::from_str::<Value>(&std::fs::read_to_string(file).ok()?).ok()?;
    let until: Timestamp = record["until"].as_str()?.parse().ok()?;
    if until > taji_plugin::clock::now() {
        let captcha = record["captcha"].as_bool() == Some(true);
        return Some(Lockout { until, captcha });
    }
    let _ = std::fs::remove_file(file);
    None
}

/// The token a sealed answer minted, its serial one past `minted` when the
/// access token changed.
fn token_of(answer: &Answer, minted: &mut u64) -> Result<Token> {
    let body = &answer.body;
    if let Some(text) = body["errorText"].as_str().filter(|t| !t.is_empty()) {
        return Err(TradovateError::Denied(text.to_string()));
    }
    let shape = || TradovateError::Shape("no accessToken, expirationTime and userId".into());
    let changed = answer.access.ok_or_else(shape)?;
    let expires = body["expirationTime"]
        .as_str()
        .and_then(|at| at.parse().ok())
        .ok_or_else(shape)?;
    let user_id = body["userId"].as_i64().ok_or_else(shape)?;
    *minted += u64::from(changed);
    Ok(Token {
        serial: *minted,
        expires,
        user_id,
    })
}

/// One account the login lists: `name` is its number, the `accountSpec` an
/// order names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub name: String,
    /// `accountType`, lowercased.
    pub kind: String,
}

/// The login's active accounts: the link's validation and the arm's lookup.
pub async fn accounts(session: &Session) -> Result<Vec<Account>> {
    let listed = session.get("/account/list").await?;
    let rows = listed
        .as_array()
        .ok_or_else(|| TradovateError::Shape("/account/list: not a list".into()))?;
    Ok(rows
        .iter()
        .filter(|row| row["active"].as_bool() != Some(false))
        .filter_map(|row| {
            // A path carries the id as others carry the number, so an error or a log line may name it.
            let id = row["id"].as_i64()?;
            number::know(&id.to_string());
            Some(Account {
                id,
                name: row["name"].as_str()?.to_string(),
                kind: row["accountType"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase(),
            })
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zeroize::Zeroizing;

    /// A login of `name` and `password` over a table of its own, granted the
    /// loopback, its access token revealed for the assertions here and its
    /// name for a link's hold file.
    pub(crate) fn login(name: &str, password: &str) -> Login {
        let value = |v: &str| Zeroizing::new(v.to_owned());
        Egress::new().admit(Grant {
            plugin: "tradovate",
            record: "tradovate",
            identity: &[NAME, PASSWORD, CID, SEC, DEVICE_ID],
            fields: vec![
                (NAME, value(name)),
                (PASSWORD, value(password)),
                (CID, value("7")),
                (SEC, value("s")),
                (DEVICE_ID, value("d")),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[ACCESS_TOKEN, NAME],
        })
    }

    /// The access token `session` holds, signing in or renewing first as a
    /// call would.
    pub(crate) async fn token(session: &Session) -> Result<String> {
        session.user_id().await?;
        Ok(session
            .login
            .reveal(ACCESS_TOKEN)
            .expect("held")
            .to_string())
    }

    pub(crate) fn token_json(access: &str, lives: SignedDuration) -> Value {
        json!({
            "accessToken": access,
            "userStatus": "Active",
            "hasLive": false,
            "expirationTime": (taji_plugin::clock::now() + lives).to_string(),
            "userId": 812345,
            "name": "u",
        })
    }

    /// An `Account` with every required field.
    pub(crate) fn account_row(id: i64, name: &str, active: bool) -> Value {
        json!({
            "id": id, "name": name, "userId": 812345, "accountType": "Customer",
            "active": active, "clearingHouseId": 2, "riskCategoryId": 2,
            "autoLiqProfileId": 2, "marginAccountType": "Speculator",
            "legalStatus": "Individual", "timestamp": "2026-09-30T14:00:00Z",
        })
    }

    /// Spends `session`'s user read budget: a read on it is refused until it frees.
    pub(crate) fn spend_reads(session: &Session) {
        while queue::admit(Kind::Read, vec![Charge::one(&session.state.user)]).is_ok() {}
    }

    pub(crate) fn spend_syncs(session: &Session) {
        while queue::admit(Kind::Read, vec![Charge::one(&session.state.subnet.sync)]).is_ok() {}
    }

    /// A session on `server` whose login answers `access`, living 90 minutes.
    pub(crate) async fn session_on(server: &MockServer, access: &str) -> Arc<Session> {
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(token_json(access, SignedDuration::from_mins(90))),
            )
            .mount(server)
            .await;
        Session::shared(&format!("{}/v1", server.uri()), login("u", "p"), None)
    }

    /// Only a refusal left nothing; a socket's failure may follow bytes
    /// that left, so an order on it is never read as unsent.
    #[test]
    fn a_send_error_other_than_a_refusal_is_never_read_as_unsent() {
        use taji_plugin::vendor::brokerage::BrokerageError as B;
        let closed = tokio_tungstenite::tungstenite::Error::ConnectionClosed;
        let lost = unsent(SendError::Socket(closed));
        assert!(matches!(lost, TradovateError::Transport(_)), "{lost:?}");
        assert!(matches!(B::from(lost), B::Network(_)));
        let refused = unsent(SendError::Refused("a host it is not granted".into()));
        assert!(matches!(B::from(refused), B::NotSent(_)));
        let unsealed = unread(SendError::Refused("a field it cannot seal".into()));
        assert!(
            matches!(B::from(unsealed), B::Network(_)),
            "a seal follows a send"
        );
    }

    #[tokio::test]
    async fn every_scope_answers_with_its_draws() {
        let server = MockServer::start().await;
        let session = session_on(&server, "t1").await;
        let user = session.spend();
        assert_eq!((user[0].name.as_str(), user[0].quota), ("user", Some(5000)));
        let subnet = session.state.subnet.spend();
        assert_eq!(subnet[0].basis, queue::Basis::FailedOnly);
        assert_eq!(subnet[1].name, "renew");
        let all = rate_limits();
        assert!(all.iter().any(|(login, _)| login == "u"), "{all:?}");
        assert!(all.iter().any(|(login, _)| login == "process"));
    }

    #[tokio::test]
    async fn warm_never_logs_in_and_sends_only_auth_me() {
        let server = MockServer::start().await;
        let session = session_on(&server, "t1").await;
        Mock::given(method("GET"))
            .and(path("/v1/auth/me"))
            .and(header("Authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        let sent = || async {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|r| format!("{} {}", r.method, r.url.path()))
                .collect::<Vec<_>>()
        };
        session.warm().await;
        assert!(sent().await.is_empty(), "no token held: nothing sent");
        token(&session).await.unwrap();
        session.warm().await;
        assert_eq!(
            sent().await,
            ["POST /v1/auth/accesstokenrequest", "GET /v1/auth/me"]
        );
    }

    #[tokio::test]
    async fn a_login_carries_the_record_and_the_bearer_rides_every_call() {
        let server = MockServer::start().await;
        let login = login("u", "p");
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .and(body_partial_json(json!({
                "name": "u", "password": "p", "appId": "Taji", "cid": "7", "sec": "s",
                "deviceId": "d",
                "appVersion": env!("CARGO_PKG_VERSION"),
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(token_json("t1", SignedDuration::from_mins(90))),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                account_row(1, "DEMO0000000", true),
                account_row(2, "DEMO7654321", false),
            ])))
            .expect(2)
            .mount(&server)
            .await;
        let session = Session::shared(&format!("{}/v1", server.uri()), login.clone(), None);
        let listed = accounts(&session).await.unwrap();
        assert_eq!(
            listed,
            vec![Account {
                id: 1,
                name: "DEMO0000000".into(),
                kind: "customer".into()
            }]
        );
        assert_eq!(session.user_id().await.unwrap(), 812345);
        // The same login is the same session: no second token.
        let again = Session::shared(&format!("{}/v1", server.uri()), login, None);
        assert!(Arc::ptr_eq(&session, &again));
        accounts(&again).await.unwrap();
    }

    #[tokio::test]
    async fn a_sign_in_that_mints_no_token_says_why_and_shows_nothing_more() {
        for (case, answer, why, hidden) in [
            (
                "not JSON: serde's line and column",
                ResponseTemplate::new(200).set_body_string("<html>down</html>"),
                (|e: &TradovateError| {
                    matches!(e, TradovateError::Shape(m)
                        if m.starts_with("/auth/accesstokenrequest: ") && m.contains("line 1 column 1"))
                }) as fn(&TradovateError) -> bool,
                "down",
            ),
            (
                "a wrong login: Tradovate's words",
                ResponseTemplate::new(200).set_body_json(json!({
                    "errorText": "Incorrect username or password. Please try again."
                })),
                (|e: &TradovateError| matches!(e, TradovateError::Denied(t) if t.starts_with("Incorrect")))
                    as fn(&TradovateError) -> bool,
                "\"p\"",
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(answer)
                .mount(&server)
                .await;
            let session = Session::shared(&format!("{}/v1", server.uri()), login("u", "p"), None);
            let err = token(&session).await.unwrap_err();
            assert!(why(&err), "{case}: {err:?}");
            assert!(!err.to_string().contains(hidden), "{case}: {err}");
        }
    }

    /// A session on `server` whose login answers `access` living `lives`,
    /// `expect` times.
    async fn session_living(
        server: &MockServer,
        access: &str,
        lives: SignedDuration,
        expect: u64,
    ) -> Arc<Session> {
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(token_json(access, lives)))
            .expect(expect)
            .mount(server)
            .await;
        session_with_hold(server, None)
    }

    /// A penalised or failed renew leaves the old token living, and a fresh
    /// login would spend one of the user's two sessions: calls carry on with
    /// it, and renew waits out `p-time` (or its back-off) rather than
    /// lengthening it.
    #[tokio::test]
    async fn a_token_in_its_last_fifteen_minutes_is_renewed_once_and_only_a_401_logs_in_again() {
        for (case, renewal, sign_ins, held) in [
            (
                "renewed",
                ResponseTemplate::new(200)
                    .set_body_json(token_json("t2", SignedDuration::from_mins(90))),
                1,
                &["t1", "t2", "t2"][..],
            ),
            ("refused", ResponseTemplate::new(401), 2, &["t1", "t1"][..]),
            (
                "penalised",
                ResponseTemplate::new(200).set_body_json(json!({"p-ticket": "tk", "p-time": 30})),
                1,
                &["t1", "t1", "t1"][..],
            ),
            (
                "down",
                ResponseTemplate::new(503),
                1,
                &["t1", "t1", "t1"][..],
            ),
        ] {
            let server = MockServer::start().await;
            let session =
                session_living(&server, "t1", SignedDuration::from_mins(10), sign_ins).await;
            Mock::given(method("GET"))
                .and(path("/v1/auth/renewaccesstoken"))
                .and(header("authorization", "Bearer t1"))
                .respond_with(renewal)
                .expect(1)
                .named(case)
                .mount(&server)
                .await;
            for want in held {
                assert_eq!(token(&session).await.unwrap(), *want, "{case}");
            }
            assert_eq!(logins(&server).await as u64, sign_ins, "{case}");
        }
    }

    /// Two calls carried `t1` and both got a 401: the first drops it, and the
    /// second, answered after the next login, keeps that login's token.
    #[tokio::test]
    async fn concurrent_401s_on_one_token_log_in_once() {
        let server = MockServer::start().await;
        for access in ["t1", "t2", "t3"] {
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(token_json(access, SignedDuration::from_mins(90))),
                )
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/v1/auth/me"))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let (arrives, mut arrival) =
            Arrives::new(ResponseTemplate::new(401).set_delay(Duration::from_millis(500)));
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .and(header("authorization", "Bearer t1"))
            .respond_with(arrives)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/list"))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let session = session_with_hold(&server, None);
        assert_eq!(token(&session).await.unwrap(), "t1");
        let slow = {
            let session = session.clone();
            tokio::spawn(async move { session.get("/order/list").await })
        };
        arrived(&mut arrival).await;
        assert!(session.get("/fill/list").await.is_err());
        assert_eq!(token(&session).await.unwrap(), "t2");
        assert!(slow.await.unwrap().is_err());
        assert_eq!(token(&session).await.unwrap(), "t2");
        let logins = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/v1/auth/accesstokenrequest")
            .count();
        assert_eq!(logins, 2);
    }

    #[tokio::test]
    async fn a_sixth_failed_login_in_an_hour_is_refused_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "errorText": "Incorrect username or password. Please try again."
            })))
            .expect(5)
            .mount(&server)
            .await;
        let session = session_with_hold(&server, None);
        for _ in 0..5 {
            assert!(matches!(
                token(&session).await,
                Err(TradovateError::Denied(_))
            ));
        }
        let Err(TradovateError::Budget(held)) = token(&session).await else {
            panic!("refused");
        };
        assert_eq!(held.budget, "tradovate-accesstokenrequest");
        assert!(matches!(
            taji_plugin::vendor::brokerage::BrokerageError::from(TradovateError::Budget(held)),
            taji_plugin::vendor::brokerage::BrokerageError::RateLimited { .. }
        ));
    }

    #[tokio::test]
    async fn a_read_over_the_user_budget_is_refused_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(0)
            .mount(&server)
            .await;
        let session = session_on(&server, "t1").await;
        token(&session).await.unwrap();
        spend_reads(&session);
        let Err(TradovateError::Budget(held)) = session.get("/order/list").await else {
            panic!("refused");
        };
        assert_eq!(held.budget, "tradovate-user");
    }

    /// A sign-in waits its penalty out and is sent again with the ticket; a call is not, nor a
    /// sign-in penalised for over a minute or asked for a captcha.
    #[tokio::test]
    async fn a_short_penalty_at_sign_in_alone_is_retried_and_once_with_its_ticket() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .and(body_partial_json(json!({"p-ticket": "tk"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(token_json("t1", SignedDuration::from_mins(90))),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"p-ticket": "tk", "p-time": 0})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let session = Session::shared(&format!("{}/v1", server.uri()), login("u", "p"), None);
        assert_eq!(token(&session).await.unwrap(), "t1");
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"p-ticket": "tk", "p-time": 12})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert!(matches!(
            session.get("/order/list").await,
            Err(TradovateError::Penalized(12))
        ));

        // Over a minute: refused at once, never slept through or retried.
        let long = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"p-ticket": "tk", "p-time": 61})),
            )
            .expect(1)
            .mount(&long)
            .await;
        let session = Session::shared(&format!("{}/v1", long.uri()), login("u", "p"), None);
        assert!(matches!(
            token(&session).await,
            Err(TradovateError::Penalized(61))
        ));

        let captcha = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"p-ticket": "tk", "p-time": 0, "p-captcha": true})),
            )
            .expect(1)
            .mount(&captcha)
            .await;
        let session = Session::shared(&format!("{}/v1", captcha.uri()), login("u", "p"), None);
        assert!(matches!(
            token(&session).await,
            Err(TradovateError::Captcha)
        ));
    }

    /// The venue lengthens a penalty for a login sent inside it: one not waited out answers at
    /// once and stops every login until it ends, a write's too.
    #[tokio::test]
    async fn no_login_leaves_inside_a_penalty_not_waited_out() {
        for (kind, secs) in [(Kind::Write, 15), (Kind::Read, 61)] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"p-ticket": "tk", "p-time": secs})),
                )
                .mount(&server)
                .await;
            let session = session_with_hold(&server, None);
            let first = session
                .post_as("/order/cancelorder", kind, &json!({}))
                .await;
            assert!(
                matches!(first, Err(TradovateError::Penalized(s)) if s == secs),
                "{kind:?}: {first:?}"
            );
            for next in [Kind::Write, Kind::Read] {
                let held = session
                    .post_as("/order/cancelorder", next, &json!({}))
                    .await;
                assert!(
                    matches!(&held, Err(e @ TradovateError::Budget(_)) if e.wait_secs() <= Some(secs)),
                    "{next:?} after {kind:?}: {held:?}"
                );
            }
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        }
    }

    fn session_with_hold(server: &MockServer, hold: Option<PathBuf>) -> Arc<Session> {
        Session::shared(&format!("{}/v1", server.uri()), login("u", "p"), hold)
    }

    /// A 423 is the captcha's lock on a retry that carried no solved captcha
    /// (partner docs, Error handling): the hour's hold, as `p-captcha`.
    #[tokio::test]
    async fn a_captcha_at_sign_in_holds_every_call_and_the_hold_outlives_the_session() {
        for (case, answer) in [
            (
                "p-captcha",
                ResponseTemplate::new(200)
                    .set_body_json(json!({"p-ticket": "tk", "p-time": 0, "p-captcha": true})),
            ),
            ("a 423", ResponseTemplate::new(423)),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(answer)
                .expect(1)
                .named(case)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("venue-holds").join("tradovate-x.json");
            let session = session_with_hold(&server, Some(file.clone()));
            let first = token(&session).await;
            assert!(
                matches!(first, Err(TradovateError::Captcha)),
                "{case}: {first:?}"
            );
            let next = token(&session).await;
            assert!(
                matches!(next, Err(TradovateError::Held { captcha: true, .. })),
                "{case}: {next:?}"
            );
            assert_eq!(server.received_requests().await.unwrap().len(), 1, "{case}");
            assert!(file.exists(), "{case}");
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(
                !text.contains("\"u\"") && !text.contains("\"p\""),
                "{case}: {text}"
            );

            // A new session on a new key reads the file: still held, nothing sent.
            let again = Session::shared(
                &format!("{}/v1", server.uri()),
                login("u2", "p"),
                Some(file),
            );
            let held = token(&again).await;
            assert!(
                matches!(held, Err(TradovateError::Held { .. })),
                "{case}, a new session: {held:?}"
            );
            assert_eq!(server.received_requests().await.unwrap().len(), 1, "{case}");
        }
    }

    #[tokio::test]
    async fn an_expired_hold_file_is_ignored_removed_and_a_call_after_it_clears_the_hold() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hold.json");
        std::fs::write(&file, r#"{"until": "2020-01-01T00:00:00Z"}"#).unwrap();
        let session = session_with_hold(&server, Some(file.clone()));
        assert!(!file.exists());
        drop(session);

        // A hold that runs out is deleted by the first success after it.
        let until = taji_plugin::clock::now() + HOLD;
        std::fs::write(&file, json!({"until": until.to_string()}).to_string()).unwrap();
        let session = Session::shared(
            &format!("{}/v1", server.uri()),
            login("u3", "p"),
            Some(file.clone()),
        );
        Mock::given(method("POST"))
            .and(path("/v1/auth/accesstokenrequest"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(token_json("t1", SignedDuration::from_mins(90))),
            )
            .mount(&server)
            .await;
        assert!(matches!(
            token(&session).await,
            Err(TradovateError::Held { .. })
        ));
        assert!(file.exists());
        // The hold runs out; the call after it is the one that clears it.
        *session.state.lockout.lock().unwrap() = Some(Lockout {
            until: taji_plugin::clock::now(),
            captcha: false,
        });
        assert_eq!(token(&session).await.unwrap(), "t1");
        assert!(!file.exists());
    }

    /// Answers its template and tells its receiver of each call, as it
    /// arrives: before the template's delay.
    struct Arrives(ResponseTemplate, tokio::sync::mpsc::UnboundedSender<()>);

    impl Arrives {
        fn new(answer: ResponseTemplate) -> (Self, tokio::sync::mpsc::UnboundedReceiver<()>) {
            let (arrived, arrival) = tokio::sync::mpsc::unbounded_channel();
            (Arrives(answer, arrived), arrival)
        }
    }

    impl wiremock::Respond for Arrives {
        fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
            let _ = self.1.send(());
            self.0.clone()
        }
    }

    /// Waits until an [`Arrives`] heard a call: in flight, whatever its delay.
    async fn arrived(arrival: &mut tokio::sync::mpsc::UnboundedReceiver<()>) {
        tokio::time::timeout(Duration::from_secs(60), arrival.recv())
            .await
            .expect("the call reached the server");
    }

    /// The logins `server` received.
    async fn logins(server: &MockServer) -> usize {
        (server.received_requests().await.unwrap().iter())
            .filter(|r| r.url.path() == "/v1/auth/accesstokenrequest")
            .count()
    }

    /// Another login closed the session, so its token answers 5xx or 408: one
    /// `GET /auth/me` on it fails too, and the next call signs in once. No
    /// hold: nothing here was a rate limit.
    #[tokio::test]
    async fn a_5xx_or_408_that_auth_me_confirms_signs_in_once_and_holds_nothing() {
        for status in [500, 408] {
            let server = MockServer::start().await;
            for access in ["t1", "t2"] {
                Mock::given(method("POST"))
                    .and(path("/v1/auth/accesstokenrequest"))
                    .respond_with(
                        ResponseTemplate::new(200)
                            .set_body_json(token_json(access, SignedDuration::from_mins(90))),
                    )
                    .up_to_n_times(1)
                    .mount(&server)
                    .await;
            }
            for route in ["/v1/order/list", "/v1/auth/me"] {
                Mock::given(method("GET"))
                    .and(path(route))
                    .and(header("authorization", "Bearer t1"))
                    .respond_with(ResponseTemplate::new(status))
                    .mount(&server)
                    .await;
            }
            Mock::given(method("GET"))
                .and(path("/v1/order/list"))
                .and(header("authorization", "Bearer t2"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("hold.json");
            let session = session_with_hold(&server, Some(file.clone()));
            assert!(matches!(
                session.get("/order/list").await,
                Err(TradovateError::Http { status: s, .. }) if s == status
            ));
            assert_eq!(session.get("/order/list").await.unwrap(), json!([]));
            assert_eq!(logins(&server).await, 2, "{status}");
            assert!(!file.exists(), "{status}");
        }
    }

    /// A reply in flight when another call drew the 429 does not end the
    /// hour: only the first answer after it ran out does.
    #[tokio::test]
    async fn a_success_in_flight_when_a_429_lands_leaves_the_hold() {
        let server = MockServer::start().await;
        let (arrives, mut arrival) = Arrives::new(
            ResponseTemplate::new(200)
                .set_body_json(json!([]))
                .set_delay(Duration::from_millis(500)),
        );
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .respond_with(arrives)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/list"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        let session = session_on(&server, "t1").await;
        token(&session).await.unwrap();
        let slow = {
            let session = session.clone();
            tokio::spawn(async move { session.get("/order/list").await })
        };
        arrived(&mut arrival).await;
        assert!(matches!(
            session.get("/fill/list").await,
            Err(TradovateError::Http { status: 429, .. })
        ));
        assert!(slow.await.unwrap().is_ok());
        assert!(matches!(
            session.get("/fill/list").await,
            Err(TradovateError::Held { .. })
        ));
    }

    /// A 429 holds every call for an hour, nothing sent, and says both of its
    /// causes; a relink of the same login ends it and signs in again: a fresh
    /// login is how a session another login closed comes back.
    #[tokio::test]
    async fn a_429_holds_every_call_for_an_hour_names_both_causes_and_a_relink_ends_it() {
        let server = MockServer::start().await;
        for access in ["t1", "t2"] {
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(token_json(access, SignedDuration::from_mins(90))),
                )
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/v1/order/list"))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .and(header("authorization", "Bearer t2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([account_row(
                1,
                "DEMO0000000",
                true
            )])))
            .mount(&server)
            .await;
        let base = format!("{}/v1", server.uri());
        let home = tempfile::tempdir().unwrap();
        let file = crate::link::hold(home.path(), &base, "u");
        let login = login("u", "p");
        let session = Session::shared(&base, login.clone(), Some(file.clone()));
        assert!(matches!(
            session.get("/order/list").await,
            Err(TradovateError::Http { status: 429, .. })
        ));
        let calls = server.received_requests().await.unwrap().len();
        let held = session.get("/order/list").await.unwrap_err();
        let nearly = taji_plugin::clock::now() + SignedDuration::from_mins(59);
        assert!(
            matches!(held, TradovateError::Held { until, .. } if until > nearly),
            "{held:?}"
        );
        assert!(matches!(
            session.post("/order/cancelorder", &json!({})).await,
            Err(TradovateError::Held { .. })
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), calls);
        let said = held.to_string();
        assert!(
            said.contains("hourly request limit") && said.contains("another Tradovate login"),
            "{said}"
        );
        assert!(file.exists());

        let listed = crate::link::accounts(&login, &base, home.path())
            .await
            .unwrap();
        assert_eq!(
            listed,
            [("DEMO0000000".to_string(), "customer".to_string())]
        );
        assert!(!file.exists());
        assert_eq!(accounts(&session).await.unwrap().len(), 1);
        assert_eq!(logins(&server).await, 2);
    }

    /// An error keeps the venue's `errorText` alone, and an account's id in its path, once
    /// listed, is masked to its last four.
    #[tokio::test]
    async fn no_error_carries_the_answer_body_or_a_listed_accounts_whole_id() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([account_row(
                8_123_456,
                "DEMO1112223",
                true
            )])))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/order/deps"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>down</html>"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/account/list"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"accessToken": "SECRET-tok", "name": "DEMO0000000""#),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fill/list"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "errorText": "Access is denied", "accessToken": "SECRET-tok",
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/position/list"))
            .respond_with(ResponseTemplate::new(500).set_body_string("SECRET-tok"))
            .mount(&server)
            .await;
        let session = session_on(&server, "t1").await;
        accounts(&session).await.unwrap();
        let by_id = (session.get("/order/deps?masterid=8123456").await).unwrap_err();
        let by_id = by_id.to_string();
        let masked = taji_brokerage::number::masked(&by_id);
        assert!(masked.contains("/order/deps?masterid=****3456"), "{masked}");

        let garbled = accounts(&session).await.unwrap_err().to_string();
        assert!(
            garbled.starts_with("unexpected answer: /account/list: "),
            "{garbled}"
        );
        let errors = [
            garbled,
            session.get("/fill/list").await.unwrap_err().to_string(),
            session.get("/position/list").await.unwrap_err().to_string(),
        ];
        assert_eq!(errors[1], "tradovate 400: Access is denied");
        assert_eq!(errors[2], "tradovate 500");
        for e in errors {
            assert!(!e.contains("SECRET") && !e.contains("DEMO0000000"), "{e}");
        }
    }

    /// Tradovate penalises the demo login for over a minute. The live login, on its own host, is
    /// not penalised: its cancel signs in and goes.
    #[tokio::test]
    async fn a_penalty_on_the_demo_login_stops_no_live_cancel() {
        let (demo_host, live_host) = (MockServer::start().await, MockServer::start().await);
        for (host, answer) in [
            (&demo_host, json!({"p-ticket": "tk", "p-time": 61})),
            (&live_host, token_json("t1", SignedDuration::from_mins(90))),
        ] {
            Mock::given(method("POST"))
                .and(path("/v1/auth/accesstokenrequest"))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .mount(host)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/v1/order/cancelorder"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"commandId": 1})))
            .mount(&live_host)
            .await;
        // One process, one [`Subnet`], as [`Subnet::shared`] gives outside a test.
        let subnet = Subnet::new();
        let on = |host: &MockServer, name: &str| Session {
            base: format!("{}/v1", host.uri()),
            login: login(name, "p"),
            state: Arc::new(State {
                http: taji_plugin::vendor::brokerage::http::order_client(TIMEOUT)
                    .build()
                    .unwrap(),
                tokens: tokio::sync::Mutex::default(),
                lockout: Mutex::new(None),
                hold_file: None,
                user: Budget::new("tradovate-user", 5000, HOUR),
                signing: Budget::unlimited("tradovate-login"),
                subnet: subnet.clone(),
            }),
        };
        let (demo, live) = (on(&demo_host, "demo"), on(&live_host, "live"));
        let pass = demo.get("/order/list").await;
        assert!(
            matches!(pass, Err(TradovateError::Penalized(61))),
            "{pass:?}"
        );
        let cancel = live
            .post_write("/order/cancelorder", &json!({"orderId": 1}))
            .await;
        assert!(cancel.is_ok(), "{cancel:?}");
    }
}
