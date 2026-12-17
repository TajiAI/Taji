//! What TradeStation sends, over a loopback `Upstream` with synthetic
//! credentials: the goldens its `Egress` client keeps byte-identical, and
//! the redirect its read client never follows; and, over a gated double of
//! its own, a write racing a mint.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_tradestation::auth::{
    ACCESS_TOKEN, CLIENT_ID as ID, CLIENT_SECRET as SECRET, REFRESH_TOKEN as REFRESH, TokenStore,
};
use taji_tradestation::http::{TsClient, shared_http};
use taji_tradestation::orders::TsOrderRequest;
use taji_tradestation::ratelimit::RateLimits;
use taji_tradestation::stamp::BarUnit;
use taji_tradestation::{Env, TsError, barstream, riskreward};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

const CLIENT_ID: &str = "CID-TEST";
const CLIENT_SECRET: &str = "CS-TEST";
const REFRESH_TOKEN: &str = "RT-TEST";
const ACCESS_1: &str = "AT-TEST-1";
const ACCESS_2: &str = "AT-TEST-2";
const ACCOUNT: &str = "SIM-TEST";

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/tradestation/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

/// A token answer minting `access`; no answer carries a refresh token.
fn minted(access: &str) -> String {
    json!({"access_token": access, "expires_in": 1200}).to_string()
}

/// A store on a login of the synthetic sign-in, holding `access` if given,
/// its token endpoint at `signin`.
fn store(signin: String, access: Option<&str>) -> TokenStore {
    let mut fields = vec![
        (ID, CLIENT_ID),
        (SECRET, CLIENT_SECRET),
        (REFRESH, REFRESH_TOKEN),
    ];
    fields.extend(access.map(|access| (ACCESS_TOKEN, access)));
    let (_, login) = fixed("tradestation", &[ID, REFRESH], &fields);
    TokenStore::new(login, reqwest::Client::new()).with_signin_base(signin)
}

/// A store holding no token.
fn tokens(up: &Upstream) -> TokenStore {
    store(up.http(), None)
}

/// A store holding `ACCESS_1` for twenty minutes.
fn seeded(signin: String) -> TokenStore {
    let mut tokens = store(signin, Some(ACCESS_1));
    tokens.seed_for_test(Duration::from_secs(1200));
    tokens
}

/// A read client on its own `reqwest::Client`, every host re-rooted at `up`.
fn client(up: &Upstream, env: Env, http: reqwest::Client, tokens: TokenStore) -> TsClient {
    TsClient::with_http_and_env("egress", env, http, tokens, Arc::new(RateLimits::new()))
        .with_test_base(up.http())
}

/// One refresh exchange.
#[tokio::test]
async fn mint() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1)).await;
    let mut tokens = tokens(&up);
    assert_eq!(tokens.refresh().await.expect("minted"), 1);
    golden(&golden_at("mint"), &up.sent().await);
}

/// A warm, then the `riskreward` read POST.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(200, "[]").await;
    up.answer(200, "{}").await;
    let client = client(&up, Env::Live, reqwest::Client::new(), seeded(up.http()));
    client.warm().await;
    let legs = [("MSFT 260116C400".to_owned(), 1, "BUY")];
    let body = riskreward::body("1.00", &legs).expect("a body");
    client
        .post_read_json(&riskreward::url(client.base()), &body)
        .await
        .expect("answered");
    golden(&golden_at("rest"), &up.sent().await);
}

/// The order client the brokers build.
fn order_http() -> reqwest::Client {
    taji_brokerage::http::order_client(Duration::from_secs(10))
        .build()
        .expect("an order client")
}

/// One fixed equity limit order on `ACCOUNT`.
fn order() -> serde_json::Value {
    let order = TsOrderRequest {
        account_id: ACCOUNT.to_owned(),
        symbol: "AAPL".to_owned(),
        quantity: "1".to_owned(),
        order_type: "Limit".to_owned(),
        trade_action: "BUY".to_owned(),
        time_in_force: json!({"Duration": "DAY"}),
        route: "Intelligent".to_owned(),
        limit_price: Some("100.00".to_owned()),
        stop_price: None,
        advanced_options: None,
        order_confirm_id: "ocid-TEST".to_owned(),
    };
    serde_json::to_value(&order).expect("serialised")
}

/// On SIM: one equity limit order, a PUT to it and a DELETE of it.
#[tokio::test]
async fn orders() {
    let up = Upstream::start().await;
    up.answer(200, r#"{"Orders":[{"OrderID":"1"}]}"#).await;
    up.answer(200, r#"{"OrderID":"1"}"#).await;
    up.answer(200, r#"{"OrderID":"1"}"#).await;
    let client = client(&up, Env::Sim, order_http(), seeded(up.http()));
    client
        .post_json(&client.v3_url("orderexecution/orders"), &order())
        .await
        .expect("placed");
    let one = client.v3_url("orderexecution/orders/1");
    client
        .put_json(&one, &json!({"LimitPrice": "101.00"}))
        .await
        .expect("replaced");
    client.delete_json(&one).await.expect("cancelled");
    golden(&golden_at("orders"), &up.sent().await);
}

/// One bar stream's CONNECT.
#[tokio::test]
async fn stream() {
    let up = Upstream::start().await;
    up.answer(200, "").await;
    let client = client(&up, Env::Live, reqwest::Client::new(), seeded(up.http()));
    let it = "equity:AAPL".parse().expect("a subject");
    let url = barstream::stream_url(&it, BarUnit::one_minute(), 10, None).expect("a url");
    client.get_stream(&url).await.expect("opened");
    golden(&golden_at("stream"), &up.sent().await);
}

/// On SIM with no token held: the mint, then the order POST on its token.
#[tokio::test]
async fn mint_ahead() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1)).await;
    up.answer(200, r#"{"Orders":[{"OrderID":"1"}]}"#).await;
    let client = client(&up, Env::Sim, order_http(), tokens(&up));
    client
        .post_json(&client.v3_url("orderexecution/orders"), &order())
        .await
        .expect("placed");
    golden(&golden_at("mint_ahead"), &up.sent().await);
}

/// A write answered 401 leaves once: no mint, no second send.
#[tokio::test]
async fn a_401_on_a_write_is_not_resent_and_mints_nothing() {
    let up = Upstream::start().await;
    up.answer(401, r#"{"Error":"Unauthorized","Message":"Unauthorized."}"#)
        .await;
    up.answer(200, &minted(ACCESS_2)).await;
    let client = client(&up, Env::Sim, order_http(), seeded(up.http()));
    let placed = client
        .post_json(&client.v3_url("orderexecution/orders"), &order())
        .await;
    assert!(
        matches!(placed, Err(TsError::Api { status: 401, .. })),
        "{placed:?}"
    );
    let sent = up.sent().await;
    assert_eq!(sent.len(), 1);
    golden(&golden_at("write_401"), &sent);
}

/// A stream opened, the refresh a 401 frame sequences, and the redial's
/// CONNECT on the new token.
#[tokio::test]
async fn a_stream_redial_after_a_refresh_carries_the_new_token() {
    let up = Upstream::start().await;
    up.answer(200, "").await;
    up.answer(200, &minted(ACCESS_2)).await;
    up.answer(200, "").await;
    let client = client(&up, Env::Live, reqwest::Client::new(), seeded(up.http()));
    let it = "equity:AAPL".parse().expect("a subject");
    let url = barstream::stream_url(&it, BarUnit::one_minute(), 10, None).expect("a url");
    client.get_stream(&url).await.expect("opened");
    client.refresh_token().await.expect("minted");
    client.get_stream(&url).await.expect("redialled");
    let bearers: Vec<_> = (up.sent().await.into_iter())
        .map(|sent| match sent {
            Sent::Http {
                method, headers, ..
            } => (method, headers.get("authorization").cloned()),
            _ => panic!("only HTTP"),
        })
        .collect();
    assert_eq!(
        bearers,
        [
            ("GET".to_owned(), Some(format!("Bearer {ACCESS_1}"))),
            ("POST".to_owned(), None),
            ("GET".to_owned(), Some(format!("Bearer {ACCESS_2}"))),
        ]
    );
}

/// A GET answered 401, the mint it provokes, and the GET again on the new
/// token.
#[tokio::test]
async fn auth_retry() {
    let up = Upstream::start().await;
    up.answer(401, r#"{"Error":"Unauthorized","Message":"Unauthorized."}"#)
        .await;
    up.answer(200, &minted(ACCESS_2)).await;
    up.answer(200, "[]").await;
    let client = client(&up, Env::Live, reqwest::Client::new(), seeded(up.http()));
    client
        .get_json(&client.v3_url("brokerage/accounts"))
        .await
        .expect("answered after the mint");
    golden(&golden_at("auth_retry"), &up.sent().await);
}

#[tokio::test]
async fn a_read_redirect_is_not_followed() {
    let (first, second) = (Upstream::start().await, Upstream::start().await);
    second.answer(200, "[]").await;
    first
        .redirect(302, &format!("{}/v3/brokerage/accounts", second.http()))
        .await;
    let client = client(&first, Env::Live, shared_http(), seeded(first.http()));
    let read = client.get_json(&client.v3_url("brokerage/accounts")).await;
    assert!(
        matches!(read, Err(TsError::Api { status: 302, .. })),
        "{read:?}"
    );
    assert_eq!(first.sent().await.len(), 1);
    assert!(second.sent().await.is_empty());
}

/// What the race's double heard: each request's target and `Authorization`.
type Heard = std::sync::Mutex<Vec<(String, Option<String>)>>;

/// The race's loopback token endpoint and order host, one request per
/// connection, each logged as it arrives. The first mint answers an empty
/// token; the second is held until an order has arrived, and that order's
/// answer, a 401, until the mint has been answered. Later orders are placed.
#[derive(Default)]
struct Race {
    heard: Heard,
    mints: AtomicUsize,
    orders: AtomicUsize,
    mint_heard: Notify,
    order_heard: Notify,
    mint_answered: Notify,
}

impl Race {
    async fn start() -> (Arc<Self>, String) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("bound"));
        let race = Arc::new(Self::default());
        let serving = race.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                tokio::spawn(serving.clone().serve(tcp));
            }
        });
        (race, base)
    }

    async fn serve(self: Arc<Self>, mut tcp: TcpStream) {
        let (target, authorization) = request(&mut tcp).await;
        let mint = target == "/oauth/token";
        self.heard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((target, authorization));
        if mint {
            if self.mints.fetch_add(1, Ordering::SeqCst) == 0 {
                let empty = json!({"access_token": "", "expires_in": 1200}).to_string();
                return answer(&mut tcp, 200, &empty).await;
            }
            self.mint_heard.notify_one();
            self.order_heard.notified().await;
            answer(&mut tcp, 200, &minted(ACCESS_2)).await;
            return self.mint_answered.notify_one();
        }
        if self.orders.fetch_add(1, Ordering::SeqCst) == 0 {
            self.order_heard.notify_one();
            self.mint_answered.notified().await;
            let unauthorized = r#"{"Error":"Unauthorized","Message":"Unauthorized."}"#;
            return answer(&mut tcp, 401, unauthorized).await;
        }
        answer(&mut tcp, 200, r#"{"Orders":[{"OrderID":"2"}]}"#).await;
    }
}

/// One HTTP/1.1 request read whole: its target and `Authorization`.
async fn request(tcp: &mut TcpStream) -> (String, Option<String>) {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = tcp.read(&mut chunk).await.expect("a request");
        assert!(n > 0, "the request ended inside its head");
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8(bytes[..head_end].to_vec()).expect("a text head");
    let mut lines = head.lines();
    let target = (lines.next().and_then(|line| line.split(' ').nth(1)))
        .expect("a request line")
        .to_owned();
    let header = |name: &str| {
        (head.lines().skip(1))
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim().to_owned())
    };
    let length: usize = header("content-length").map_or(0, |n| n.parse().expect("a length"));
    while bytes.len() < head_end + length {
        let n = tcp.read(&mut chunk).await.expect("the body");
        assert!(n > 0, "the request ended inside its body");
        bytes.extend_from_slice(&chunk[..n]);
    }
    (target, header("authorization"))
}

async fn answer(tcp: &mut TcpStream, status: u16, body: &str) {
    let reply = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    tcp.write_all(reply.as_bytes()).await.expect("answered");
    tcp.shutdown().await.expect("closed");
}

/// One login, two clients: a mint answering an empty token, then a write
/// sent while a second mint is in flight and answered 401 after it, then a
/// write after it. The racing write leaves exactly once, on the whole token
/// held when it left, never a marker or an empty or part-replaced one, and is
/// not resent on the token the mint brought; the next write carries that one.
#[tokio::test]
async fn a_write_racing_a_mint_is_sent_once_on_a_whole_token() {
    let (race, base) = Race::start().await;
    let mut tokens = store(base.clone(), Some(ACCESS_1));
    tokens.seed_for_test(Duration::from_secs(1200));
    let limits = taji_tradestation::auth::limits(tokens.login());
    let client = || {
        TsClient::with_http_and_env(
            "egress",
            Env::Sim,
            order_http(),
            tokens.clone(),
            limits.clone(),
        )
        .with_test_base(base.clone())
    };
    let (minter, placer) = (client(), client());
    let (url, body) = (placer.v3_url("orderexecution/orders"), order());
    let empty = minter.refresh_token().await;
    let racing = async {
        race.mint_heard.notified().await;
        placer.post_json(&url, &body).await
    };
    let (minted, racing) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(minter.refresh_token(), racing)
    })
    .await
    .expect("the write reached the double while the mint was held");
    placer.post_json(&url, &body).await.expect("placed");
    assert!(matches!(empty, Err(TsError::Auth(_))), "{empty:?}");
    assert_eq!(minted.expect("minted"), 2);
    assert!(
        matches!(racing, Err(TsError::Api { status: 401, .. })),
        "{racing:?}"
    );
    let order = |access: &str| {
        (
            "/v3/orderexecution/orders".to_owned(),
            Some(format!("Bearer {access}")),
        )
    };
    let mint = ("/oauth/token".to_owned(), None);
    let heard = race.heard.lock().expect("heard").clone();
    assert_eq!(
        heard,
        [mint.clone(), mint, order(ACCESS_1), order(ACCESS_2)]
    );
}
