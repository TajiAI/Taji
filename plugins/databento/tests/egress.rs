//! What Databento sends, over a loopback `Upstream` with a synthetic key: the
//! golden its `Egress` client keeps byte-identical, the redirect its
//! range POST never follows, and the hosts that POST may reach.

use bytes::Bytes;
use taji_brokerage::BrokerageError;
use taji_brokerage::egress::harness::{Sent, Upstream, golden};
use taji_brokerage::egress::{Egress, Grant, Login};
use taji_databento::{DatabentoClient, HOSTS, Stype};
use zeroize::Zeroizing;

/// 32 characters, the length the vendor's client demands.
const KEY: &str = "test-databento-key-test-00000000";
/// 2024-01-02 14:30 UTC.
const FROM: i64 = 1_704_205_800;

/// The key admitted toward `hosts`, its value a declared reveal.
fn login(hosts: &[&str]) -> Login {
    Egress::new().admit(Grant {
        plugin: "databento",
        record: "databento",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
        hosts,
        reveal: &["key"],
    })
}

fn client(up: &Upstream) -> DatabentoClient {
    DatabentoClient::at(login(&["127.0.0.1"]), &up.http())
}

async fn get_range(client: &DatabentoClient) -> Result<(Bytes, serde_json::Value), BrokerageError> {
    client
        .get_range_bytes(
            "GLBX.MDP3",
            "ohlcv-1m",
            Stype::RawSymbol,
            "ESZ6",
            FROM,
            FROM + 60,
        )
        .await
}

async fn post_range(client: &DatabentoClient) {
    let _ = get_range(client).await;
}

/// The range POST's refusal, which must name a host its login is not granted.
fn ungranted(answer: Result<(Bytes, serde_json::Value), BrokerageError>) -> String {
    match answer {
        Err(BrokerageError::Network(why)) if why.contains("a host it is not granted") => why,
        other => panic!("not a refused host: {other:?}"),
    }
}

/// Taji's own range POST. The vendor's client is no golden: its `user-agent`
/// names this machine's OS and architecture.
#[tokio::test]
async fn range() {
    let up = Upstream::start().await;
    up.answer(200, "").await;
    post_range(&client(&up)).await;
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/databento/tests/egress/range.txt"
        ),
        &up.sent().await,
    );
}

#[tokio::test]
async fn the_vendors_client_and_the_range_post_send_one_authorization() {
    let up = Upstream::start().await;
    let client = client(&up);
    let _ = client
        .get_cost(
            "GLBX.MDP3",
            "ohlcv-1m",
            Stype::RawSymbol,
            "ESZ6",
            FROM,
            FROM + 60,
        )
        .await;
    post_range(&client).await;
    let sent = up.sent().await;
    let authorizations: Vec<&String> = sent
        .iter()
        .filter_map(|s| match s {
            Sent::Http { headers, .. } => headers.get("authorization"),
            _ => None,
        })
        .collect();
    assert_eq!(authorizations.len(), 2, "one request each");
    let basic = reqwest::Client::new()
        .get("http://127.0.0.1")
        .basic_auth(KEY, None::<&str>)
        .build()
        .expect("a request")
        .headers()["authorization"]
        .to_str()
        .expect("ASCII")
        .to_string();
    assert!(
        authorizations.iter().all(|a| **a == basic),
        "an authorization other than the key's Basic"
    );
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_range_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(
        302,
        &format!("{}/v0/timeseries.get_range", elsewhere.http()),
    )
    .await;
    post_range(&client(&up)).await;
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A login granted the vendor's host alone, aimed at a loopback upstream, is
/// refused before any byte leaves; one granted loopback alone is refused at the
/// gateway's own URL by its host's name, a host the crate declares.
#[tokio::test]
async fn a_range_post_to_an_ungranted_host_reaches_nothing_and_its_own_is_declared() {
    let up = Upstream::start().await;
    up.answer(200, "").await;
    ungranted(get_range(&DatabentoClient::at(login(HOSTS), &up.http())).await);
    assert!(up.sent().await.is_empty(), "the upstream heard it");
    post_range(&client(&up)).await;
    assert_eq!(up.sent().await.len(), 1, "granted, it is heard");

    let why = ungranted(get_range(&DatabentoClient::new(login(&["127.0.0.1"]))).await);
    assert!(
        HOSTS
            .iter()
            .any(|host| why.contains(&format!("a secret for {host},"))),
        "{why}"
    );
}
