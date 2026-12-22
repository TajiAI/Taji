//! Every REST send: the store's bearer marker through the login, one refresh
//! and resend after a 401, and each send admitted first on the sign-in's budget
//! (`ratelimit`). A 429 holds that budget and answers `RateLimited`, an order
//! POST's or PUT's its status, since it does not say the order did not land;
//! nothing is resent on it.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;
use taji_plugin::vendor::brokerage::queue::{self, Charge, Held, Kind};

use reqwest::header::{ACCEPT, AUTHORIZATION};

use crate::SchwabError;
use crate::auth::{self, TokenStore};
use crate::ratelimit::{HOLD, RateLimits};

/// A REST call that has not answered in 30 s will not.
const TIMEOUT: Duration = Duration::from_secs(30);

/// A write that has not answered in 4 s: a place or replace whose answer is lost still has to
/// pause and read back inside the call's budget (`accounts::CALL_BUDGET`).
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(4);

/// Under the 420–600 s the API host closes an idle connection after
/// (`plugins/schwab/README.md`).
pub const WARM_EVERY: Duration = Duration::from_secs(300);

/// The REST client over one sign-in. Clones share the token store and the
/// budgets.
#[derive(Clone, Debug)]
pub struct SchwabClient {
    base: String,
    tokens: TokenStore,
    limits: Arc<RateLimits>,
    http: reqwest::Client,
    /// [`WRITE_TIMEOUT`] but in a test that crosses it.
    pub(crate) write_timeout: Duration,
}

impl SchwabClient {
    /// `base` is [`crate::API_BASE`] in production, a mock's in a test; the
    /// budgets are the login's one set.
    #[must_use]
    pub fn new(base: &str, tokens: TokenStore) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            limits: auth::limits(tokens.login()),
            tokens,
            // Never a default client's fallback: that one follows redirects.
            http: taji_plugin::vendor::brokerage::http::order_client(TIMEOUT)
                .build()
                .expect("static client config"),
            write_timeout: WRITE_TIMEOUT,
        }
    }

    #[must_use]
    pub fn tokens(&self) -> &TokenStore {
        &self.tokens
    }

    #[must_use]
    pub fn limits(&self) -> &Arc<RateLimits> {
        &self.limits
    }

    /// Open or hold the sign-in's connection to the one host market data and
    /// the trader API share: `GET /marketdata/v1/markets/equity`, on the
    /// market budget. A failure is logged at debug.
    pub async fn warm(&self) {
        if let Err(e) = self.get("/marketdata/v1/markets/equity", &[]).await {
            log::debug!("schwab: warm: {e}");
        }
    }

    /// The chokepoint: admit on `path`'s budget, send once, resend once after
    /// a 401 refresh; a 429 holds the budget [`HOLD`], and an order POST's or
    /// PUT's answers as its status.
    async fn send(
        &self,
        method: &reqwest::Method,
        path: &str,
        build: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, SchwabError> {
        let write = *method != reqwest::Method::GET;
        let placing = *method == reqwest::Method::PUT
            || (*method == reqwest::Method::POST && path.ends_with("/orders"));
        let kind = if write { Kind::Write } else { Kind::Read };
        let budget = self.limits.budget(write, path);
        let url = format!("{}{path}", self.base);
        let mut token = self.tokens.token().await.map_err(tokenless)?;
        let mut refreshed = false;
        loop {
            queue::admit(kind, vec![Charge::one(&budget)]).map_err(SchwabError::RateLimited)?;
            let request = build(self.http.request(method.clone(), &url))
                .header(AUTHORIZATION, self.tokens.bearer())
                .header(ACCEPT, "application/json");
            let answer = (self.tokens.login().send(request).await).map_err(auth::unsent)?;
            match answer.status().as_u16() {
                401 if !refreshed => {
                    refreshed = true;
                    token = self
                        .tokens
                        .refresh_if_still(token)
                        .await
                        .map_err(tokenless)?;
                }
                429 => {
                    let until = tokio::time::Instant::now() + HOLD;
                    budget.hold(until);
                    log::warn!(
                        "schwab: 429 on {method} {path}; {} held {HOLD:?}",
                        budget.name()
                    );
                    if placing {
                        return Ok(answer);
                    }
                    return Err(SchwabError::RateLimited(Held {
                        budget: budget.name().to_string(),
                        until,
                    }));
                }
                _ => return Ok(answer),
            }
        }
    }

    /// `GET <base><path>?<query>` as JSON.
    ///
    /// # Errors
    /// As [`Self::get_bytes`], and `Decode` for a body that is not JSON.
    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, SchwabError> {
        let body = self.get_bytes(path, query).await?;
        serde_json::from_slice(&body).map_err(|e| SchwabError::Decode(format!("{path}: {e}")))
    }

    /// `GET <base><path>?<query>`, the body as sent.
    ///
    /// # Errors
    /// `Status` with the vendor's own words, `RateLimited` refused or
    /// answered 429, the token store's, `Transport`.
    pub async fn get_bytes(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Bytes, SchwabError> {
        let answer = self
            .send(&reqwest::Method::GET, path, |request| request.query(query))
            .await?;
        let status = answer.status().as_u16();
        let body = answer
            .bytes()
            .await
            .map_err(|e| SchwabError::Transport(e.without_url().to_string()))?;
        if !(200..300).contains(&status) {
            return Err(SchwabError::Status {
                status,
                detail: detail(&String::from_utf8_lossy(&body)),
            });
        }
        Ok(body)
    }

    /// `<base><path>`: where a call goes, for a pull's `request`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// A token the store could not mint, before the request it was for was
/// built, or after a 401 refused it: that request never reached Schwab.
fn tokenless(e: SchwabError) -> SchwabError {
    match e {
        SchwabError::Transport(why) | SchwabError::Decode(why) => {
            SchwabError::NotSent(format!("token refresh: {why}"))
        }
        e => e,
    }
}

/// What a write answered: the `Location` of the order it made, if any, and
/// its body (`Null` when empty).
#[derive(Debug)]
pub struct Written {
    pub location: Option<String>,
    pub body: Value,
}

impl SchwabClient {
    /// `<method> <base><path>` with `body` as JSON. A transport failure is
    /// never resent, since the write may have landed.
    ///
    /// # Errors
    /// As [`Self::get`].
    pub async fn write(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Written, SchwabError> {
        let answer = self
            .send(&method, path, |request| match body {
                Some(body) => request.json(body).timeout(self.write_timeout),
                None => request.timeout(self.write_timeout),
            })
            .await?;
        let status = answer.status().as_u16();
        let location = answer
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let text = answer
            .text()
            .await
            .map_err(|e| SchwabError::Transport(e.without_url().to_string()))?;
        if !(200..300).contains(&status) {
            return Err(SchwabError::Status {
                status,
                detail: detail(&text),
            });
        }
        let body = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).map_err(|e| SchwabError::Decode(format!("{path}: {e}")))?
        };
        Ok(Written { location, body })
    }
}

/// The vendor's words on a refusal: the trader API's `message`, else market
/// data's first `errors[].detail` or `title`, else the body cut short.
fn detail(text: &str) -> String {
    let value: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let first = &value["errors"][0];
    let words = value["message"]
        .as_str()
        .or_else(|| first["detail"].as_str())
        .or_else(|| first["title"].as_str())
        .or_else(|| first.as_str())
        .map_or_else(|| text.to_string(), str::to_string);
    words.chars().take(200).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::auth::TOKEN_PATH;
    use crate::auth::tests::login;

    /// A client over `server` whose token is already held.
    pub(crate) fn client(server: &MockServer) -> SchwabClient {
        client_at(server, &server.uri())
    }

    /// As [`client`], its requests sent to `base`.
    pub(crate) fn client_at(server: &MockServer, base: &str) -> SchwabClient {
        let tokens = TokenStore::new(login(Some("test-access")), &server.uri())
            .seeded(crate::now_unix() + 1800);
        SchwabClient::new(base, tokens)
    }

    /// A base in front of `server` that reads each POST and closes it
    /// unanswered (a lost ack), and passes every other connection through.
    pub(crate) async fn dropping_posts(server: &MockServer) -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let upstream = *server.address();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut head = [0u8; 4];
                    while tcp.peek(&mut head).await.is_ok_and(|n| (1..4).contains(&n)) {}
                    if &head == b"POST" {
                        let mut sink = vec![0u8; 1 << 16];
                        let drain =
                            async { while tcp.read(&mut sink).await.is_ok_and(|n| n > 0) {} };
                        let _ = tokio::time::timeout(Duration::from_millis(200), drain).await;
                        return;
                    }
                    if let Ok(mut up) = tokio::net::TcpStream::connect(upstream).await {
                        let _ = tokio::io::copy_bidirectional(&mut tcp, &mut up).await;
                    }
                });
            }
        });
        base
    }

    #[tokio::test]
    async fn warm_sends_only_the_market_hours_get() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(&server)
            .await;
        client(&server).warm().await;
        let sent: Vec<_> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect();
        assert_eq!(sent, ["GET /marketdata/v1/markets/equity"]);
    }

    #[tokio::test]
    async fn a_get_carries_the_bearer_and_the_query() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/trader/v1/x"))
            .and(header("Authorization", "Bearer test-access"))
            .and(query_param("a", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": 1})))
            .expect(1)
            .mount(&server)
            .await;
        let body = client(&server)
            .get("/trader/v1/x", &[("a", "1".into())])
            .await
            .unwrap();
        assert_eq!(body["ok"], 1);
    }

    #[tokio::test]
    async fn a_401_refreshes_and_retries_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(header("Authorization", "Bearer test-access"))
            .respond_with(ResponseTemplate::new(401))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access-2", "expires_in": 1800,
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(header("Authorization", "Bearer test-access-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            client(&server).get("/x", &[]).await.unwrap(),
            serde_json::json!([])
        );
    }

    /// An order POST answered 401 is resent once with the refreshed token: a
    /// second 401 is the refusal, never a third send.
    #[tokio::test]
    async fn an_order_post_is_resent_once_after_a_401_and_never_twice() {
        const ORDERS: &str = "/trader/v1/accounts/HASH-A/orders";
        for second in [201, 401] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(ORDERS))
                .and(header("Authorization", "Bearer test-access"))
                .respond_with(ResponseTemplate::new(401))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path(TOKEN_PATH))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "access_token": "test-access-2", "expires_in": 1800,
                })))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path(ORDERS))
                .and(header("Authorization", "Bearer test-access-2"))
                .respond_with(ResponseTemplate::new(second).insert_header("Location", "/orders/7"))
                .expect(1)
                .mount(&server)
                .await;
            let written = client(&server)
                .write(reqwest::Method::POST, ORDERS, Some(&serde_json::json!({})))
                .await;
            match second {
                201 => assert_eq!(
                    written.expect("placed").location.as_deref(),
                    Some("/orders/7")
                ),
                _ => assert!(
                    matches!(written, Err(SchwabError::Status { status: 401, .. })),
                    "{written:?}"
                ),
            }
            let posts = (server.received_requests().await.unwrap().iter())
                .filter(|r| r.method.as_str() == "POST" && r.url.path() == ORDERS)
                .count();
            assert_eq!(posts, 2, "answered {second}");
        }
    }

    #[tokio::test]
    async fn a_429_on_a_read_is_refused_and_sent_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server);
        let Err(SchwabError::RateLimited(held)) = client.get("/marketdata/v1/quotes", &[]).await
        else {
            panic!("a 429 answered");
        };
        assert_eq!(held.budget, "schwab-market");
        assert!((3_000..=4_000).contains(&held.retry_after_ms()));
        assert!(
            client
                .limits()
                .budget(false, "/marketdata/v1/chains")
                .spend()
                .held_until
                .is_some()
        );
        assert!(
            client
                .limits()
                .budget(false, "/trader/v1/accounts/HASH-A")
                .spend()
                .held_until
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_429_on_an_order_post_answers_its_status_and_holds_the_budget() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server);
        let err = client
            .write(
                reqwest::Method::POST,
                "/trader/v1/accounts/HASH-A/orders",
                Some(&serde_json::json!({})),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, SchwabError::Status { status: 429, .. }),
            "{err}"
        );
        assert!(matches!(
            taji_plugin::vendor::brokerage::BrokerageError::from(err),
            taji_plugin::vendor::brokerage::BrokerageError::Provider(_)
        ));
        // Held: the next write on the account is refused unsent; another
        // account's is not held.
        assert!(matches!(
            client
                .write(
                    reqwest::Method::DELETE,
                    "/trader/v1/accounts/HASH-A/orders/1",
                    None
                )
                .await,
            Err(SchwabError::RateLimited(_))
        ));
        assert!(
            client
                .limits()
                .budget(true, "/trader/v1/accounts/HASH-B/orders")
                .spend()
                .held_until
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_held_market_budget_refuses_the_next_quote_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server);
        let symbols = [("symbols", "AAPL".to_string())];
        let quote = || client.get("/marketdata/v1/quotes", &symbols);
        assert!(matches!(quote().await, Err(SchwabError::RateLimited(_))));
        let Err(SchwabError::RateLimited(held)) = quote().await else {
            panic!("the held budget sent");
        };
        assert_eq!(held.budget, "schwab-market");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[test]
    fn each_path_draws_its_budget() {
        let limits = RateLimits::default();
        let name = |write, path| limits.budget(write, path).name().to_string();
        assert_eq!(name(false, "/marketdata/v1/pricehistory"), "schwab-market");
        assert_eq!(
            name(false, "/trader/v1/accounts/HASH-A/orders"),
            "schwab-account"
        );
        assert_eq!(name(false, "/trader/v1/userPreference"), "schwab-account");
        assert_eq!(
            name(true, "/trader/v1/accounts/HASH-A/orders/7"),
            "schwab-orders HASH-A"
        );
        assert_eq!(
            name(true, "/trader/v1/accounts/HASH-A/previewOrder"),
            "schwab-orders HASH-A"
        );
    }

    #[test]
    fn a_refusal_reads_in_the_vendors_words() {
        assert_eq!(
            detail(r#"{"message":"Invalid account","errors":["x"]}"#),
            "Invalid account"
        );
        assert_eq!(
            detail(
                r#"{"errors":[{"id":"1","status":"400","title":"Bad Request","detail":"Invalid symbol"}]}"#
            ),
            "Invalid symbol"
        );
        assert_eq!(detail("plain"), "plain");
    }
}
