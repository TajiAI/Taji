//! `WebClient`: the one place the web credential goes on the wire, and the
//! fence around it.
//!
//! The credential is the pair Robinhood's web login mints: a refresh token and
//! the device token that grant is bound to. It can do anything on the account,
//! so what it may do here is Taji's to bound: [`fence`] admits the token grant
//! (`POST oauth2/token/`) and a `GET` on a market-data path of [`READS`], and
//! [`fence_socket`] the md socket alone. Everything else is refused before a
//! byte leaves, a request that never reaches the network. Redirects are not
//! followed, so an answer cannot move a request off the fence.
//!
//! The pair is the client's [`Login`]: every request, the socket's upgrade and
//! the dxLink `AUTH` frame carry its markers, which the host's table swaps for
//! values toward the hosts it granted. The refresh token is single-use and
//! rotates on every grant: the grant's answer is sealed into the login before
//! anything reads it, so the rotated token is the login's, and the host's to
//! keep, before the new access token is used, because the one it replaced is
//! dead the instant the grant returns. One lock spans the grant, so two callers
//! never spend the chain twice. A grant refused as spent (a 401, or
//! `invalid_grant`) marks the chain spent: nothing is posted again, and only a
//! new browser link repairs it.
//!
//! Every `GET` is admitted on the login's one set, `rh-web-data`, one past
//! it refused unsent; a 429 holds the set for the `Retry-After` it names and the reads
//! meanwhile are refused unsent. The md socket holds the login's `Cap` of one,
//! a guard and no usage row: every symbol rides it.
//!
//! A future's md spelling names its exchange (`/MNQZ26:XCME`), which only the
//! arsenal product read states: [`WebClient::futures_product`] reads it once
//! per root and holds it for the process, [`WebClient::exchange_of`] the held.
//!
//! The socket's upgrade is the web app's, as its 2026-11-04 HAR shows.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use reqwest::{Method, Url};
use serde_json::Value;
use taji_plugin::vendor::brokerage::BrokerageError;
use taji_plugin::vendor::brokerage::egress::{self, Login, Secret, SendError};
use taji_plugin::vendor::brokerage::queue::{self, Budget, Cap, Charge, Kind, Spend};
use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;

pub const API_BASE: &str = "https://api.robinhood.com";
pub const NUMMUS_BASE: &str = "https://nummus.robinhood.com";
/// The news feed's host, the web app's (`feed/instrument/<id>/`).
pub const DORA_BASE: &str = "https://dora.robinhood.com";
/// The md socket the web app reads.
pub const MD_SOCKET: &str = "wss://api.robinhood.com/marketdata/streaming/legend/v2/";

/// The hosts the login reaches: the md socket is on `api`'s.
pub const HOSTS: &[&str] = &[
    "api.robinhood.com",
    "nummus.robinhood.com",
    "dora.robinhood.com",
];

/// The login's fields beside the captured pair's
/// ([`taji_plugin::vendor::captured`]): the access token each grant seals,
/// and the dxLink token each streaming-token read seals.
pub const ACCESS_TOKEN: &str = "access_token";
pub const DXLINK_TOKEN: &str = "token";

/// Robinhood's own web client id: a public constant of the login page, and the
/// only client this refresh grant is issued to, as the web app's grant posts it
/// (its network requests, the HARs of 2026-11-04 and 2026-11-05).
const CLIENT_ID: &str = "c82SH0WZOsabOXGP2sxqcj34FxkvfnWRZBKlBjFS";

/// The version header the web app sent on every request (the HARs of 2026-11-04
/// and 2026-11-05).
const API_VERSION: &str = "1.431.4";

/// The access token's asked life in seconds; the venue answers about 8.5 days.
const EXPIRES_IN: &str = "734000";

/// Re-mint this far ahead of the access token's stated expiry.
const REFRESH_SKEW_SECS: i64 = 24 * 60 * 60;

/// A streaming token is re-fetched at this share of its `ttl_ms`.
const STREAM_TOKEN_SHARE: f64 = 0.8;

/// Robinhood documents no REST limit; the highest rate measured clean
/// (32/s: 480 sent, 480 answered 200, none 429, no rate headers), its ceiling unknown.
const GETS_PER_SECOND: u32 = 32;

/// What a 429 naming no `Retry-After` holds the set.
const UNNAMED_HOLD_MS: u64 = 1_000;

const TIMEOUT: Duration = Duration::from_secs(20);

/// The socket's whole upgrade, the handshake's frames after it its caller's.
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);

/// `agent.robinhood.com` drops by 240 s (`plugins/robinhood-agentic/README.md`);
/// `api.robinhood.com`'s own idle close is unmeasured.
pub const WARM_EVERY: Duration = Duration::from_secs(120);

/// The one non-`GET`: the refresh grant.
const GRANT: &str = "oauth2/token/";

/// The streaming token's path.
pub const STREAM_TOKEN: &str = "marketdata/token/v1/";

/// Every futures root, one unpaginated page.
pub const FUTURES_PRODUCTS: &str = "arsenal/v1/futures/products";

/// A root's listed contracts; `productIds=` is the one query that answers,
/// the bare path and the singular key 400.
pub const FUTURES_CONTRACTS: &str = "arsenal/v1/futures/contracts";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Host {
    Api,
    Nummus,
    Dora,
}

/// Every path a `GET` may name, per host, `*` one segment: the market-data
/// reads the web app asks, and nothing under an account, order,
/// position or transfer path. The `arsenal` ones carry no trailing
/// slash, as the 2026-11-04 HAR sends them.
const READS: &[(Host, &str)] = &[
    (Host::Api, STREAM_TOKEN),
    (Host::Api, "marketdata/quotes/"),
    (Host::Api, "marketdata/options/"),
    (Host::Api, "marketdata/forex/quotes/"),
    (Host::Api, "marketdata/indexes/values/v1/"),
    (Host::Api, "marketdata/earnings/"),
    (Host::Api, "marketdata/fundamentals/*/"),
    (Host::Api, "instruments/"),
    (Host::Api, "indexes/"),
    (Host::Api, "options/chains/"),
    (Host::Api, "options/instruments/"),
    (Host::Api, FUTURES_PRODUCTS),
    (Host::Api, FUTURES_CONTRACTS),
    (Host::Nummus, "currency_pairs/"),
    (Host::Dora, "feed/instrument/*/"),
];

/// Where each host is: the vendor's, or a test server's.
#[derive(Debug, Clone)]
struct Bases {
    api: Url,
    nummus: Url,
    dora: Url,
    socket: Url,
}

impl Bases {
    fn vendor() -> Self {
        Self {
            api: Url::parse(API_BASE).expect("a constant URL"),
            nummus: Url::parse(NUMMUS_BASE).expect("a constant URL"),
            dora: Url::parse(DORA_BASE).expect("a constant URL"),
            socket: Url::parse(MD_SOCKET).expect("a constant URL"),
        }
    }

    fn hosts(&self, url: &Url) -> Vec<Host> {
        [
            (Host::Api, &self.api),
            (Host::Nummus, &self.nummus),
            (Host::Dora, &self.dora),
        ]
        .into_iter()
        .filter(|(_, base)| same_origin(base, url))
        .map(|(host, _)| host)
        .collect()
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// A wildcard segment: a symbol or an id, never a traversal or an escape.
fn plain_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Whether `path` (no leading `/`) is `pattern`, segment for segment.
fn matches(pattern: &str, path: &str) -> bool {
    let (want, got): (Vec<&str>, Vec<&str>) =
        (pattern.split('/').collect(), path.split('/').collect());
    want.len() == got.len()
        && want
            .iter()
            .zip(&got)
            .all(|(w, g)| if *w == "*" { plain_segment(g) } else { w == g })
}

/// `url` as a request this client may send with `method`: the grant, or a
/// `GET` on a [`READS`] path of its host, with no credentials in the URL.
///
/// # Errors
/// [`BrokerageError::Unsupported`] for anything else.
fn fence(bases: &Bases, method: &Method, url: &str) -> Result<Url, BrokerageError> {
    let refused =
        || BrokerageError::Unsupported(format!("robinhood-web refuses {method} {}", named(url)));
    let parsed = Url::parse(url).map_err(|_| refused())?;
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return Err(refused());
    }
    let path = parsed.path().trim_start_matches('/');
    let hosts = bases.hosts(&parsed);
    let admitted = if *method == Method::POST {
        hosts.contains(&Host::Api) && path == GRANT && parsed.query().is_none()
    } else {
        *method == Method::GET
            && READS
                .iter()
                .any(|(host, pattern)| hosts.contains(host) && matches(pattern, path))
    };
    admitted.then_some(parsed).ok_or_else(refused)
}

/// `url` as the md socket, the one socket this client opens.
///
/// # Errors
/// [`BrokerageError::Unsupported`] for any other.
fn fence_socket(bases: &Bases, url: &str) -> Result<Url, BrokerageError> {
    Url::parse(url)
        .ok()
        .filter(|parsed| same_origin(&bases.socket, parsed) && parsed.path() == bases.socket.path())
        .ok_or_else(|| {
            BrokerageError::Unsupported(format!("robinhood-web refuses the socket {}", named(url)))
        })
}

/// `url` as an error may name it: scheme, host and path, never a query or
/// userinfo, which can carry a token.
fn named(url: &str) -> String {
    Url::parse(url).map_or_else(
        |_| "an unparseable url".to_string(),
        |parsed| {
            let host = parsed.host_str().unwrap_or_default();
            let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}://{host}{port}{}", parsed.scheme(), parsed.path())
        },
    )
}

/// What the client knows of the access token its login holds, never its value.
struct Minted {
    held: bool,
    /// Unix seconds the access token dies at; `None` while unstated.
    expires_at: Option<i64>,
}

impl Minted {
    fn fresh(&self) -> bool {
        self.held
            && self.expires_at.is_none_or(|at| {
                taji_plugin::clock::now().as_second() < at.saturating_sub(REFRESH_SKEW_SECS)
            })
    }
}

/// A futures root as the arsenal product read lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuturesProduct {
    /// What its contracts read names it by (`productIds=`).
    pub id: String,
    /// The venue its md spelling ends in: the `:` suffix of its `symbol`
    /// (`/MNQ:XCME`).
    pub exchange: String,
}

pub struct WebClient {
    http: reqwest::Client,
    bases: Bases,
    login: Login,
    /// One lock over the grant: the refresh token is single-use.
    minted: tokio::sync::Mutex<Minted>,
    spent: AtomicBool,
    /// The md socket the held streaming token is good for, and until when.
    stream: tokio::sync::Mutex<Option<(String, Instant)>>,
    /// Each root's product once read, for the process.
    products: std::sync::Mutex<HashMap<String, FuturesProduct>>,
    /// Each id a listing named (an index's, a pair's, a contract's), by its
    /// key, for the process.
    ids: std::sync::Mutex<HashMap<String, String>>,
    /// The login's one rate-limit set: every `GET` draws it.
    rate: Arc<Budget>,
    /// The md socket, one per login.
    socket: Arc<Cap>,
}

impl std::fmt::Debug for WebClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebClient").finish_non_exhaustive()
    }
}

impl WebClient {
    /// A client over `login`, the pair admitted with [`DEVICE_TOKEN`] and
    /// [`REFRESH_TOKEN`]; nothing is sent until the first read.
    ///
    /// # Errors
    /// Only if `reqwest`'s builder fails (TLS backend init).
    pub fn new(login: Login) -> Result<Self, BrokerageError> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| BrokerageError::Provider(format!("robinhood-web http client: {e}")))?;
        Ok(Self {
            http,
            bases: Bases::vendor(),
            login,
            minted: tokio::sync::Mutex::new(Minted {
                held: false,
                expires_at: None,
            }),
            spent: AtomicBool::new(false),
            stream: tokio::sync::Mutex::new(None),
            products: std::sync::Mutex::default(),
            ids: std::sync::Mutex::default(),
            rate: Budget::new("rh-web-data", GETS_PER_SECOND, Duration::from_secs(1)),
            socket: Cap::new("rh-web-md-socket", 1),
        })
    }

    /// Every REST host at `base` (`http://127.0.0.1:<port>`), the md socket at
    /// `socket` (`ws://127.0.0.1:<port>/…`). A test's alone.
    #[cfg(any(test, feature = "test-endpoint"))]
    #[must_use]
    pub fn at(mut self, base: &str, socket: &str) -> Self {
        let api = Url::parse(base).expect("a test base");
        self.bases = Bases {
            nummus: api.clone(),
            dora: api.clone(),
            api,
            socket: Url::parse(socket).expect("a test socket"),
        };
        self
    }

    /// `path` on the API host, e.g. `quotes/?symbols=AAPL`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.bases.api)
    }

    /// `path` on the crypto host, e.g. `currency_pairs/`.
    #[must_use]
    pub fn nummus_url(&self, path: &str) -> String {
        format!("{}{path}", self.bases.nummus)
    }

    /// `path` on the news host, e.g. `feed/instrument/<id>/?size=10`.
    #[must_use]
    pub fn dora_url(&self, path: &str) -> String {
        format!("{}{path}", self.bases.dora)
    }

    /// The set's state and what it serves; the socket's row is
    /// [`super::RhWebStream::spend`].
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        vec![(self.rate.spend()).as_scope("data", &["quotes", "chains", "reference"])]
    }

    /// The login; a rate-limit row names it by its label, its device token's
    /// last four.
    #[must_use]
    pub fn login(&self) -> &Login {
        &self.login
    }

    /// The md socket's place on its [`Cap`], released on drop.
    ///
    /// # Errors
    /// The cap's refusal while another socket of this login is open.
    pub fn open_socket(&self) -> Result<queue::Opened, queue::Full> {
        self.socket.open()
    }

    /// Whether a grant was refused as spent: only a new link repairs it.
    #[must_use]
    pub fn spent(&self) -> bool {
        self.spent.load(Ordering::Relaxed)
    }

    /// The access token's marker, the token minted when none is held or it
    /// is inside [`REFRESH_SKEW_SECS`] of its stated expiry.
    async fn bearer(&self) -> Result<Secret, BrokerageError> {
        let mut minted = self.minted.lock().await;
        if !minted.fresh() {
            self.grant(&mut minted).await?;
        }
        Ok(self.login.secret(ACCESS_TOKEN))
    }

    /// Keep the API host's connection warm with one free read when an
    /// unexpired access token is already held; never mints a token.
    pub async fn warm(&self) {
        if self.spent() || !self.minted.lock().await.fresh() {
            return;
        }
        if let Err(e) = self
            .send(&Method::GET, &self.url("instruments/?symbol=SPY"), &[])
            .await
        {
            log::debug!("robinhood-web: warm: {e}");
        }
    }

    /// The refresh grant, form-encoded as the README's § The credential states
    /// it, its values the login's markers. Its answer is sealed into the login before anything
    /// reads it, the rotated refresh token with it. Never sent again.
    async fn grant(&self, minted: &mut Minted) -> Result<(), BrokerageError> {
        if self.spent() {
            return Err(spent());
        }
        let url = fence(&self.bases, &Method::POST, &self.url(GRANT))?;
        let refresh = self.login.secret(REFRESH_TOKEN).to_string();
        let device = self.login.secret(DEVICE_TOKEN).to_string();
        let request = self
            .http
            .post(url)
            .header("X-Robinhood-API-Version", API_VERSION)
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.as_str()),
                ("scope", "internal"),
                ("client_id", CLIENT_ID),
                ("expires_in", EXPIRES_IN),
                ("device_token", device.as_str()),
            ]);
        let answer =
            (self.login.send(request).await).map_err(|e| sent(e, "robinhood-web token grant"))?;
        let status = answer.status();
        if !status.is_success() {
            let text = answer
                .text()
                .await
                .map_err(|e| BrokerageError::Network(format!("robinhood-web token grant: {e}")))?;
            let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if status == reqwest::StatusCode::UNAUTHORIZED || body["error"] == "invalid_grant" {
                self.spent.store(true, Ordering::Relaxed);
                return Err(spent());
            }
            // A refusal's body names why and carries no token.
            return Err(BrokerageError::Auth(format!(
                "robinhood-web token grant ({}): {text}",
                status.as_u16()
            )));
        }
        let sealed = (self
            .login
            .seal(answer, &["/access_token", "/refresh_token"])
            .await)
            .map_err(sealing)?;
        if !sealed.fields.iter().any(|(name, _)| name == ACCESS_TOKEN) {
            return Err(BrokerageError::Auth(
                "robinhood-web token grant named no access_token".into(),
            ));
        }
        minted.held = true;
        // Stated or unstated, never invented: an unstated life leaves the 401
        // retry as the whole answer.
        minted.expires_at = sealed.body["expires_in"]
            .as_i64()
            .map(|secs| taji_plugin::clock::now().as_second() + secs);
        Ok(())
    }

    /// Drop the access token so the next call mints one; the chain is kept.
    async fn expire(&self) {
        let mut minted = self.minted.lock().await;
        minted.held = false;
        minted.expires_at = None;
    }

    /// One `GET` of `url`, decoded, retried once after a re-mint on a 401;
    /// a 403 is the read refused, and spends no grant.
    ///
    /// # Errors
    /// A url off the fence (nothing sent), else the venue's refusal ([`answered`]).
    pub async fn get(&self, url: &str) -> Result<Value, BrokerageError> {
        Ok(self.get_sealing(url, &[]).await?.body)
    }

    /// [`Self::get`], the fields at `seal` sealed into the login from a 2xx.
    async fn get_sealing(
        &self,
        url: &str,
        seal: &[&str],
    ) -> Result<egress::Sealed, BrokerageError> {
        match self.send(&Method::GET, url, seal).await {
            Err(BrokerageError::Auth(_)) if !self.spent() => {
                self.expire().await;
                self.send(&Method::GET, url, seal).await
            }
            other => other,
        }
    }

    /// The one door every request but the grant goes through: fenced first,
    /// then admitted; a 2xx with fields at `seal` is sealed, a 429 holds the
    /// set.
    async fn send(
        &self,
        method: &Method,
        url: &str,
        seal: &[&str],
    ) -> Result<egress::Sealed, BrokerageError> {
        let answer = self.exchange(method, url).await?;
        let status = answer.status();
        if status.is_success() && !seal.is_empty() {
            return self.login.seal(answer, seal).await.map_err(sealing);
        }
        let named = (answer.headers().get(reqwest::header::RETRY_AFTER))
            .and_then(|wait| wait.to_str().ok()?.trim().parse::<u64>().ok())
            .map(|secs| secs.saturating_mul(1_000));
        let text = answer
            .text()
            .await
            .map_err(|e| BrokerageError::Network(format!("robinhood-web: {e}")))?;
        let answer = answered(status, &text, named);
        if let Err(BrokerageError::RateLimited { retry_after_ms }) = &answer {
            self.rate
                .hold(tokio::time::Instant::now() + Duration::from_millis(*retry_after_ms));
        }
        answer.map(|body| egress::Sealed {
            status,
            body,
            fields: Vec::new(),
            unreadable: None,
        })
    }

    /// `url` fenced, admitted and sent with the bearer: the venue's reply.
    async fn exchange(
        &self,
        method: &Method,
        url: &str,
    ) -> Result<reqwest::Response, BrokerageError> {
        let url = fence(&self.bases, method, url)?;
        queue::admit(Kind::Read, vec![Charge::one(&self.rate)])?;
        let bearer = self.bearer().await?;
        let request = (self.http.request(method.clone(), url))
            .header("Authorization", format!("Bearer {bearer}"))
            .header("X-Robinhood-API-Version", API_VERSION)
            .header("Accept", "application/json");
        self.login
            .send(request)
            .await
            .map_err(|e| sent(e, "robinhood-web"))
    }

    /// A dxLink token, sealed into the login as [`DXLINK_TOKEN`], re-fetched
    /// at [`STREAM_TOKEN_SHARE`] of its `ttl_ms`: the md socket it is good for.
    ///
    /// # Errors
    /// As [`Self::get`], and an answer naming no token.
    pub async fn stream_token(&self) -> Result<String, BrokerageError> {
        let mut held = self.stream.lock().await;
        if let Some((url, until)) = held.as_ref()
            && Instant::now() < *until
        {
            return Ok(url.clone());
        }
        // The vendor's session id: it must differ per run, pin or not.
        #[allow(clippy::disallowed_methods)]
        let session = uuid::Uuid::new_v4();
        let url = self.url(&format!(
            "{STREAM_TOKEN}?session_id={session}&session_type=blackwidow"
        ));
        let sealed = self.get_sealing(&url, &["/data/data/token"]).await?;
        let data = &sealed.body["data"]["data"];
        let token = sealed.fields.iter().any(|(name, _)| name == DXLINK_TOKEN);
        let Some(url) = data["wss_url"]
            .as_str()
            .filter(|_| token)
            .map(str::to_string)
        else {
            return Err(BrokerageError::Provider(
                "robinhood-web: the streaming token answer named no token".into(),
            ));
        };
        // `ttl_ms` is text (`"14400000"`); unstated, the token is not cached.
        let ttl_ms = data["ttl_ms"]
            .as_str()
            .and_then(|ms| ms.parse::<u64>().ok())
            .or_else(|| data["ttl_ms"].as_u64())
            .unwrap_or(0);
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let keep = Duration::from_millis((ttl_ms as f64 * STREAM_TOKEN_SHARE) as u64);
        *held = Some((url.clone(), Instant::now() + keep));
        Ok(url)
    }

    /// Forget the held streaming token, as after the socket refused it.
    pub async fn forget_stream_token(&self) {
        *self.stream.lock().await = None;
    }

    /// `root`'s (`MNQ`) arsenal product: the held one, else the products read's
    /// row whose `displaySymbol` is `/{root}`, held from then on.
    ///
    /// # Errors
    /// As [`Self::get`]; [`BrokerageError::NotFound`] where no row names it,
    /// [`BrokerageError::Provider`] for a row naming no `id` or exchange.
    pub async fn futures_product(&self, root: &str) -> Result<FuturesProduct, BrokerageError> {
        if let Some(held) = self.held_products().get(root) {
            return Ok(held.clone());
        }
        Ok(self.futures_products(root).await?.0)
    }

    /// The products read, unheld: `root`'s product, held from then on, and
    /// the vendor's row for it.
    ///
    /// # Errors
    /// As [`Self::futures_product`].
    pub async fn futures_products(
        &self,
        root: &str,
    ) -> Result<(FuturesProduct, Value), BrokerageError> {
        let body = self.get(&self.url(FUTURES_PRODUCTS)).await?;
        let display = format!("/{root}");
        let row = body["results"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["displaySymbol"] == display.as_str())
            .ok_or_else(|| {
                BrokerageError::NotFound(format!("robinhood-web lists no future {display}"))
            })?;
        let named = |key: &str| row[key].as_str().filter(|text| !text.is_empty());
        let product = named("id")
            .zip(named("symbol").and_then(|symbol| symbol.rsplit_once(':')))
            .map(|(id, (_, exchange))| FuturesProduct {
                id: id.to_string(),
                exchange: exchange.to_string(),
            })
            .ok_or_else(|| {
                BrokerageError::Provider(format!(
                    "robinhood-web: the {display} product names no id or exchange"
                ))
            })?;
        self.held_products()
            .insert(root.to_string(), product.clone());
        Ok((product, row.clone()))
    }

    /// The exchange of `root`'s product, if [`Self::futures_product`] read it.
    #[must_use]
    pub fn exchange_of(&self, root: &str) -> Option<String> {
        self.held_products()
            .get(root)
            .map(|product| product.exchange.clone())
    }

    /// The id [`Self::hold_id`] kept under `key`.
    #[must_use]
    pub fn held_id(&self, key: &str) -> Option<String> {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// `id` kept under `key` for the process: a listing's id is stable.
    pub fn hold_id(&self, key: &str, id: &str) {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_string(), id.to_string());
    }

    fn held_products(&self) -> std::sync::MutexGuard<'_, HashMap<String, FuturesProduct>> {
        self.products
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `product`'s listed contracts, the vendor's answer: the front quarters
    /// and at most one just expired.
    ///
    /// # Errors
    /// As [`Self::get`].
    pub async fn futures_contracts(
        &self,
        product: &FuturesProduct,
    ) -> Result<Value, BrokerageError> {
        let mut url = Url::parse(&self.url(FUTURES_CONTRACTS))
            .map_err(|e| BrokerageError::Provider(format!("robinhood-web: {e}")))?;
        url.query_pairs_mut().append_pair("productIds", &product.id);
        self.get(url.as_str()).await
    }

    /// The md socket, upgraded through the login as the web app upgrades it
    /// (`Sec-WebSocket-Protocol: bearer, <access>`, `Origin:
    /// https://robinhood.com`); its `AUTH` frame's token is the login's
    /// [`DXLINK_TOKEN`].
    ///
    /// # Errors
    /// A `wss_url` off the fence or on a host the login was not granted
    /// (nothing dialled), [`BrokerageError::Unsupported`]; a 401 upgrade as
    /// [`BrokerageError::Auth`], the access token minted again on the next
    /// dial; any other failure, a 403 among them, [`BrokerageError::Network`].
    pub async fn dial(&self) -> Result<egress::Socket, BrokerageError> {
        let wss_url = self.stream_token().await?;
        let url = fence_socket(&self.bases, &wss_url)?;
        let bearer = self.bearer().await?;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|e| BrokerageError::Network(format!("robinhood-web socket: {e}")))?;
        let headers = request.headers_mut();
        headers.insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("bearer, {bearer}"))
                .map_err(|_| BrokerageError::Auth("robinhood-web: an unsendable token".into()))?,
        );
        headers.insert("Origin", HeaderValue::from_static("https://robinhood.com"));
        let dialled = tokio::time::timeout(
            DIAL_TIMEOUT,
            self.login.dial(request, Some(socket_connector())),
        )
        .await
        .map_err(|_| {
            BrokerageError::Network("robinhood-web socket: the upgrade timed out".into())
        })?;
        match dialled {
            Ok(socket) => Ok(socket),
            Err(SendError::Socket(tokio_tungstenite::tungstenite::Error::Http(answer)))
                if answer.status().as_u16() == 401 =>
            {
                self.expire().await;
                self.forget_stream_token().await;
                Err(BrokerageError::Auth(format!(
                    "robinhood-web socket: {}",
                    answer.status()
                )))
            }
            Err(e) => Err(sent(e, "robinhood-web socket")),
        }
    }
}

/// A send's failure in `what`'s words: refused before any byte left is
/// [`BrokerageError::Unsupported`], as the fence's refusal is; anything
/// else may have been sent.
fn sent(e: SendError, what: &str) -> BrokerageError {
    match e {
        SendError::Refused(_) => BrokerageError::Unsupported(format!("{what}: {e}")),
        e => BrokerageError::Network(format!("{what}: {e}")),
    }
}

/// A seal's failure: its answer was sent and read, so never unsent and never
/// spent.
fn sealing(e: SendError) -> BrokerageError {
    BrokerageError::Network(format!("robinhood-web token grant: {e}"))
}

/// The md socket's TLS: `aws-lc-rs` named here (the tree also holds `ring`, so
/// rustls picks no process default) over the webpki roots the dial used before.
#[must_use]
pub fn socket_connector() -> tokio_tungstenite::Connector {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("aws-lc-rs supports the safe default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    tokio_tungstenite::Connector::Rustls(Arc::new(config))
}

fn spent() -> BrokerageError {
    BrokerageError::Auth(SPENT.into())
}

/// What a spent chain says, everywhere it is refused.
pub const SPENT: &str = "robinhood-web: the sign-in expired; link robinhood-web again";

/// The venue's answer as this crate's error vocabulary; a 429 waits
/// `retry_after_ms`, the vendor's `Retry-After` where it names one.
fn answered(
    status: reqwest::StatusCode,
    text: &str,
    retry_after_ms: Option<u64>,
) -> Result<Value, BrokerageError> {
    if status.is_success() {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(text)
            .map_err(|e| BrokerageError::Provider(format!("robinhood-web json decode: {e}")));
    }
    let code = status.as_u16();
    match code {
        401 => Err(BrokerageError::Auth(format!(
            "robinhood-web {code}: {text}"
        ))),
        429 => Err(BrokerageError::RateLimited {
            retry_after_ms: retry_after_ms.unwrap_or(UNNAMED_HOLD_MS),
        }),
        400..=499 => Err(BrokerageError::Refused {
            status: code,
            body: text.to_string(),
        }),
        _ => Err(BrokerageError::Network(format!(
            "robinhood-web {code}: {text}"
        ))),
    }
}

#[cfg(test)]
mod tests;
