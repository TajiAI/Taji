use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

use taji_brokerage::egress::{Egress, Grant, Keep};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zeroize::Zeroizing;

use super::*;

fn vendor(method: &Method, url: &str) -> bool {
    fence(&Bases::vendor(), method, url).is_ok()
}

#[test]
fn the_fence_admits_the_grant_and_the_market_reads() {
    assert!(vendor(
        &Method::POST,
        "https://api.robinhood.com/oauth2/token/"
    ));
    for url in [
        "https://api.robinhood.com/marketdata/token/v1/?session_id=x&session_type=blackwidow",
        "https://api.robinhood.com/marketdata/quotes/?bounds=24_5&ids=a-b&include_inactive=true",
        "https://api.robinhood.com/marketdata/fundamentals/a-b-c/?include_inactive=true",
        "https://api.robinhood.com/marketdata/forex/quotes/?ids=a-b&routing_group=fee",
        "https://api.robinhood.com/marketdata/options/?ids=a-b-c&include_all_sessions=true",
        "https://dora.robinhood.com/feed/instrument/a-b-c/?size=10",
        "https://api.robinhood.com/arsenal/v1/futures/contracts?productIds=x",
        "https://nummus.robinhood.com/currency_pairs/",
    ] {
        assert!(vendor(&Method::GET, url), "{url}");
    }
}

#[test]
fn the_fence_refuses_every_account_order_and_transfer_path() {
    for url in [
        "https://api.robinhood.com/accounts/",
        "https://api.robinhood.com/accounts/5QR12345/",
        "https://api.robinhood.com/orders/",
        "https://api.robinhood.com/options/orders/",
        "https://api.robinhood.com/options/aggregate_positions/",
        "https://api.robinhood.com/positions/",
        "https://api.robinhood.com/portfolios/",
        "https://api.robinhood.com/ach/transfers/",
        "https://api.robinhood.com/user/",
        "https://api.robinhood.com/oauth2/token/",
        "https://nummus.robinhood.com/orders/",
        "https://nummus.robinhood.com/holdings/",
    ] {
        assert!(!vendor(&Method::GET, url), "{url}");
    }
}

#[test]
fn the_fence_refuses_a_read_path_on_the_wrong_host_or_off_its_shape() {
    for url in [
        "https://nummus.robinhood.com/marketdata/quotes/",
        "https://api.robinhood.com/currency_pairs/",
        "https://api.robinhood.com/feed/instrument/a-b-c/",
        "https://dora.robinhood.com/marketdata/quotes/",
        "https://dora.robinhood.com/feed/instrument/a-b-c/extra/",
        "https://dora.robinhood.com/feed/instrument/%2e%2e/",
        "https://api.robinhood.evil.com/marketdata/quotes/",
        "http://api.robinhood.com/marketdata/quotes/",
        "https://api.robinhood.com:8443/marketdata/quotes/",
        "https://user:pw@api.robinhood.com/marketdata/quotes/",
        "https://api.robinhood.com/marketdata/quotes",
        "https://api.robinhood.com/marketdata/fundamentals/AAPL/extra/",
        "https://api.robinhood.com/marketdata/fundamentals/%2e%2e/",
        "https://api.robinhood.com/marketdata/quotes/../accounts/",
        "https://api.robinhood.com/instruments/a%2Fb/",
        "not a url",
    ] {
        assert!(!vendor(&Method::GET, url), "{url}");
    }
}

#[test]
fn the_fence_refuses_each_path_the_rest_lane_dropped() {
    for url in [
        "https://api.robinhood.com/quotes/?symbols=AAPL",
        "https://api.robinhood.com/quotes/AAPL/",
        "https://api.robinhood.com/quotes/historicals/",
        "https://api.robinhood.com/quotes/historicals/AAPL/",
        "https://api.robinhood.com/marketdata/options/a-b-c/",
        "https://api.robinhood.com/marketdata/options/historicals/a-b-c/",
        "https://api.robinhood.com/marketdata/forex/quotes/a-b-c/",
        "https://api.robinhood.com/marketdata/forex/historicals/a-b-c/",
        "https://api.robinhood.com/fundamentals/?symbols=AAPL",
        "https://api.robinhood.com/fundamentals/a-b-c/",
        "https://api.robinhood.com/midlands/news/AAPL/",
        "https://api.robinhood.com/marketdata/fundamentals/",
        "https://api.robinhood.com/instruments/BRK.B/",
        "https://api.robinhood.com/options/chains/0d2f1c3e-aaaa-bbbb-cccc-0123456789ab/",
        "https://api.robinhood.com/options/instruments/0d2f1c3e-aaaa-bbbb-cccc-0123456789ab/",
        "https://nummus.robinhood.com/currency_pairs/0d2f1c3e-aaaa-bbbb-cccc-0123456789ab/",
        "https://api.robinhood.com/beacon/scans",
    ] {
        assert!(!vendor(&Method::GET, url), "{url}");
    }
}

#[test]
fn the_fence_admits_no_method_but_get_and_the_grant() {
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        for url in [
            "https://api.robinhood.com/orders/",
            "https://api.robinhood.com/marketdata/quotes/",
            "https://api.robinhood.com/ach/transfers/",
        ] {
            assert!(!vendor(&method, url), "{method} {url}");
        }
    }
    assert!(!vendor(
        &Method::DELETE,
        "https://api.robinhood.com/oauth2/token/"
    ));
    assert!(!vendor(
        &Method::POST,
        "https://api.robinhood.com/oauth2/token/?x=1"
    ));
    assert!(!vendor(
        &Method::POST,
        "https://nummus.robinhood.com/oauth2/token/"
    ));
}

#[test]
fn the_fence_admits_the_two_arsenal_reads_and_no_other_futures_path() {
    for url in [
        "https://api.robinhood.com/arsenal/v1/futures/products",
        "https://api.robinhood.com/arsenal/v1/futures/contracts?productIds=x",
    ] {
        assert!(vendor(&Method::GET, url), "{url}");
    }
    for url in [
        "https://api.robinhood.com/arsenal/v1/futures/orders",
        "https://api.robinhood.com/arsenal/v1/futures/products/x",
        "https://api.robinhood.com/arsenal/v1/futures/accounts",
        "https://api.robinhood.com/arsenal/v1/futures/",
        "https://api.robinhood.com/ceres/v1/accounts",
        "https://api.robinhood.com/ceres/v1/orders",
        "https://api.robinhood.com/ceres/v1/futures_pnl",
    ] {
        assert!(!vendor(&Method::GET, url), "{url}");
    }
}

#[test]
fn the_socket_fence_admits_the_md_socket_alone() {
    let bases = Bases::vendor();
    assert!(fence_socket(&bases, MD_SOCKET).is_ok());
    for url in [
        "wss://evil.example/marketdata/streaming/legend/v2/",
        "ws://api.robinhood.com/marketdata/streaming/legend/v2/",
        "wss://api.robinhood.com/marketdata/streaming/legend/v1/",
        "wss://api.robinhood.com/",
    ] {
        assert!(fence_socket(&bases, url).is_err(), "{url}");
    }
}

/// A `Keep` that records each refresh token handed to it, and what `heard`
/// counted when it was.
struct Rotations {
    kept: Mutex<Vec<(usize, String)>>,
    heard: Arc<AtomicUsize>,
}

impl Keep for Rotations {
    fn keep(
        &self,
        _: &str,
        _: &str,
        fields: &[(String, Zeroizing<String>)],
        _: &[(String, Zeroizing<String>)],
    ) -> bool {
        let refresh = fields.iter().find(|(name, _)| name == REFRESH_TOKEN);
        let refresh = refresh.map_or(String::new(), |(_, value)| value.to_string());
        let heard = self.heard.load(Ordering::SeqCst);
        self.kept.lock().unwrap().push((heard, refresh));
        true
    }
}

impl Rotations {
    fn tokens(&self) -> Vec<String> {
        let kept = self.kept.lock().unwrap();
        kept.iter().map(|(_, refresh)| refresh.clone()).collect()
    }
}

/// A client on `server` over the pair `refresh-1`, `device-1`, granted
/// loopback alone, whose rotations land in the returned `Keep`.
fn client(server: &MockServer) -> (WebClient, Arc<Rotations>) {
    let rotations = Arc::new(Rotations {
        kept: Mutex::default(),
        heard: Arc::default(),
    });
    let login = Egress::keeping(rotations.clone()).admit(Grant {
        plugin: "robinhood-web",
        record: "robinhood-web",
        identity: &[DEVICE_TOKEN, REFRESH_TOKEN],
        fields: vec![
            (DEVICE_TOKEN, Zeroizing::new("device-1".into())),
            (REFRESH_TOKEN, Zeroizing::new("refresh-1".into())),
        ],
        hosts: &["127.0.0.1"],
        reveal: &[],
    });
    let client = WebClient::new(login).unwrap().at(&server.uri(), MD_SOCKET);
    (client, rotations)
}

fn granted(refresh: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "access_token": "access-1",
        "refresh_token": refresh,
        "expires_in": 734_000,
        "token_type": "Bearer",
    }))
}

async fn requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap_or_default().len()
}

#[tokio::test]
async fn a_refused_request_reaches_no_server() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    for (method, path) in [
        (Method::POST, "orders/"),
        (Method::POST, "options/orders/"),
        (Method::DELETE, "orders/1/"),
        (Method::PUT, "marketdata/quotes/"),
        (Method::POST, "ach/transfers/"),
    ] {
        let refused = client.send(&method, &client.url(path), &[]).await;
        assert!(
            matches!(refused, Err(BrokerageError::Unsupported(_))),
            "{method} {path}"
        );
    }
    for (method, path) in [
        (Method::POST, "arsenal/v1/futures/orders"),
        (Method::POST, "ceres/v1/orders"),
    ] {
        let refused = client.send(&method, &client.url(path), &[]).await;
        assert!(
            matches!(refused, Err(BrokerageError::Unsupported(_))),
            "{method} {path}"
        );
    }
    for path in [
        "accounts/",
        "orders/",
        "positions/",
        "options/orders/",
        "portfolios/",
        "arsenal/v1/futures/orders",
        "arsenal/v1/futures/accounts",
        "ceres/v1/accounts",
        "ceres/v1/accounts/x/contract_quantities",
    ] {
        let refused = client.get(&client.url(path)).await;
        assert!(
            matches!(refused, Err(BrokerageError::Unsupported(_))),
            "GET {path}"
        );
    }
    assert_eq!(requests(&server).await, 0, "no grant and no read was sent");
}

/// The grant's rotated refresh token is sealed and kept while only the
/// grant has been heard: the read it was minted for comes after.
#[tokio::test]
async fn a_rotated_refresh_token_reaches_keep_before_the_next_read() {
    let server = MockServer::start().await;
    let (client, rotations) = client(&server);
    let heard = rotations.heard.clone();
    let counted = heard.clone();
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .and(body_string_contains("refresh_token=refresh-1"))
        .and(body_string_contains("device_token=device-1"))
        .and(body_string_contains(
            format!("client_id={CLIENT_ID}").as_str(),
        ))
        .respond_with(move |_: &wiremock::Request| {
            counted.fetch_add(1, Ordering::SeqCst);
            granted("refresh-2")
        })
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/quotes/"))
        .respond_with(move |_: &wiremock::Request| {
            heard.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []}))
        })
        .expect(2)
        .mount(&server)
        .await;
    for _ in 0..2 {
        let body = client
            .get(&client.url("marketdata/quotes/?ids=aapl-id"))
            .await
            .unwrap();
        assert_eq!(body["results"], serde_json::json!([]));
    }
    assert_eq!(
        *rotations.kept.lock().unwrap(),
        [(1, "refresh-2".to_string())]
    );
}

/// A seal's failure comes after the grant was sent and answered: it is
/// never the refusal that says nothing left.
#[test]
fn a_grant_seal_error_is_never_read_as_unsent() {
    let err = sealing(SendError::Refused("robinhood-web: a pointer".into()));
    assert!(matches!(err, BrokerageError::Network(_)), "{err:?}");
}

#[tokio::test]
async fn a_spent_chain_is_posted_once_and_refused_after() {
    for refusal in [
        ResponseTemplate::new(401).set_body_string("{}"),
        ResponseTemplate::new(400).set_body_json(serde_json::json!({"error": "invalid_grant"})),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(refusal)
            .expect(1)
            .mount(&server)
            .await;
        let (client, rotations) = client(&server);
        for _ in 0..3 {
            let err = client
                .get(&client.url("marketdata/quotes/"))
                .await
                .unwrap_err();
            assert!(
                matches!(&err, BrokerageError::Auth(m) if m == SPENT),
                "{err}"
            );
        }
        assert!(client.spent());
        assert!(rotations.tokens().is_empty());
        assert_eq!(
            requests(&server).await,
            1,
            "one grant, no read, no retry loop"
        );
    }
}

#[tokio::test]
async fn a_401_read_remints_once() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .and(body_string_contains("refresh_token=refresh-1"))
        .respond_with(granted("refresh-2"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .and(body_string_contains("refresh_token=refresh-2"))
        .respond_with(granted("refresh-3"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/instruments/"))
        .respond_with(ResponseTemplate::new(401).set_body_string("{}"))
        .expect(2)
        .mount(&server)
        .await;
    let (client, rotations) = client(&server);
    let err = client.get(&client.url("instruments/")).await.unwrap_err();
    assert!(matches!(err, BrokerageError::Auth(_)));
    assert!(!client.spent(), "a refused read does not spend the chain");
    assert_eq!(rotations.tokens(), ["refresh-2", "refresh-3"]);
}

/// A 403 is an unentitled read, not a dead token: no re-mint, so the
/// single-use refresh token is not spent on it.
#[tokio::test]
async fn a_403_read_is_refused_without_a_remint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/instruments/"))
        .respond_with(ResponseTemplate::new(403).set_body_string("{}"))
        .expect(1)
        .mount(&server)
        .await;
    let (client, rotations) = client(&server);
    let err = client.get(&client.url("instruments/")).await.unwrap_err();
    assert!(
        matches!(err, BrokerageError::Refused { status: 403, .. }),
        "{err:?}"
    );
    assert_eq!(rotations.tokens(), ["refresh-2"], "only the first mint");
}

/// A refusal names the URL without its query or userinfo.
#[test]
fn a_refused_url_is_named_without_its_query() {
    let bases = Bases::vendor();
    for url in [
        "https://api.robinhood.com/accounts/?token=secret-x",
        "https://user:secret-x@api.robinhood.com/instruments/",
    ] {
        let err = fence(&bases, &Method::GET, url).unwrap_err().to_string();
        assert!(!err.contains("secret-x"), "{err}");
    }
    let err = fence_socket(&bases, "wss://evil.example/socket?token=secret-x")
        .unwrap_err()
        .to_string();
    assert!(!err.contains("secret-x"), "{err}");
    assert!(err.contains("wss://evil.example/socket"), "{err}");
}

fn token_answer(wss_url: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "status": "SUCCESS",
        "data": {"status": "SUCCESS", "data": {
            "token": "dx-token",
            "wss_url": wss_url,
            "expiration": "2026-11-05T00:00:00Z",
            "ttl_ms": "14400000",
            "dxfeed_id": "x",
        }},
    }))
}

#[tokio::test]
async fn the_streaming_token_is_held_for_most_of_its_ttl() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/token/v1/"))
        .respond_with(token_answer(MD_SOCKET))
        .expect(1)
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    for _ in 0..2 {
        assert_eq!(client.stream_token().await.unwrap(), MD_SOCKET);
    }
}

#[tokio::test]
async fn a_foreign_socket_is_never_dialled() {
    let server = MockServer::start().await;
    let foreign = MockServer::start().await;
    let foreign_url = format!(
        "{}/marketdata/streaming/legend/v2/",
        foreign.uri().replacen("http", "ws", 1)
    );
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/token/v1/"))
        .respond_with(token_answer(&foreign_url))
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    let refused = client.dial().await;
    assert!(matches!(refused, Err(BrokerageError::Unsupported(_))));
    assert_eq!(requests(&foreign).await, 0, "the foreign host saw nothing");
}

fn products() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": [
        {"id": "es-id", "symbol": "/ES:XCME", "displaySymbol": "/ES"},
        {"id": "mnq-id", "symbol": "/MNQ:XCME", "displaySymbol": "/MNQ", "exchange": "XCME"},
    ]}))
}

/// One products read per root for the process, its exchange held after it.
#[tokio::test]
async fn a_roots_product_is_read_once_and_its_exchange_held() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/arsenal/v1/futures/products"))
        .respond_with(products())
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/arsenal/v1/futures/contracts"))
        .and(wiremock::matchers::query_param("productIds", "mnq-id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    assert_eq!(client.exchange_of("MNQ"), None);
    let product = client.futures_product("MNQ").await.unwrap();
    assert_eq!(
        product,
        FuturesProduct {
            id: "mnq-id".into(),
            exchange: "XCME".into()
        }
    );
    assert_eq!(client.futures_product("MNQ").await.unwrap(), product);
    assert_eq!(client.exchange_of("MNQ").as_deref(), Some("XCME"));
    assert_eq!(client.exchange_of("ES"), None, "only the root read is held");
    let contracts = client.futures_contracts(&product).await.unwrap();
    assert_eq!(contracts["results"], serde_json::json!([]));
}

#[tokio::test]
async fn a_root_no_product_names_is_not_found() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/arsenal/v1/futures/products"))
        .respond_with(products())
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    let err = client.futures_product("ZZ").await.unwrap_err();
    assert!(
        matches!(&err, BrokerageError::NotFound(why) if why.contains("/ZZ")),
        "{err:?}"
    );
    assert_eq!(client.exchange_of("ZZ"), None);
}

/// Forty reads at once on a set of 32 a second: 32 are sent, and the
/// rest refused unsent, each naming the set's release within the second.
#[tokio::test]
async fn a_burst_past_the_set_is_refused_naming_its_release() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/quotes/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(32)
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    let url = client.url("marketdata/quotes/?ids=aapl-id");
    let reads = (0..40).map(|_| client.get(&url));
    let (mut sent, mut refused) = (0, 0);
    for read in futures_util::future::join_all(reads).await {
        match read {
            Ok(_) => sent += 1,
            Err(BrokerageError::RateLimited { retry_after_ms }) => {
                assert!((1..=1_000).contains(&retry_after_ms), "{retry_after_ms}");
                refused += 1;
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!((sent, refused), (32, 8));
}

/// A 429 holds the set for its `Retry-After`: the next read is refused
/// unsent, naming about that wait.
#[tokio::test]
async fn a_429_holds_the_set_for_its_named_wait() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/quotes/"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "30"))
        .expect(1)
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    let url = client.url("marketdata/quotes/?ids=aapl-id");
    let first = client.get(&url).await.unwrap_err();
    assert!(
        matches!(
            first,
            BrokerageError::RateLimited {
                retry_after_ms: 30_000
            }
        ),
        "{first:?}"
    );
    let held = client.get(&url).await.unwrap_err();
    assert!(
        matches!(held, BrokerageError::RateLimited { retry_after_ms } if (29_000..=30_000).contains(&retry_after_ms)),
        "{held:?}"
    );
}

#[tokio::test]
async fn warm_sends_nothing_without_a_held_token() {
    let server = MockServer::start().await;
    let (client, rotations) = client(&server);
    client.warm().await;
    assert_eq!(requests(&server).await, 0);
    assert!(rotations.tokens().is_empty());
}

#[tokio::test]
async fn warm_sends_instruments_get_with_a_held_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(granted("refresh-2"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/quotes/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/instruments/"))
        .and(wiremock::matchers::query_param("symbol", "SPY"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;
    let (client, _) = client(&server);
    client
        .get(&client.url("marketdata/quotes/?ids=aapl-id"))
        .await
        .unwrap();
    client.warm().await;
}
