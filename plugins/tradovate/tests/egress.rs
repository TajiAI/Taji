//! What Tradovate sends, over a loopback `Upstream` with synthetic values:
//! the goldens its `Egress` client keeps byte-identical, the redirects its
//! client never follows, a 401'd order write that leaves once, and a host the
//! login was not granted hearing nothing.

use std::sync::Arc;
use std::time::Duration;

use jiff::SignedDuration;
use rust_decimal::Decimal;
use serde_json::json;
use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::traits::{ExecutionOps, VenueReads};
use taji_brokerage::{EquitySession, ReplaceRequest};
use taji_tradovate::{self as tv, Session, TradovateError, wake};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;
use zeroize::Zeroizing;

const NAME: &str = "name-test";
const CID: &str = "cid-test";
const SEC: &str = "sec-test";
const DEVICE: &str = "device-test";
const ACCESS_1: &str = "at-test-one";
const ACCESS_2: &str = "at-test-two";
const MD: &str = "md-test-one";

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/tradovate/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

/// A sign-in or renewal answer minting `access`, living `mins` minutes.
fn minted(access: &str, mins: i64) -> String {
    json!({
        "accessToken": access,
        "mdAccessToken": MD,
        "expirationTime": (taji_plugin::clock::now() + SignedDuration::from_mins(mins)).to_string(),
        "userId": 1234567,
        "name": NAME,
    })
    .to_string()
}

const IDENTITY: &[&str] = &[tv::NAME, tv::PASSWORD, tv::CID, tv::SEC, tv::DEVICE_ID];

/// The synthetic login's fields, its password `pw-test-<case>` as each
/// golden carries it.
fn fields(password: &str) -> [(&'static str, &str); 5] {
    [
        (tv::NAME, NAME),
        (tv::PASSWORD, password),
        (tv::CID, CID),
        (tv::SEC, SEC),
        (tv::DEVICE_ID, DEVICE),
    ]
}

/// A session on `up`'s `/v1` signing in with the synthetic login, granted
/// the loopback.
fn session(up: &Upstream, case: &str) -> Arc<Session> {
    let password = format!("pw-test-{case}");
    let (_, login) = fixed("tradovate", IDENTITY, &fields(&password));
    Session::shared(&format!("{}/v1", up.http()), login, None)
}

/// One sign-in.
#[tokio::test]
async fn login() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    assert_eq!(
        session(&up, "login").user_id().await.expect("signed in"),
        1234567
    );
    golden(&golden_at("login"), &up.sent().await);
}

/// A sign-in inside its last fifteen minutes, its renewal, and a read on the
/// renewed token.
#[tokio::test]
async fn renew() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 10)).await;
    up.answer(200, &minted(ACCESS_2, 90)).await;
    up.answer(200, "[]").await;
    let session = session(&up, "renew");
    session.user_id().await.expect("signed in");
    session.get("/account/list").await.expect("read");
    golden(&golden_at("renew"), &up.sent().await);
}

/// A sign-in, two reads, a search, a read POST and the warm call.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    up.answer(200, "[]").await;
    up.answer(200, r#"{"id":3570,"name":"MNQZ6"}"#).await;
    up.answer(200, "[]").await;
    up.answer(200, r#"{"totalCashValue":50000,"netLiq":50000}"#)
        .await;
    up.answer(200, "{}").await;
    let session = session(&up, "rest");
    session.get("/account/list").await.expect("listed");
    session
        .get("/contract/find?name=MNQZ6")
        .await
        .expect("found");
    // `source.rs`'s `suggest` path, as the docs' `GET /contract/suggest`.
    session
        .get("/contract/suggest?t=MNQ&l=5")
        .await
        .expect("suggested");
    tv::TradovateReads::new(session.clone(), 1234567)
        .money("acct-test")
        .await
        .expect("cash");
    session.warm().await;
    golden(&golden_at("rest"), &up.sent().await);
}

/// A sign-in, then a limit placed, repriced and cancelled through the
/// broker: the bodies `broker.rs` builds.
#[tokio::test]
async fn orders() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    up.answer(200, r#"{"id":3570,"name":"MNQZ6"}"#).await;
    up.answer(200, r#"{"failureReason":"Success","orderId":1234567}"#)
        .await;
    up.answer(
        200,
        r#"[{"id":7,"orderId":1234567,"orderQty":1,"orderType":"Limit","price":21000.25,"timeInForce":"Day"}]"#,
    )
    .await;
    up.answer(200, "[]").await;
    up.answer(200, r#"{"failureReason":"Success","commandId":1234568}"#)
        .await;
    up.answer(200, r#"{"failureReason":"Success","commandId":1234569}"#)
        .await;
    let account = tv::Account {
        id: 1234567,
        name: "acct-test".into(),
        kind: "customer".into(),
    };
    let broker = tv::TradovateBroker::new(
        session(&up, "orders"),
        account,
        "tradovate_paper_0000".into(),
    );
    let limit = OrderIntent {
        intent_id: Uuid::from_u128(1),
        account: "tradovate_paper_0000".into(),
        source: OrderSource::Human,
        ref_price: Decimal::new(21000, 0),
        ref_price_asof: taji_plugin::clock::now(),
        kind: OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(Decimal::new(2_100_025, 2))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        hedge_ref: None,
    };
    let placed = broker.place_order("", &limit).await.expect("placed");
    let mut reprice = ReplaceRequest::new(None, Some(Decimal::new(2_100_050, 2)), None).unwrap();
    reprice.source = Some(OrderSource::Human);
    broker
        .replace_order("", &placed.order_id, &reprice)
        .await
        .expect("modified");
    broker
        .cancel_order("", &placed.order_id)
        .await
        .expect("cancelled");
    golden(&golden_at("orders"), &up.sent().await);
}

/// A sign-in, the sync socket's handshake, `authorize` and `syncrequest`,
/// taken at the sync's wake, before the first heartbeat.
#[tokio::test]
async fn sync() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    up.say(vec![
        Message::text("o"),
        Message::text(r#"a[{"s":200,"i":0}]"#),
        Message::text(r#"a[{"s":200,"i":1,"d":{}}]"#),
    ])
    .await;
    let mut woke = wake(
        session(&up, "sync"),
        format!("{}/v1/websocket", up.ws()),
        1234567,
    );
    tokio::time::timeout(Duration::from_secs(60), woke.recv())
        .await
        .expect("synced before the first heartbeat")
        .expect("a wake");
    golden(&golden_at("sync"), &up.sent().await);
}

/// A 3xx is the caller's answer: the host it names hears nothing.
async fn not_followed(first: &Upstream, second: &Upstream, call: &str) {
    assert!(
        second.sent().await.is_empty(),
        "{call} followed to the second host"
    );
    assert!(!first.sent().await.is_empty());
}

#[tokio::test]
async fn a_login_redirect_is_not_followed() {
    let (first, second) = (Upstream::start().await, Upstream::start().await);
    second.answer(200, &minted(ACCESS_1, 90)).await;
    first
        .redirect(
            307,
            &format!("{}/v1/auth/accesstokenrequest", second.http()),
        )
        .await;
    let signed = session(&first, "a_login_redirect_is_not_followed")
        .user_id()
        .await;
    assert!(
        matches!(signed, Err(TradovateError::Http { status: 307, .. })),
        "{signed:?}"
    );
    not_followed(&first, &second, "the sign-in").await;
}

#[tokio::test]
async fn a_read_redirect_is_not_followed() {
    let (first, second) = (Upstream::start().await, Upstream::start().await);
    second.answer(200, "[]").await;
    first.answer(200, &minted(ACCESS_1, 90)).await;
    first
        .redirect(302, &format!("{}/v1/account/list", second.http()))
        .await;
    let read = session(&first, "a_read_redirect_is_not_followed")
        .get("/account/list")
        .await;
    assert!(
        matches!(read, Err(TradovateError::Http { status: 302, .. })),
        "{read:?}"
    );
    not_followed(&first, &second, "the read").await;
}

#[tokio::test]
async fn a_write_redirect_is_not_followed() {
    let (first, second) = (Upstream::start().await, Upstream::start().await);
    second.answer(200, r#"{"orderId":1234567}"#).await;
    first.answer(200, &minted(ACCESS_1, 90)).await;
    first
        .redirect(307, &format!("{}/v1/order/placeorder", second.http()))
        .await;
    let placed = session(&first, "a_write_redirect_is_not_followed")
        .post_write("/order/placeorder", &json!({"accountSpec": "acct-test"}))
        .await;
    assert!(
        matches!(placed, Err(TradovateError::Http { status: 307, .. })),
        "{placed:?}"
    );
    not_followed(&first, &second, "the place").await;
}

/// A place answered 401 leaves once: `GET /auth/me` on its token answers,
/// so no sign-in or renewal follows it, and nothing sends it again.
#[tokio::test]
async fn a_401_on_a_place_is_sent_once() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    up.answer(401, r#"{"errorText":"Access is denied"}"#).await;
    up.answer(200, "{}").await;
    up.answer(200, &minted(ACCESS_2, 90)).await;
    let placed = session(&up, "a_401_on_a_place_is_sent_once")
        .post_write("/order/placeorder", &json!({"accountSpec": "acct-test"}))
        .await;
    assert!(
        matches!(placed, Err(TradovateError::Http { status: 401, .. })),
        "{placed:?}"
    );
    let sent: Vec<String> = (up.sent().await.into_iter())
        .filter_map(|sent| match sent {
            Sent::Http { method, target, .. } => Some(format!("{method} {target}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        sent,
        [
            "POST /v1/auth/accesstokenrequest",
            "POST /v1/order/placeorder",
            "GET /v1/auth/me"
        ]
    );
}

/// A login granted only the demo host sends nothing to another: refused
/// before any byte leaves, and read as unsent.
#[tokio::test]
async fn a_host_the_login_was_not_granted_hears_nothing() {
    let up = Upstream::start().await;
    up.answer(200, &minted(ACCESS_1, 90)).await;
    let login = Egress::new().admit(Grant {
        plugin: "tradovate",
        record: "tradovate",
        identity: IDENTITY,
        fields: (fields("pw-test-refused").into_iter())
            .map(|(name, value)| (name, Zeroizing::new(value.to_owned())))
            .collect(),
        hosts: &["demo.tradovateapi.com"],
        reveal: &[],
    });
    let session = Session::shared(&format!("{}/v1", up.http()), login, None);
    let signed = session.user_id().await;
    assert!(
        matches!(signed, Err(TradovateError::Connect(_))),
        "{signed:?}"
    );
    assert!(matches!(
        taji_brokerage::BrokerageError::from(signed.unwrap_err()),
        taji_brokerage::BrokerageError::NotSent(_)
    ));
    assert!(up.sent().await.is_empty());
}

/// Formatting a Tradovate `Login` with `Debug` leaks no secret field.
#[test]
fn no_secret_formats_in_a_tradovate_logins_debug() {
    let (_, login) = fixed("tradovate", IDENTITY, &fields("pw-test-secret"));
    let shown = format!("{login:?}");
    for secret in [NAME, "pw-test-secret", CID, SEC, DEVICE] {
        assert!(!shown.contains(secret), "{shown} leaked {secret}");
    }
    assert!(shown.starts_with("Login { "), "{shown}");
    let marker = format!("{:?}", login.secret(tv::PASSWORD));
    assert!(!marker.contains("pw-test-secret"), "{marker}");
}
