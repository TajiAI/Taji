//! A pair's link check on its login: the REST validate and the trading host's
//! account read, the sources of `invalid_key`, and the SIP-tier probe, which
//! only ever concludes a tier.
//! Both send markers through `Login::send`, `Login::dial` and
//! `Socket::authenticate`; no value is read here.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde::Serialize;
use serde_json::Value;
use taji_plugin::vendor::brokerage::BrokerageError;
use taji_plugin::vendor::brokerage::egress::{Frame, Login};
use taji_plugin::vendor::{Accepted, Candidate, Env, LinkRefusal, LinkVerdict};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::venue::{account_number, trading_host, trading_url};
use crate::{KEY, SECRET};

/// The data host the validate reads, the same family the probe dials.
pub const DATA_URL: &str = "https://data.alpaca.markets";
pub const SIP_URL: &str = "wss://stream.data.alpaca.markets/v2/sip";
/// The cheapest authenticated GET against a liquid symbol.
const VALIDATE_PATH: &str = "/v2/stocks/SPY/trades/latest";
const REST_TIMEOUT: Duration = Duration::from_secs(10);
const MSGPACK_CONTENT_TYPE: &str = "application/msgpack";
/// The probe's one subscribe; the socket closes right after it classifies.
const PROBE_SYMBOL: &str = "SPY";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// Each stage's own read budget, so a slow auth does not starve the subscribe.
const STAGE_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationOutcome {
    Valid,
    Invalid,
    Unreachable,
}

/// 2xx is valid; 401/403 invalid;
/// every other status is transient.
fn classify_validation_status(status: StatusCode) -> ValidationOutcome {
    if status.is_success() {
        ValidationOutcome::Valid
    } else if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        ValidationOutcome::Invalid
    } else {
        ValidationOutcome::Unreachable
    }
}

/// One authenticated GET on `base` (`DATA_URL`, a mock's in a test).
pub async fn validate(login: &Login, base: &str) -> ValidationOutcome {
    let request = reqwest::Client::new()
        .get(format!("{base}{VALIDATE_PATH}"))
        .header("APCA-API-KEY-ID", login.secret(KEY).to_string())
        .header("APCA-API-SECRET-KEY", login.secret(SECRET).to_string())
        .timeout(REST_TIMEOUT);
    match login.send(request).await {
        Ok(resp) => classify_validation_status(resp.status()),
        Err(_) => ValidationOutcome::Unreachable,
    }
}

#[derive(Serialize)]
struct AuthMsg<'a> {
    action: &'a str,
    key: &'a str,
    secret: &'a str,
}

#[derive(Serialize)]
struct SubscribeMsg<'a> {
    action: &'a str,
    trades: &'a [&'a str],
}

fn decode_envelopes_text(t: &str) -> Result<Vec<Value>, String> {
    serde_json::from_str(t).map_err(|e| format!("json: {e}"))
}

/// Through `rmpv` first, as `live.rs` decodes, so a Timestamp Ext does not
/// choke `serde_json::Value`.
fn decode_envelopes_msgpack(b: &[u8]) -> Result<Vec<Value>, String> {
    let mut cursor = std::io::Cursor::new(b);
    let value = rmpv::decode::read_value(&mut cursor).map_err(|e| format!("msgpack read: {e}"))?;
    match rmpv_to_json_value(&value) {
        Value::Array(arr) => Ok(arr),
        other => Err(format!(
            "expected top-level msgpack array of envelopes, got: {other:?}"
        )),
    }
}

/// The probe reads only `T`, `code` and `trades`, so an Ext value is an
/// opaque tagged string rather than a decoded time.
fn rmpv_to_json_value(v: &rmpv::Value) -> Value {
    use rmpv::Value as V;
    match v {
        V::Nil => Value::Null,
        V::Boolean(b) => Value::Bool(*b),
        V::Integer(i) => {
            if let Some(n) = i.as_i64() {
                Value::Number(n.into())
            } else if let Some(n) = i.as_u64() {
                Value::Number(n.into())
            } else {
                Value::Null
            }
        }
        V::F32(f) => serde_json::Number::from_f64(f64::from(*f))
            .map(Value::Number)
            .unwrap_or(Value::Null),
        V::F64(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        V::String(s) => Value::String(s.as_str().unwrap_or("").to_string()),
        V::Binary(b) => Value::String(format!("<msgpack-binary:{} bytes>", b.len())),
        V::Array(arr) => Value::Array(arr.iter().map(rmpv_to_json_value).collect()),
        V::Map(pairs) => {
            let mut out = serde_json::Map::new();
            for (k, v) in pairs {
                let key = match k {
                    V::String(s) => s.as_str().unwrap_or("").to_string(),
                    V::Integer(i) => i.to_string(),
                    other => format!("{other:?}"),
                };
                out.insert(key, rmpv_to_json_value(v));
            }
            Value::Object(out)
        }
        V::Ext(tag, bytes) => {
            Value::String(format!("<msgpack-ext:tag={tag}:{} bytes>", bytes.len()))
        }
    }
}

fn decode_message(msg: &Message) -> Option<Vec<Value>> {
    match msg {
        Message::Text(t) => decode_envelopes_text(t).ok(),
        Message::Binary(b) => decode_envelopes_msgpack(b).ok(),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlAck {
    Success,
    ErrorCode(Option<i64>),
}

/// A frame's first `success` or `error` envelope; `None` while inconclusive.
fn classify_control_frame(envs: &[Value]) -> Option<ControlAck> {
    for env in envs {
        let kind = env.get("T").and_then(Value::as_str).unwrap_or("");
        match kind {
            "success" => return Some(ControlAck::Success),
            "error" => {
                return Some(ControlAck::ErrorCode(
                    env.get("code").and_then(Value::as_i64),
                ));
            }
            _ => {}
        }
    }
    None
}

fn classify_connect_frame(envs: &[Value]) -> Option<bool> {
    match classify_control_frame(envs)? {
        ControlAck::Success => Some(true),
        ControlAck::ErrorCode(_) => Some(false),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthOutcome {
    Continue,
    /// A literal auth-stage 409, "insufficient subscription".
    Basic,
    /// Every other code, 402 among them: after a 2xx validate a socket
    /// refusal says nothing of the key.
    Undetected,
}

/// Has no "invalid" answer by type: only the validate concludes a bad key.
fn classify_auth_frame(envs: &[Value]) -> Option<AuthOutcome> {
    match classify_control_frame(envs)? {
        ControlAck::Success => Some(AuthOutcome::Continue),
        ControlAck::ErrorCode(Some(409)) => Some(AuthOutcome::Basic),
        ControlAck::ErrorCode(_) => Some(AuthOutcome::Undetected),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubscribeOutcome {
    /// Positive proof alone: an ack naming the probed symbol, or a trade.
    AlgoTraderPlus,
    Basic,
    Undetected,
}

fn classify_subscribe_frame(envs: &[Value]) -> Option<SubscribeOutcome> {
    for env in envs {
        let kind = env.get("T").and_then(Value::as_str).unwrap_or("");
        match kind {
            "error" => {
                let code = env.get("code").and_then(Value::as_i64);
                return Some(if code == Some(409) {
                    SubscribeOutcome::Basic
                } else {
                    SubscribeOutcome::Undetected
                });
            }
            // The ack echoes the subscription state: only one listing the
            // probed symbol proves access; any other keeps reading.
            "subscription" => {
                let confirms_symbol = env
                    .get("trades")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(PROBE_SYMBOL)));
                if confirms_symbol {
                    return Some(SubscribeOutcome::AlgoTraderPlus);
                }
            }
            "t" => return Some(SubscribeOutcome::AlgoTraderPlus),
            _ => {}
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    Basic,
    AlgoTraderPlus,
    /// A failure, a timeout, a 406 or an inconclusive frame: never a guessed tier.
    Undetected,
}

impl ProbeOutcome {
    /// The marker's tier word; `None` where none was proved.
    #[must_use]
    pub const fn word(self) -> Option<&'static str> {
        match self {
            Self::Basic => Some("basic"),
            Self::AlgoTraderPlus => Some("atp"),
            Self::Undetected => None,
        }
    }
}

/// Frames until `classify` answers or `budget` ends; a ping, a pong or an
/// undecodable frame is skipped, a close or an error ends it as `None`.
async fn read_until<S, F, T>(ws_rx: &mut S, budget: Duration, mut classify: F) -> Option<T>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
    F: FnMut(&[Value]) -> Option<T>,
{
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let Ok(Some(Ok(msg))) = timeout(remaining, ws_rx.next()).await else {
            return None;
        };
        match msg {
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => continue,
            Message::Close(_) => return None,
            other => {
                if let Some(envs) = decode_message(&other)
                    && let Some(result) = classify(&envs)
                {
                    return Some(result);
                }
            }
        }
    }
}

async fn sip_tier_inner(login: &Login, url: &str) -> Result<ProbeOutcome, String> {
    let mut request = url
        .into_client_request()
        .map_err(|e| format!("build request: {e}"))?;
    request.headers_mut().insert(
        "Content-Type",
        HeaderValue::from_static(MSGPACK_CONTENT_TYPE),
    );
    let mut socket = timeout(CONNECT_TIMEOUT, login.dial(request, None))
        .await
        .map_err(|_| "connect timeout".to_string())?
        .map_err(|e| format!("connect: {e}"))?;

    let connect_ok = read_until(socket.ws(), STAGE_TIMEOUT, classify_connect_frame).await;
    if connect_ok != Some(true) {
        let _ = socket.ws().close(None).await;
        return Ok(ProbeOutcome::Undetected);
    }

    let auth = rmp_serde::to_vec_named(&AuthMsg {
        action: "auth",
        key: &login.secret(KEY).to_string(),
        secret: &login.secret(SECRET).to_string(),
    })
    .map_err(|e| format!("auth encode: {e}"))?;
    socket
        .authenticate(Frame::Msgpack(auth))
        .await
        .map_err(|e| format!("auth send: {e}"))?;
    match read_until(socket.ws(), STAGE_TIMEOUT, classify_auth_frame).await {
        Some(AuthOutcome::Basic) => {
            let _ = socket.ws().close(None).await;
            return Ok(ProbeOutcome::Basic);
        }
        Some(AuthOutcome::Undetected) | None => {
            let _ = socket.ws().close(None).await;
            return Ok(ProbeOutcome::Undetected);
        }
        Some(AuthOutcome::Continue) => {}
    }

    let sub = rmp_serde::to_vec_named(&SubscribeMsg {
        action: "subscribe",
        trades: &[PROBE_SYMBOL],
    })
    .map_err(|e| format!("subscribe encode: {e}"))?;
    socket
        .ws()
        .send(Message::Binary(sub.into()))
        .await
        .map_err(|e| format!("subscribe send: {e}"))?;
    let outcome = match read_until(socket.ws(), STAGE_TIMEOUT, classify_subscribe_frame).await {
        Some(SubscribeOutcome::AlgoTraderPlus) => ProbeOutcome::AlgoTraderPlus,
        Some(SubscribeOutcome::Basic) => ProbeOutcome::Basic,
        Some(SubscribeOutcome::Undetected) | None => ProbeOutcome::Undetected,
    };
    let _ = socket.ws().close(None).await;
    Ok(outcome)
}

/// The SIP tier `login` proves on `url` (`SIP_URL`, a mock's in a test); any
/// failure floors to `Undetected`.
pub async fn sip_tier(login: &Login, url: &str) -> ProbeOutcome {
    match sip_tier_inner(login, url).await {
        Ok(outcome) => outcome,
        Err(reason) => {
            log::warn!("alpaca sip probe inconclusive: {reason}");
            ProbeOutcome::Undetected
        }
    }
}

/// [`Auth::check`] against `[data, sip, trading]` (a mock's in a test).
async fn check_at(login: &Login, env: Env, [data, sip, trading]: [&str; 3]) -> LinkVerdict {
    match validate(login, data).await {
        ValidationOutcome::Invalid => return LinkVerdict::Refused(LinkRefusal::InvalidKey),
        ValidationOutcome::Unreachable => return LinkVerdict::Refused(LinkRefusal::Unreachable),
        ValidationOutcome::Valid => {}
    }
    // The data host takes a paper or a live pair alike; only `env`'s trading
    // host tells a pair of the other environment. A set of limits no other
    // client shares: no hub is at hand.
    let limits = Arc::new(crate::ratelimit::RateLimits::new());
    let number = match account_number(login, trading, limits).await {
        Ok(number) => number,
        Err(BrokerageError::Auth(_)) => return LinkVerdict::Refused(LinkRefusal::InvalidKey),
        Err(_) => return LinkVerdict::Refused(LinkRefusal::Unreachable),
    };
    LinkVerdict::Accepted(Accepted {
        accounts: vec![(number, env == Env::Live, String::new())],
        tier: sip_tier(login, sip).await.word(),
        ..Accepted::default()
    })
}

/// Alpaca's link: a pair the validate takes, its SIP tier, and the one account
/// it reaches on `env`'s trading host.
pub struct Auth;

#[taji_plugin::async_trait]
impl taji_plugin::vendor::Auth for Auth {
    fn id(&self) -> &'static str {
        crate::ID
    }

    /// The data hosts the check reads and `env`'s trading host.
    fn hosts(&self, env: Env) -> Vec<String> {
        (crate::HOSTS.iter().copied())
            .chain([trading_host(env)])
            .map(str::to_owned)
            .collect()
    }

    async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
        let Some(login) = candidate.login else {
            return LinkVerdict::Refused(LinkRefusal::Key);
        };
        let env = candidate.env;
        check_at(login, env, [DATA_URL, SIP_URL, trading_url(env)]).await
    }

    /// The SIP tier alone.
    async fn again(&self, candidate: Candidate<'_>) -> Option<LinkVerdict> {
        let tier = sip_tier(candidate.login?, SIP_URL).await;
        Some(LinkVerdict::Accepted(Accepted {
            tier: tier.word(),
            ..Accepted::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The link's verdict when the data host takes the key and the trading
    /// host answers `status` with `body`.
    async fn check_with_trading(status: u16, body: &str) -> LinkVerdict {
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers};
        let data = MockServer::start().await;
        Mock::given(matchers::path(VALIDATE_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&data)
            .await;
        let trading = MockServer::start().await;
        Mock::given(matchers::path("/v2/account"))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&trading)
            .await;
        // No socket listens here: the probe concludes no tier at once.
        let sip = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("ws://{}/v2/sip", listener.local_addr().unwrap())
        };
        check_at(
            &crate::test_login(),
            Env::Live,
            [&data.uri(), &sip, &trading.uri()],
        )
        .await
    }

    /// A paper pair at the live link: the data host takes either, the live
    /// trading host refuses it, and the link refuses the key.
    #[tokio::test]
    async fn a_key_the_trading_host_refuses_is_an_invalid_key() {
        for status in [401, 403] {
            let verdict = check_with_trading(status, r#"{"message":"forbidden."}"#).await;
            assert!(
                matches!(verdict, LinkVerdict::Refused(LinkRefusal::InvalidKey)),
                "{status}: {:?}",
                accounts(&verdict)
            );
        }
        let verdict = check_with_trading(404, "not found").await;
        assert!(
            matches!(verdict, LinkVerdict::Refused(LinkRefusal::Unreachable)),
            "{:?}",
            accounts(&verdict)
        );
    }

    #[tokio::test]
    async fn a_key_the_trading_host_takes_links_its_account() {
        let verdict = check_with_trading(
            200,
            r#"{"id":"a1","account_number":"PA1","status":"ACTIVE","currency":"USD","cash":"0",
                "equity":"0","buying_power":"0","regt_buying_power":"0","multiplier":"1",
                "shorting_enabled":false,"trading_blocked":false,"account_blocked":false}"#,
        )
        .await;
        assert_eq!(
            accounts(&verdict),
            Some(vec![("PA1".to_string(), true, String::new())])
        );
    }

    fn accounts(verdict: &LinkVerdict) -> Option<Vec<(String, bool, String)>> {
        match verdict {
            LinkVerdict::Accepted(a) => Some(a.accounts.clone()),
            _ => None,
        }
    }

    #[test]
    fn rest_200_is_valid() {
        assert_eq!(
            classify_validation_status(StatusCode::OK),
            ValidationOutcome::Valid
        );
    }

    #[test]
    fn rest_401_and_403_are_invalid() {
        assert_eq!(
            classify_validation_status(StatusCode::UNAUTHORIZED),
            ValidationOutcome::Invalid
        );
        assert_eq!(
            classify_validation_status(StatusCode::FORBIDDEN),
            ValidationOutcome::Invalid
        );
    }

    #[test]
    fn rest_5xx_and_429_are_unreachable_not_invalid() {
        assert_eq!(
            classify_validation_status(StatusCode::INTERNAL_SERVER_ERROR),
            ValidationOutcome::Unreachable
        );
        assert_eq!(
            classify_validation_status(StatusCode::TOO_MANY_REQUESTS),
            ValidationOutcome::Unreachable
        );
        assert_eq!(
            classify_validation_status(StatusCode::NOT_FOUND),
            ValidationOutcome::Unreachable
        );
    }

    fn text_envs(json: &str) -> Vec<Value> {
        decode_envelopes_text(json).expect("decode text fixture")
    }

    fn msgpack_envs(json: &str) -> Vec<Value> {
        let value: Value = serde_json::from_str(json).expect("parse json fixture");
        let bytes = rmp_serde::to_vec(&value).expect("encode msgpack fixture");
        decode_envelopes_msgpack(&bytes).expect("decode msgpack fixture")
    }

    #[test]
    fn connect_success_both_wire_formats() {
        let json = r#"[{"T":"success","msg":"connected"}]"#;
        assert_eq!(classify_connect_frame(&text_envs(json)), Some(true));
        assert_eq!(classify_connect_frame(&msgpack_envs(json)), Some(true));
    }

    #[test]
    fn connect_error_frame_is_false() {
        let json = r#"[{"T":"error","code":500,"msg":"internal"}]"#;
        assert_eq!(classify_connect_frame(&text_envs(json)), Some(false));
    }

    #[test]
    fn connect_inconclusive_frame_is_none() {
        let json = r#"[{"T":"unrelated"}]"#;
        assert_eq!(classify_connect_frame(&text_envs(json)), None);
    }

    #[test]
    fn auth_409_is_basic_both_wire_formats() {
        let json = r#"[{"T":"error","code":409,"msg":"insufficient subscription"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Basic)
        );
        assert_eq!(
            classify_auth_frame(&msgpack_envs(json)),
            Some(AuthOutcome::Basic)
        );
    }

    #[test]
    fn auth_406_connection_limit_is_undetected_never_basic() {
        let json = r#"[{"T":"error","code":406,"msg":"connection limit exceeded"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Undetected)
        );
    }

    #[test]
    fn auth_402_is_undetected_never_invalid_f5() {
        let json = r#"[{"T":"error","code":402,"msg":"auth failed"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Undetected)
        );
    }

    #[test]
    fn auth_404_401_400_500_are_all_undetected() {
        for code in [404, 401, 400, 500] {
            let json = format!(r#"[{{"T":"error","code":{code},"msg":"x"}}]"#);
            assert_eq!(
                classify_auth_frame(&text_envs(&json)),
                Some(AuthOutcome::Undetected),
                "code {code} must floor to Undetected"
            );
        }
    }

    #[test]
    fn auth_malformed_error_with_no_code_is_undetected() {
        let json = r#"[{"T":"error","msg":"weird, no code field"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Undetected)
        );
    }

    #[test]
    fn auth_success_continues_to_subscribe_stage() {
        let json = r#"[{"T":"success","msg":"authenticated"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Continue)
        );
    }

    #[test]
    fn subscribe_409_is_basic_both_wire_formats() {
        let json = r#"[{"T":"error","code":409,"msg":"insufficient subscription"}]"#;
        assert_eq!(
            classify_subscribe_frame(&text_envs(json)),
            Some(SubscribeOutcome::Basic)
        );
        assert_eq!(
            classify_subscribe_frame(&msgpack_envs(json)),
            Some(SubscribeOutcome::Basic)
        );
    }

    #[test]
    fn subscribe_success_ack_is_algo_trader_plus() {
        let json = r#"[{"T":"subscription","trades":["SPY"]}]"#;
        assert_eq!(
            classify_subscribe_frame(&text_envs(json)),
            Some(SubscribeOutcome::AlgoTraderPlus)
        );
    }

    #[test]
    fn subscribe_bare_data_frame_alone_is_positive_proof_of_atp() {
        let json = r#"[{"T":"t","S":"SPY","p":480.5,"s":10}]"#;
        assert_eq!(
            classify_subscribe_frame(&text_envs(json)),
            Some(SubscribeOutcome::AlgoTraderPlus)
        );
        assert_eq!(
            classify_subscribe_frame(&msgpack_envs(json)),
            Some(SubscribeOutcome::AlgoTraderPlus)
        );
    }

    #[test]
    fn subscribe_other_error_is_undetected() {
        let json = r#"[{"T":"error","code":500,"msg":"internal"}]"#;
        assert_eq!(
            classify_subscribe_frame(&text_envs(json)),
            Some(SubscribeOutcome::Undetected)
        );
    }

    #[test]
    fn subscribe_unknown_control_frame_is_inconclusive() {
        let json = r#"[{"T":"unknown_control"}]"#;
        assert_eq!(classify_subscribe_frame(&text_envs(json)), None);
    }

    #[test]
    fn subscribe_ack_without_the_probed_symbol_is_not_positive_proof() {
        let other = r#"[{"T":"subscription","trades":["AAPL"]}]"#;
        assert_eq!(classify_subscribe_frame(&text_envs(other)), None);
        let empty = r#"[{"T":"subscription","trades":[]}]"#;
        assert_eq!(classify_subscribe_frame(&text_envs(empty)), None);
        let no_trades_field = r#"[{"T":"subscription","quotes":["SPY"]}]"#;
        assert_eq!(classify_subscribe_frame(&text_envs(no_trades_field)), None);
    }

    #[test]
    fn subscribe_scans_all_envelopes_for_the_confirming_ack() {
        let json = r#"[{"T":"unrelated"},{"T":"subscription","trades":["SPY"]}]"#;
        assert_eq!(
            classify_subscribe_frame(&text_envs(json)),
            Some(SubscribeOutcome::AlgoTraderPlus)
        );
    }

    #[test]
    fn connect_error_frame_is_false_in_msgpack_too() {
        let json = r#"[{"T":"error","code":401,"msg":"not authenticated"}]"#;
        assert_eq!(classify_connect_frame(&msgpack_envs(json)), Some(false));
    }

    #[test]
    fn multiple_envelopes_in_one_frame_classify_on_first_recognized_kind() {
        let json = r#"[{"T":"unrelated"},{"T":"error","code":409,"msg":"x"}]"#;
        assert_eq!(
            classify_auth_frame(&text_envs(json)),
            Some(AuthOutcome::Basic)
        );
    }

    #[test]
    fn probe_outcome_maps_to_plan_tier_1to1() {
        assert_eq!(ProbeOutcome::Basic.word(), Some("basic"));
        assert_eq!(ProbeOutcome::AlgoTraderPlus.word(), Some("atp"));
        assert_eq!(ProbeOutcome::Undetected.word(), None);
    }

    #[tokio::test]
    #[ignore = "requires live Alpaca BYO keys: set ALPACA_TEST_KEY_ID + ALPACA_TEST_SECRET_KEY"]
    async fn probe_sip_tier_against_live_alpaca_byo_keys() {
        use zeroize::Zeroizing;
        let key = std::env::var("ALPACA_TEST_KEY_ID").expect("set ALPACA_TEST_KEY_ID");
        let secret = std::env::var("ALPACA_TEST_SECRET_KEY").expect("set ALPACA_TEST_SECRET_KEY");
        let login = taji_plugin::vendor::brokerage::egress::Egress::new().admit(
            taji_plugin::vendor::brokerage::egress::Grant {
                plugin: "alpaca",
                record: "alpaca",
                identity: &[KEY],
                fields: vec![(KEY, Zeroizing::new(key)), (SECRET, Zeroizing::new(secret))],
                hosts: crate::HOSTS,
                reveal: &[],
            },
        );
        assert_eq!(
            validate(&login, DATA_URL).await,
            ValidationOutcome::Valid,
            "BYO keys must validate"
        );
        println!("live probe outcome: {:?}", sip_tier(&login, SIP_URL).await);
    }
}
