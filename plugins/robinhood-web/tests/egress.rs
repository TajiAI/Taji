//! What Robinhood web sends, over a loopback `Upstream` with synthetic
//! credentials: the goldens its `Egress` client keeps byte-identical, the
//! redirects its client does not follow, and the hosts its login was not
//! granted, which hear nothing.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use taji_brokerage::data_request::Access;
use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant, Login};
use taji_brokerage::{BrokerageError, DataProduct, InstrumentClass, Subject};
use taji_plugin::Cx;
use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
use taji_plugin::vendor::{
    Env, Gate, Host, Plan, SOCKETS, Source as _, Span, VendorError, Warm, Words,
};
use taji_robinhood_web::client::{STREAM_TOKEN, WebClient};
use taji_robinhood_web::dxlink::{Conn, Frame, Kind, Lost};
use taji_robinhood_web::source::RobinhoodWeb;
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroizing;

const REFRESH_ONE: &str = "RT-TEST-ONE";
const REFRESH_TWO: &str = "RT-TEST-TWO";
const DEVICE: &str = "DEVICE-TEST";
const ACCESS_ONE: &str = "AT-TEST-ONE";
const ACCESS_TWO: &str = "AT-TEST-TWO";
const DXLINK: &str = "DX-TEST";

/// The md socket's path, as the vendor's.
const MD_PATH: &str = "/marketdata/streaming/legend/v2/";

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/robinhood-web/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

/// The synthetic pair's login, granted loopback alone.
fn pair() -> Login {
    let (_, login) = fixed(
        "robinhood-web",
        &[DEVICE_TOKEN, REFRESH_TOKEN],
        &[(DEVICE_TOKEN, DEVICE), (REFRESH_TOKEN, REFRESH_ONE)],
    );
    login
}

/// A client on `login`, every REST host at `up` and the md socket at `md`.
fn on(login: Login, up: &Upstream, md: &str) -> WebClient {
    WebClient::new(login).expect("a client").at(&up.http(), md)
}

/// A client on the synthetic pair, every REST host at `up` and the md socket
/// at `md`.
fn client(up: &Upstream, md: &str) -> WebClient {
    on(pair(), up, md)
}

/// The md socket at `up`.
fn md(up: &Upstream) -> String {
    format!("{}{MD_PATH}", up.ws())
}

/// A grant answer minting `access`, rotating to `rotated` if any, good for
/// `expires_in` seconds.
fn granted(access: &str, rotated: Option<&str>, expires_in: i64) -> String {
    let mut body =
        json!({"access_token": access, "expires_in": expires_in, "token_type": "Bearer"});
    if let Some(rotated) = rotated {
        body["refresh_token"] = rotated.into();
    }
    body.to_string()
}

/// The streaming token's answer, naming `wss_url`.
fn streaming(wss_url: &str) -> String {
    json!({
        "status": "SUCCESS",
        "data": {"status": "SUCCESS", "data": {
            "token": DXLINK, "wss_url": wss_url, "expiration": "x",
            "ttl_ms": "14400000", "dxfeed_id": "x",
        }},
    })
    .to_string()
}

/// `sent` with the streaming token's random `session_id` named `SESSION` and
/// the grant form's vendor `client_id` named `CLIENT`.
fn steady(mut sent: Vec<Sent>) -> Vec<Sent> {
    for item in &mut sent {
        if let Sent::Http { target, body, .. } = item {
            *target = named(target, "session_id", "SESSION");
            if let Ok(form) = std::str::from_utf8(body) {
                *body = named(form, "client_id", "CLIENT").into_bytes();
            }
        }
    }
    sent
}

/// `text` with `key`'s value, up to the next `&`, replaced by `name`.
fn named(text: &str, key: &str, name: &str) -> String {
    let Some((head, tail)) = text.split_once(&format!("{key}=")) else {
        return text.to_owned();
    };
    let rest = tail.find('&').map_or("", |at| &tail[at..]);
    format!("{head}{key}={name}{rest}")
}

/// One refresh grant, refused as spent: nothing follows it.
#[tokio::test]
async fn grant() {
    let up = Upstream::start().await;
    up.answer(401, r#"{"error":"invalid_grant"}"#).await;
    let client = client(&up, &md(&up));
    let refused = client
        .get(&client.url("marketdata/quotes/?ids=aapl-id"))
        .await;
    assert!(refused.is_err());
    golden(&golden_at("grant"), &steady(up.sent().await));
}

/// The grant, then the pairs listing and a news page.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    for _ in 0..2 {
        up.answer(200, r#"{"results": []}"#).await;
    }
    let client = client(&up, &md(&up));
    for url in [
        client.nummus_url("currency_pairs/"),
        client.dora_url("feed/instrument/aapl-id/?size=10"),
    ] {
        client.get(&url).await.expect("read");
    }
    golden(&golden_at("rest"), &steady(up.sent().await));
}

/// A host holding one gate and warming nothing, so no warm read races the
/// golden.
struct Gated(Arc<Gate>);

impl Host for Gated {
    fn gate(&self, _: &str) -> Result<Arc<Gate>, VendorError> {
        Ok(self.0.clone())
    }
    fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
        None
    }
    fn seat_grants(&self, _: &str, _: Plan) {}
    fn forget_grants(&self, _: &str) {}
    fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
        None
    }
    fn lapse(&self, _: &str, _: &str) {}
    fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
    fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
        None
    }
}

/// An equity's point quote through the seated source: the grant, the
/// instrument lookup, then the web app's snapshot query.
#[tokio::test]
async fn quote() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    up.answer(200, r#"{"results": [{"id": "aapl-id", "symbol": "AAPL"}]}"#)
        .await;
    let quoted = json!({"results": [{"symbol": "AAPL", "last_trade_price": "270.5000",
        "bid_price": "270.4000", "ask_price": "270.6000", "bid_size": 100, "ask_size": 200,
        "venue_last_trade_time": "2026-11-05T16:00:00Z", "venue_bid_time": "2026-11-05T16:00:01Z",
        "venue_ask_time": "2026-11-05T16:00:02Z", "instrument_id": "aapl-id"}]});
    up.answer(200, &quoted.to_string()).await;
    let web = RobinhoodWeb::on(client(&up, &md(&up)));
    let host: Arc<dyn Host> = Arc::new(Gated(Arc::new(Gate::new(SOCKETS))));
    let cx = Cx::hub(
        Arc::downgrade(&host),
        tokio::runtime::Handle::current(),
        "robinhood-web",
    );
    web.seat(&cx).expect("seated");
    let aapl: Subject = "equity:AAPL".parse().expect("a subject");
    web.quote(&cx, &aapl, &Words::new(), 0)
        .await
        .expect("quoted");
    golden(&golden_at("quote"), &steady(up.sent().await));
}

/// A read answered 401: the access token minted again on the rotated
/// refresh token, then the read once more.
#[tokio::test]
async fn auth_retry() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    up.answer(401, "{}").await;
    up.answer(200, &granted(ACCESS_TWO, None, 734_000)).await;
    up.answer(200, r#"{"results": []}"#).await;
    let client = client(&up, &md(&up));
    client
        .get(&client.url("instruments/?symbol=AAPL"))
        .await
        .expect("read on the second token");
    golden(&golden_at("auth_retry"), &steady(up.sent().await));
}

/// An access token inside the refresh margin is granted again before the
/// next read, its form carrying the rotated refresh token.
#[tokio::test]
async fn rotate() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 60))
        .await;
    up.answer(200, r#"{"results": []}"#).await;
    up.answer(200, &granted(ACCESS_TWO, None, 734_000)).await;
    up.answer(200, r#"{"results": []}"#).await;
    let client = client(&up, &md(&up));
    let url = client.url("marketdata/quotes/?ids=aapl-id");
    for _ in 0..2 {
        client.get(&url).await.expect("read");
    }
    let sent = up.sent().await;
    let Sent::Http { body, .. } = &sent[2] else {
        panic!("the second grant is the third request");
    };
    assert!(String::from_utf8_lossy(body).contains(&format!("refresh_token={REFRESH_TWO}")));
    golden(&golden_at("rotate"), &steady(sent));
}

/// The streaming token, the md socket's upgrade, `SETUP`, `AUTH`, and each
/// channel's request and setup, the socket answering as the stream's tests'
/// `Peer::handshake(true)`, then a keepalive after each setup, which the
/// test reads so every setup has landed.
#[tokio::test]
async fn socket() {
    let up = Upstream::start().await;
    let md = md(&up);
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    up.answer(200, &streaming(&md)).await;
    let text = |frame: serde_json::Value| Message::text(frame.to_string());
    let mut script = vec![
        text(
            json!({"type": "SETUP", "channel": 0, "keepaliveTimeout": 60, "acceptKeepaliveTimeout": 60, "version": "1.0-2.8.6", "source": "rh_md"}),
        ),
        text(json!({"type": "AUTH_STATE", "channel": 0, "state": "UNAUTHORIZED"})),
        text(json!({"type": "AUTH_STATE", "channel": 0, "state": "AUTHORIZED"})),
    ];
    script.extend(Kind::ALL.map(|kind| {
        text(json!({"type": "CHANNEL_OPENED", "channel": kind.channel(), "service": "FEED", "version": 1, "parameters": {"contract": "AUTO", "subFormat": "LIST"}}))
    }));
    script.extend(Kind::ALL.map(|_| text(json!({"type": "KEEPALIVE", "channel": 0}))));
    up.say(script).await;
    let client = client(&up, &md);
    let mut conn = Conn::open(&client).await.expect("the socket opens");
    for _ in Kind::ALL {
        assert!(matches!(conn.next().await, Ok(Frame::Keepalive)));
    }
    let sent = steady(up.sent().await);
    let Sent::Http { target, .. } = &sent[1] else {
        panic!("the streaming token is the second request");
    };
    assert!(target.starts_with(&format!("/{STREAM_TOKEN}?session_id=SESSION")));
    golden(&golden_at("socket"), &sent);
}

/// Whether anything reached the place every redirect here names.
fn redirected(sent: &[Sent]) -> bool {
    sent.iter()
        .any(|item| matches!(item, Sent::Http { target, .. } if target == "/elsewhere"))
}

/// A read answered with a redirect is that answer: the bearer is not sent on.
#[tokio::test]
async fn a_read_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    let client = client(&up, &md(&up));
    let got = client
        .get(&client.url("marketdata/quotes/?ids=aapl-id"))
        .await;
    assert!(got.is_err());
    let sent = up.sent().await;
    assert!(!redirected(&sent), "the redirect was followed");
    assert_eq!(sent.len(), 2, "the grant and one read");
}

/// The grant answered with a redirect is that answer: the refresh token is
/// not sent on.
#[tokio::test]
async fn a_grant_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    let client = client(&up, &md(&up));
    let got = client
        .get(&client.url("marketdata/quotes/?ids=aapl-id"))
        .await;
    assert!(got.is_err());
    assert!(!redirected(&up.sent().await), "the redirect was followed");
}

/// The synthetic pair's login, granted only the vendor's host.
fn vendor_only() -> Login {
    Egress::new().admit(Grant {
        plugin: "robinhood-web",
        record: "robinhood-web",
        identity: &[DEVICE_TOKEN, REFRESH_TOKEN],
        fields: vec![
            (DEVICE_TOKEN, Zeroizing::new(DEVICE.into())),
            (REFRESH_TOKEN, Zeroizing::new(REFRESH_ONE.into())),
        ],
        hosts: &["api.robinhood.com"],
        reveal: &[],
    })
}

/// A login granted the vendor's host alone sends nothing to loopback: the
/// grant is refused unsent, so no read follows it.
#[tokio::test]
async fn a_send_to_an_ungranted_host_reaches_nothing() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    let client = on(vendor_only(), &up, &md(&up));
    let refused = client
        .get(&client.url("marketdata/quotes/?ids=aapl-id"))
        .await;
    assert!(
        matches!(refused, Err(BrokerageError::Unsupported(_))),
        "refused unsent"
    );
    assert!(up.sent().await.is_empty(), "loopback heard nothing");
}

/// A socket on a host the login was not granted is never upgraded: its
/// handshake carries no token, and no `AUTH` frame is sent.
#[tokio::test]
async fn a_socket_on_an_ungranted_host_hears_no_token() {
    let up = Upstream::start().await;
    let elsewhere = format!("{}{MD_PATH}", up.ws().replacen("127.0.0.1", "localhost", 1));
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 734_000))
        .await;
    up.answer(200, &streaming(&elsewhere)).await;
    let client = on(pair(), &up, &elsewhere);
    let lost = Conn::open(&client)
        .await
        .err()
        .expect("the socket is refused");
    assert!(matches!(lost, Lost::Over(_)), "refused for good");
    let sent = up.sent().await;
    assert_eq!(
        sent.len(),
        2,
        "the grant and the streaming token, no upgrade"
    );
    assert!(
        !sent
            .iter()
            .any(|item| matches!(item, Sent::Handshake { .. } | Sent::Frame { .. })),
        "the socket heard nothing"
    );
}
