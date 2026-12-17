//! What Alpaca sends, over a loopback `Upstream` with a synthetic pair: the
//! goldens its `Egress` client keeps byte-identical, the redirect its data
//! client never follows, and the place a login's hosts refuse.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use taji_alpaca::AlpacaClient;
use taji_alpaca::exec::http::{AlpacaHttpClient, SubmitError};
use taji_alpaca::exec::orders::AlpacaOrderRequest;
use taji_alpaca::exec::ws::run_trade_updates;
use taji_alpaca::link::{ProbeOutcome, ValidationOutcome, sip_tier, validate};
use taji_alpaca::live::Channel;
use taji_alpaca::ratelimit::RateLimits;
use taji_plugin::vendor::brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_plugin::vendor::brokerage::egress::{Egress, Grant, Login};
use taji_plugin::vendor::brokerage::{HistoricalData, Subject};
use taji_plugin::vendor::types::Timeframe;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;

const KEY: &str = "PK-TEST";
const SECRET: &str = "SK-TEST";
/// 2024-01-02 14:30 UTC.
const FROM: i64 = 1_704_205_800;

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/alpaca/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

fn login() -> Login {
    fixed("alpaca", &["key"], &[("key", KEY), ("secret", SECRET)]).1
}

fn http_client(up: &Upstream) -> AlpacaHttpClient {
    AlpacaHttpClient::new(up.http(), login(), 30, Arc::new(RateLimits::new())).expect("a client")
}

/// The data client, its trading host `trading`.
fn data_client(trading: &str) -> AlpacaClient {
    AlpacaClient::new(login(), trading, Arc::new(RateLimits::new()))
}

fn it(text: &str) -> Subject {
    text.parse().expect("a subject")
}

/// Waits until `up` has heard `n` items.
async fn heard(up: &Upstream, n: usize) -> Vec<Sent> {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let sent = up.sent().await;
            if sent.len() >= n {
                return sent;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("heard in time")
}

/// The account, one equity limit order, its cancel.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    let account = json!({
        "id": "acct-TEST", "account_number": "TEST", "status": "ACTIVE", "currency": "USD",
        "cash": "1000", "equity": "1000", "buying_power": "1000", "regt_buying_power": "1000",
        "multiplier": "1", "shorting_enabled": false, "trading_blocked": false,
        "account_blocked": false
    });
    up.answer(200, &account.to_string()).await;
    up.answer(
        403,
        r#"{"code":40310000,"message":"insufficient buying power"}"#,
    )
    .await;
    up.answer(204, "").await;
    let http = http_client(&up);
    http.get_account().await.expect("the account");
    let order = AlpacaOrderRequest {
        symbol: "AAPL".into(),
        qty: Some("1".into()),
        notional: None,
        side: "buy".into(),
        order_type: "limit".into(),
        time_in_force: "day".into(),
        client_order_id: "coid-TEST".into(),
        position_intent: None,
        trail_price: None,
        trail_percent: None,
        limit_price: Some("100.00".into()),
        extended_hours: None,
        stop_price: None,
        order_class: None,
        take_profit: None,
        stop_loss: None,
    };
    let _ = http.submit_order(&order).await;
    http.cancel_order("order-TEST").await.expect("cancelled");
    golden(&golden_at("rest"), &up.sent().await);
}

/// One bars page with fixed bounds, then a warm: the data host's requests,
/// then the trading host's clock.
#[tokio::test]
async fn data() {
    let (up, trading) = (Upstream::start().await, Upstream::start().await);
    up.answer(
        200,
        r#"{"bars":{"AAPL":[{"t":"2024-01-02T14:30:00Z","o":1,"h":2,"l":0.5,"c":1.5,"v":10,"vw":1.2,"n":3}]},"next_page_token":null}"#,
    )
    .await;
    up.answer(200, "{}").await;
    trading.answer(200, "{}").await;
    let client = data_client(&trading.http()).with_data_url(&up.http());
    let bars = client
        .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, FROM, FROM + 3_600)
        .await
        .expect("one page");
    assert_eq!(bars.len(), 1);
    client.warm(1).await;
    let mut sent = up.sent().await;
    sent.extend(trading.sent().await);
    golden(&golden_at("data"), &sent);
}

/// The trading stream's handshake, auth and listen frames.
#[tokio::test]
async fn trade_updates() {
    let up = Upstream::start().await;
    let authorized = json!({"stream": "authorization", "data": {"action": "authenticate", "status": "authorized"}});
    up.say(vec![Message::binary(authorized.to_string().into_bytes())])
        .await;
    let (updates, _) = broadcast::channel(8);
    let (wake, mut woke) = broadcast::channel(8);
    let run = tokio::spawn(run_trade_updates(
        format!("{}/stream", up.ws()),
        login(),
        "acct-TEST".into(),
        updates,
        wake,
    ));
    tokio::time::timeout(Duration::from_secs(60), woke.recv())
        .await
        .expect("listening in time")
        .expect("woken");
    let sent = heard(&up, 3).await;
    run.abort();
    golden(&golden_at("trade_updates"), &sent);
}

/// The data socket's handshake, msgpack auth and one symbol's trades subscribe.
#[tokio::test]
async fn stream() {
    let up = Upstream::start().await;
    let ack = |msg: &str| {
        Message::binary(
            rmp_serde::to_vec_named(&vec![json!({"T": "success", "msg": msg})])
                .expect("an ack encodes"),
        )
    };
    up.say(vec![ack("connected"), ack("authenticated")]).await;
    let client = data_client(&up.http()).with_stream_url(&up.ws());
    let _ticks = client
        .subscribe_ticks(Channel::Trades, &it("equity:AAPL"))
        .await
        .expect("held");
    let sent = heard(&up, 3).await;
    golden(&golden_at("stream"), &sent);
}

/// A link's validate, then its SIP probe's handshake, msgpack auth and subscribe.
#[tokio::test]
async fn link() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let frame = |json: serde_json::Value| {
        Message::binary(rmp_serde::to_vec_named(&vec![json]).expect("a frame encodes"))
    };
    up.say(vec![
        frame(json!({"T": "success", "msg": "connected"})),
        frame(json!({"T": "success", "msg": "authenticated"})),
        frame(json!({"T": "subscription", "trades": ["SPY"]})),
    ])
    .await;
    let login = login();
    assert_eq!(validate(&login, &up.http()).await, ValidationOutcome::Valid);
    assert_eq!(
        sip_tier(&login, &format!("{}/v2/sip", up.ws())).await,
        ProbeOutcome::AlgoTraderPlus
    );
    golden(&golden_at("link"), &up.sent().await);
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_data_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(302, &format!("{}/v2/stocks/bars", elsewhere.http()))
        .await;
    let _ = data_client(&up.http())
        .with_data_url(&up.http())
        .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, FROM, FROM + 3_600)
        .await;
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A key that is not a header value sends nothing: the read and the place are
/// both the login's refusal, and nothing arrives.
#[tokio::test]
async fn a_key_that_is_not_a_header_value_sends_nothing() {
    let up = Upstream::start().await;
    let bent = fixed(
        "alpaca",
        &["key"],
        &[("key", "PK-TEST\n"), ("secret", SECRET)],
    )
    .1;
    let http =
        AlpacaHttpClient::new(up.http(), bent, 30, Arc::new(RateLimits::new())).expect("a client");
    let read = http
        .get_account()
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
    assert_eq!(
        read,
        Err("not sent: GET /v2/account: refused: alpaca: a secret that is not a header value, for 127.0.0.1".into())
    );
    let placed = http
        .submit_order(&json!({"symbol": "AAPL", "client_order_id": "coid-TEST"}))
        .await;
    assert!(
        matches!(placed, Err(SubmitError::NotSent { .. })),
        "{placed:?}"
    );
    assert!(up.sent().await.is_empty());
}

/// A login granted only the paper trading host places nothing at another:
/// the place is `NotSent`, and nothing arrives.
#[tokio::test]
async fn a_place_to_an_ungranted_host_is_not_sent() {
    let up = Upstream::start().await;
    let paper = Egress::new().admit(Grant {
        plugin: "alpaca",
        record: "alpaca",
        identity: &["key"],
        fields: vec![
            ("key", zeroize::Zeroizing::new(KEY.into())),
            ("secret", zeroize::Zeroizing::new(SECRET.into())),
        ],
        hosts: &["paper-api.alpaca.markets"],
        reveal: &[],
    });
    let http =
        AlpacaHttpClient::new(up.http(), paper, 30, Arc::new(RateLimits::new())).expect("a client");
    let placed = http
        .submit_order(&json!({"symbol": "AAPL", "client_order_id": "coid-TEST"}))
        .await;
    assert!(
        matches!(placed, Err(SubmitError::NotSent { .. })),
        "{placed:?}"
    );
    assert!(up.sent().await.is_empty());
}
