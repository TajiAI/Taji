//! A faked Schwab, for taji-trading's tests (`test-support`): a
//! client on a loopback with a test sign-in, a hub's sources over it, and a
//! vendor serving an option chain.

use std::sync::Arc;

use taji_plugin::vendor::Source;
use taji_plugin::vendor::brokerage::egress::{Egress, Grant};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::auth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
use crate::source::{FACTS, Schwab};
use crate::stream::SchwabStream;
use crate::{SchwabClient, TokenStore};

pub use wiremock::MockServer;

/// A Schwab client at `base` (a loopback) on a test sign-in, holding its
/// access token for 30 minutes.
pub fn loopback(base: &str) -> SchwabClient {
    let value = |v: &str| zeroize::Zeroizing::new(v.to_owned());
    let login = Egress::new().admit(Grant {
        plugin: "schwab",
        record: "schwab",
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields: vec![
            (CLIENT_ID, value("test-key")),
            (CLIENT_SECRET, value("test-secret")),
            (REFRESH_TOKEN, value("test-refresh")),
            (ACCESS_TOKEN, value("test-access")),
        ],
        hosts: &["127.0.0.1"],
        reveal: &[],
    });
    let tokens = TokenStore::new(login, base).seeded(taji_plugin::clock::now().as_second() + 1800);
    SchwabClient::new(base, tokens)
}

/// `all` with Schwab's every read through `client` and a streamer over it.
pub fn over(mut all: Vec<Arc<dyn Source>>, client: SchwabClient) -> Vec<Arc<dyn Source>> {
    all.retain(|source| source.facts().id != FACTS.id);
    let stream = SchwabStream::of(client.clone());
    all.push(Arc::new(Schwab::over(client, stream)));
    all
}

/// A vendor serving `/chains`: an SPXW call and put a week out, its first
/// answer bid `bids[0]`, every later one `bids[1]`.
pub async fn chain_vendor(bids: [f64; 2]) -> MockServer {
    let expiry = taji_plugin::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .checked_add(jiff::Span::new().days(7))
        .expect("a week out")
        .date()
        .strftime("%y%m%d")
        .to_string();
    let body = |bid: f64| {
        let contract = |right: &str| {
            serde_json::json!([{"symbol": format!("SPXW  {expiry}{right}05800000"),
                "bidPrice": bid, "askPrice": bid + 0.2, "lastPrice": bid + 0.1,
                "openInterest": 1_200, "volatility": 18.0, "delta": 0.5, "multiplier": 100,
                "quoteTimeInLong": 1_790_000_000_000_i64}])
        };
        serde_json::json!({"underlyingPrice": 5_801.5,
            "callExpDateMap": {"e": {"5800.0": contract("C")}},
            "putExpDateMap": {"e": {"5800.0": contract("P")}}})
    };
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/marketdata/v1/chains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body(bids[0])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/v1/chains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body(bids[1])))
        .mount(&server)
        .await;
    server
}
