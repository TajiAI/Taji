//! What Schwab sends, over a loopback `Upstream` with synthetic credentials:
//! the goldens its `Egress` client keeps byte-identical, the redirects its
//! token endpoint and REST client never follow, and the streamer host it never
//! logs in to.

use std::time::Duration;

use serde_json::json;
use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::{LiveStream, StreamStatus, Subject};
use taji_schwab::auth::{
    ACCESS_TOKEN, CLIENT_ID as ID, CLIENT_SECRET as SECRET, REFRESH_TOKEN as REFRESH,
};
use taji_schwab::stream::{SchwabStream, Service};
use taji_schwab::{SchwabClient, SchwabError, TokenStore, market};
use tokio_tungstenite::tungstenite::Message;

const CLIENT_ID: &str = "CID-TEST";
const CLIENT_SECRET: &str = "CS-TEST";
const REFRESH_TOKEN: &str = "RT-TEST";
const ACCESS_ONE: &str = "AT-TEST-ONE";
const ACCESS_TWO: &str = "AT-TEST-TWO";
const ORDERS: &str = "/trader/v1/accounts/HASH-TEST/orders";
/// Far past any test's end.
const LATER: i64 = 4_000_000_000;

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/schwab/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

/// A token answer minting `access`; no answer carries a refresh token.
fn minted(access: &str) -> String {
    json!({"access_token": access, "expires_in": 1800}).to_string()
}

/// A store on a login of the synthetic sign-in, holding `access` if given,
/// its token endpoint at `up`.
fn store(up: &Upstream, access: Option<&str>) -> TokenStore {
    let mut fields = vec![
        (ID, CLIENT_ID),
        (SECRET, CLIENT_SECRET),
        (REFRESH, REFRESH_TOKEN),
    ];
    fields.extend(access.map(|access| (ACCESS_TOKEN, access)));
    let (_, login) = fixed("schwab", &[ID, REFRESH], &fields);
    TokenStore::new(login, &up.http())
}

/// A store holding no token.
fn tokens(up: &Upstream) -> TokenStore {
    store(up, None)
}

/// A client at `up` holding `ACCESS_ONE`.
fn client(up: &Upstream) -> SchwabClient {
    SchwabClient::new(&up.http(), store(up, Some(ACCESS_ONE)).seeded(LATER))
}

/// One refresh grant.
#[tokio::test]
async fn mint() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_ONE)).await;
    tokens(&up).token().await.expect("minted");
    golden(&golden_at("mint"), &up.sent().await);
}

/// A warm, then one `quotes` read.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    up.answer(200, "{}").await;
    let client = client(&up);
    client.warm().await;
    market::quotes(&client, &["AAPL".into()])
        .await
        .expect("answered");
    golden(&golden_at("rest"), &up.sent().await);
}

/// A read answered 401: one mint, one resend on the new token.
#[tokio::test]
async fn auth_retry() {
    let up = Upstream::start().await;
    up.answer(401, "{}").await;
    up.answer(200, &minted(ACCESS_TWO)).await;
    up.answer(200, "{}").await;
    market::quotes(&client(&up), &["AAPL".into()])
        .await
        .expect("answered");
    golden(&golden_at("auth_retry"), &up.sent().await);
}

/// An order POST answered 401: one mint, the one resend Schwab's write path
/// makes, to the loopback alone.
#[tokio::test]
async fn write() {
    let up = Upstream::start().await;
    up.answer(401, "{}").await;
    up.answer(200, &minted(ACCESS_TWO)).await;
    up.answer(201, "").await;
    let order =
        json!({"orderType": "LIMIT", "session": "NORMAL", "duration": "DAY", "price": "1.00"});
    client(&up)
        .write(reqwest::Method::POST, ORDERS, Some(&order))
        .await
        .expect("placed");
    golden(&golden_at("write"), &up.sent().await);
}

/// The streamer: `userPreference`, the handshake, `LOGIN` and one `SUBS`.
#[tokio::test]
async fn stream() {
    let up = Upstream::start().await;
    let prefs = json!({"streamerInfo": [{
        "streamerSocketUrl": up.ws(),
        "schwabClientCustomerId": "CUSTOMER-TEST",
        "schwabClientCorrelId": "CORREL-TEST",
        "schwabClientChannel": "N9",
        "schwabClientFunctionId": "APIAPP",
    }]});
    up.answer(200, &prefs.to_string()).await;
    let login = json!({"response": [{
        "service": "ADMIN", "command": "LOGIN", "requestid": "0",
        "content": {"code": 0, "msg": "server=test;status=PN"},
    }]});
    let heartbeat = json!({"notify": [{"heartbeat": "0"}]});
    up.say(vec![
        Message::text(heartbeat.to_string()),
        Message::text(login.to_string()),
    ])
    .await;
    let stream = SchwabStream::of(client(&up));
    let aapl: Subject = "equity:AAPL".parse().expect("an item");
    let _quotes = stream
        .subscribe(Service::LevelOneEquities, &aapl)
        .expect("subscribed");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    // The GET, the handshake, `LOGIN` and `SUBS`.
    while up.sent().await.len() < 4 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the streamer logs in and subscribes"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    golden(&golden_at("stream"), &up.sent().await);
}

/// A streamer URL on a host the login was not granted: the socket opens, but
/// its `LOGIN` frame is refused, so the access token never reaches that host.
#[tokio::test]
async fn a_streamer_on_an_ungranted_host_hears_no_login() {
    let up = Upstream::start().await;
    let prefs = json!({"streamerInfo": [{
        "streamerSocketUrl": up.ws().replace("127.0.0.1", "localhost"),
        "schwabClientCustomerId": "CUSTOMER-TEST",
        "schwabClientCorrelId": "CORREL-TEST",
        "schwabClientChannel": "N9",
        "schwabClientFunctionId": "APIAPP",
    }]});
    up.answer(200, &prefs.to_string()).await;
    let stream = SchwabStream::of(client(&up));
    let aapl: Subject = "equity:AAPL".parse().expect("an item");
    let mut status = stream.stream_status_rx(&aapl).expect("a status");
    let _quotes = stream
        .subscribe(Service::LevelOneEquities, &aapl)
        .expect("subscribed");
    // The refused `LOGIN` ends the session: its next word is the redial, after any frame it sent.
    let next = tokio::time::timeout(Duration::from_secs(60), status.recv())
        .await
        .expect("the streamer dials")
        .expect("a status");
    assert_eq!(next, StreamStatus::Reconnecting);
    assert!(
        !(up.sent().await.iter()).any(|s| matches!(s, Sent::Frame { .. })),
        "no frame reached the ungranted host"
    );
}

/// A read answered with a redirect is that answer: the bearer is not sent on.
#[tokio::test]
async fn a_read_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(200, "{}").await;
    let got = market::quotes(&client(&up), &["AAPL".into()]).await;
    assert!(
        matches!(got, Err(SchwabError::Status { status: 307, .. })),
        "{got:?}"
    );
    assert_eq!(
        up.sent().await.len(),
        1,
        "one request, never the redirect's"
    );
}

/// An order POST answered with a redirect is that answer: the order is not sent twice.
#[tokio::test]
async fn a_write_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(201, "").await;
    let got = client(&up)
        .write(reqwest::Method::POST, ORDERS, Some(&json!({})))
        .await;
    assert!(
        matches!(got, Err(SchwabError::Status { status: 307, .. })),
        "{got:?}"
    );
    assert_eq!(
        up.sent().await.len(),
        1,
        "one request, never the redirect's"
    );
}

/// A refresh answered with a redirect is that answer: the Basic credential
/// and the refresh token are not sent on.
#[tokio::test]
async fn a_mint_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(200, &minted(ACCESS_ONE)).await;
    let got = tokens(&up).token().await;
    assert!(
        matches!(got, Err(SchwabError::Auth(ref why)) if why == "token endpoint returned 307"),
        "{got:?}"
    );
    assert_eq!(
        up.sent().await.len(),
        1,
        "one request, never the redirect's"
    );
}
