//! What Robinhood agentic sends, over a loopback `Upstream` with synthetic
//! credentials: the goldens its `Egress` client keeps byte-identical, and
//! the redirects none of its clients follows. Every case ends with
//! [`no_writes`]: no recorded body names an order or agent tool; `lists` and
//! `legend` end with [`only_window_writes`].

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::harness::{Sent, Upstream, fixed, golden};

use super::calls::{
    AddLegendIndicator, AgentCall, DataCall, LegendChartSettings, LegendInterval, McpError, One,
    QuoteRequest, WatchlistChange, WatchlistCreate, WatchlistItems,
};
use super::session::McpSession;
use super::{AGENT_TOOLS, CLIENT_ID, ORDER_TOOLS, REFRESH_TOKEN, authorize};

const CLIENT: &str = "CID-TEST";
const REFRESH_ONE: &str = "RT-TEST-ONE";
const REFRESH_TWO: &str = "RT-TEST-TWO";
const ACCESS_ONE: &str = "AT-TEST-ONE";
const ACCESS_TWO: &str = "AT-TEST-TWO";

fn golden_at(case: &str) -> String {
    format!(
        "{}/plugins/robinhood-agentic/tests/egress/{case}.txt",
        env!("TAJI_CHECKOUT")
    )
}

/// A session on the synthetic pair, its endpoint and token URL at `up`.
fn session(up: &Upstream) -> McpSession {
    let (_, login) = fixed(
        "robinhood-agentic",
        &[CLIENT_ID, REFRESH_TOKEN],
        &[(CLIENT_ID, CLIENT), (REFRESH_TOKEN, REFRESH_ONE)],
    );
    let mut session = McpSession::new(login);
    session.test_base = Some(up.http());
    session
}

/// A grant answer minting `access` that rotates to `rotated`, if any.
fn granted(access: &str, rotated: Option<&str>, expires_in: i64) -> String {
    let mut body =
        json!({"access_token": access, "expires_in": expires_in, "token_type": "Bearer"});
    if let Some(rotated) = rotated {
        body["refresh_token"] = rotated.into();
    }
    body.to_string()
}

fn rpc(result: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string()
}

/// `initialize` answered (no session id: the stateless server measured
/// 2026-10-21), then `notifications/initialized` answered empty.
async fn handshake(up: &Upstream) {
    up.answer(200, &rpc(&json!({"protocolVersion": "2025-06-18"})))
        .await;
    up.answer(200, "").await;
}

fn accounts() -> String {
    rpc(&json!({"structuredContent": {"data": {"accounts": [{
        "account_number": "ACCOUNT-TEST", "type": "cash", "agentic_allowed": true,
    }]}}}))
}

fn quotes() -> DataCall {
    DataCall::EquityQuotes(QuoteRequest::new(&["AAPL".to_string()]).expect("one symbol"))
}

/// No body sent names an order or agent tool.
fn no_writes(sent: &[Sent]) {
    for item in sent {
        if let Sent::Http { body, .. } = item {
            let body: Value = serde_json::from_slice(body).unwrap_or_default();
            let name = body["params"]["name"].as_str().unwrap_or_default();
            assert!(
                !ORDER_TOOLS.contains(&name) && !AGENT_TOOLS.contains(&name),
                "{name} was sent"
            );
        }
    }
}

/// No order tool is sent, and the only agent tools are a list's create, its
/// adds and removes on an id in `lists`, and a chart's settings on an id in
/// `charts`.
fn only_window_writes(sent: &[Sent], lists: &[&str], charts: &[&str]) {
    for item in sent {
        if let Sent::Http { body, .. } = item {
            let body: Value = serde_json::from_slice(body).unwrap_or_default();
            let name = body["params"]["name"].as_str().unwrap_or_default();
            let list = body["params"]["arguments"]["list_id"].as_str();
            let chart = body["params"]["arguments"]["chart_id"].as_str();
            assert!(!ORDER_TOOLS.contains(&name), "{name} was sent");
            assert!(
                !AGENT_TOOLS.contains(&name)
                    || name == "create_watchlist"
                    || (matches!(name, "add_to_watchlist" | "remove_from_watchlist")
                        && list.is_some_and(|id| lists.contains(&id)))
                    || (matches!(name, "set_legend_chart_settings" | "add_legend_indicator")
                        && chart.is_some_and(|id| charts.contains(&id))),
                "{name} on {list:?} {chart:?} was sent"
            );
        }
    }
}

/// One refresh grant.
#[tokio::test]
async fn grant() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    session(&up).access_token().await.expect("granted");
    let sent = up.sent().await;
    // MCP authorization (2025-06-18): a token request MUST carry `resource`,
    // the MCP server's canonical URI (RFC 8707).
    let Some(Sent::Http { body, .. }) = sent.first() else {
        panic!("no grant sent")
    };
    assert!(
        String::from_utf8_lossy(body)
            .ends_with("&resource=https%3A%2F%2Fagent.robinhood.com%2Fmcp%2Ftrading"),
        "{}",
        String::from_utf8_lossy(body)
    );
    golden(&golden_at("grant"), &sent);
    no_writes(&sent);
}

/// The grant, the handshake, `get_accounts` and `get_equity_quotes`.
#[tokio::test]
async fn read() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.answer(200, &accounts()).await;
    up.answer(
        200,
        &rpc(&json!({"structuredContent": {"data": {"results": []}}})),
    )
    .await;
    let session = session(&up);
    session.accounts().await.expect("listed");
    session.read(quotes()).await.expect("quoted");
    let sent = up.sent().await;
    golden(&golden_at("read"), &sent);
    no_writes(&sent);
}

/// Taji's list created, an add and a remove on its stored id, each through
/// the lane, then its read-backs on the data budget.
#[tokio::test]
async fn lists() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    for _ in 0..5 {
        up.answer(200, &rpc(&json!({"structuredContent": {"data": {}}})))
            .await;
    }
    let session = session(&up);
    let aapl = || WatchlistItems::Symbols(vec!["AAPL".to_string()]);
    let change = || WatchlistChange::new("list-1", aapl()).expect("one item");
    for call in [
        AgentCall::WatchlistCreate(WatchlistCreate::new("Taji").expect("named")),
        AgentCall::WatchlistAdd(change()),
        AgentCall::WatchlistRemove(change()),
    ] {
        session.background(call).await.expect("admitted");
    }
    session
        .read(DataCall::WatchlistItems(One::list("list-1")))
        .await
        .expect("read back");
    session.read(DataCall::Watchlists).await.expect("listed");
    assert_eq!(session.lists.spend().used, 3);
    assert_eq!(
        session.data.spend().used,
        2,
        "read-backs ride the data budget"
    );
    let sent = up.sent().await;
    golden(&golden_at("lists"), &sent);
    only_window_writes(&sent, &["list-1"], &[]);
}

/// The account's Legend layouts read on the data budget, then Taji's chart set
/// to 1 minute through the lane.
#[tokio::test]
async fn legend() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    for _ in 0..2 {
        up.answer(200, &rpc(&json!({"structuredContent": {"data": {}}})))
            .await;
    }
    let session = session(&up);
    session
        .read(DataCall::LegendLayouts)
        .await
        .expect("layouts read");
    let mut minute = LegendChartSettings::new("chart-1").expect("a chart");
    minute.interval = Some(LegendInterval {
        amount: 1,
        unit: "minute".to_string(),
    });
    session
        .background(AgentCall::LegendChartSettings(minute))
        .await
        .expect("admitted");
    assert_eq!(
        session.data.spend().used,
        1,
        "the layouts ride the data budget"
    );
    assert_eq!(
        session.lists.spend().used,
        1,
        "the chart write the lists budget"
    );
    let sent = up.sent().await;
    golden(&golden_at("legend"), &sent);
    only_window_writes(&sent, &[], &["chart-1"]);
}

/// Level 2 on Taji's chart is one `add_legend_indicator` on the lists budget, no `parameters`.
#[tokio::test]
async fn legend_indicator() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.answer(200, &rpc(&json!({"structuredContent": {"data": {}}})))
        .await;
    let session = session(&up);
    session
        .background(AgentCall::AddLegendIndicator(
            AddLegendIndicator::new("chart-1", "00000000-0000-4000-8000-000000000002")
                .expect("both named"),
        ))
        .await
        .expect("admitted");
    assert_eq!(
        session.lists.spend().used,
        1,
        "the add rides the lists budget"
    );
    let sent = up.sent().await;
    golden(&golden_at("legend_indicator"), &sent);
    only_window_writes(&sent, &[], &["chart-1"]);
}

/// A crypto pair's point quote is `get_crypto_quotes`, its row the pair's.
#[tokio::test]
async fn a_crypto_point_quote_reads_crypto_quotes() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.answer(
        200,
        &rpc(&json!({"structuredContent": {"data": {"results": [{
            "symbol": "BTCUSD", "id": "x",
            "bid_price": "100000", "bid_time": "2026-09-15T14:00:01Z",
            "ask_price": "100100", "ask_time": "2026-09-15T14:00:00Z",
            "mark_price": "100050", "updated_at": "2026-09-15T14:00:01Z",
        }]}}})),
    )
    .await;
    let session = session(&up);
    let rows = super::market::point_quote(
        &session,
        taji_plugin::vendor::brokerage::InstrumentClass::Crypto,
        "BTC-USD",
    )
    .await
    .expect("a crypto pair is quoted")
    .expect("quoted");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["symbol"], "BTCUSD");
    let sent = up.sent().await;
    let tools: Vec<String> = sent
        .iter()
        .filter_map(|item| match item {
            Sent::Http { body, .. } => serde_json::from_slice::<Value>(body).ok(),
            _ => None,
        })
        .filter_map(|body| body["params"]["name"].as_str().map(str::to_string))
        .collect();
    assert_eq!(tools, ["get_crypto_quotes"]);
    no_writes(&sent);
}

/// A token inside the refresh margin is granted again, on the rotated refresh
/// token; a grant answering none keeps the one held.
#[tokio::test]
async fn rotation() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 60))
        .await;
    up.answer(200, &granted(ACCESS_TWO, None, 502_819)).await;
    let session = session(&up);
    session.access_token().await.expect("granted");
    session.access_token().await.expect("granted again");
    let sent = up.sent().await;
    golden(&golden_at("rotation"), &sent);
    no_writes(&sent);
}

/// A `tools/call` answered 404: one re-handshake, then the call once more.
#[tokio::test]
async fn rehandshake() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.answer(404, "").await;
    handshake(&up).await;
    up.answer(200, &accounts()).await;
    session(&up).accounts().await.expect("listed");
    let sent = up.sent().await;
    golden(&golden_at("rehandshake"), &sent);
    no_writes(&sent);
}

/// A read, then a warm: one `ping` on the token and session it left.
#[tokio::test]
async fn warm() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.answer(200, &accounts()).await;
    up.answer(200, &rpc(&json!({}))).await;
    let session = session(&up);
    session.accounts().await.expect("listed");
    session.warm().await;
    let sent = up.sent().await;
    golden(&golden_at("warm"), &sent);
    no_writes(&sent);
}

/// The DCR POST answered with a redirect is that answer.
#[tokio::test]
async fn a_registration_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(200, &json!({"client_id": CLIENT}).to_string())
        .await;
    let got = authorize::register_at(
        &format!("{}/oauth/trading/register", up.http()),
        "http://127.0.0.1:1/callback",
    )
    .await;
    assert!(got.is_err(), "the redirect was followed");
    let sent = up.sent().await;
    assert_eq!(sent.len(), 1, "one request, never the redirect's");
    no_writes(&sent);
}

/// The refresh grant answered with a redirect is that answer: the refresh
/// token is not sent on.
#[tokio::test]
async fn a_grant_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    let got = session(&up).access_token().await;
    assert!(matches!(got, Err(McpError::Transport(_))), "{got:?}");
    let sent = up.sent().await;
    assert_eq!(sent.len(), 1, "one request, never the redirect's");
    no_writes(&sent);
}

/// A `tools/call` answered with a redirect is that answer: the bearer is not
/// sent on.
#[tokio::test]
async fn a_read_redirect_is_not_followed() {
    let up = Upstream::start().await;
    up.answer(200, &granted(ACCESS_ONE, Some(REFRESH_TWO), 502_819))
        .await;
    handshake(&up).await;
    up.redirect(307, &format!("{}/elsewhere", up.http())).await;
    up.answer(200, &accounts()).await;
    let got = session(&up).accounts().await;
    assert!(matches!(got, Err(McpError::Transport(_))), "{got:?}");
    let sent = up.sent().await;
    assert_eq!(
        sent.len(),
        4,
        "the grant, the handshake, one call, never the redirect's"
    );
    no_writes(&sent);
}
