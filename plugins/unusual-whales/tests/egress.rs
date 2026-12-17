//! What Unusual Whales' client sends, over a loopback `Upstream` with a
//! synthetic token: the golden its `Egress` client keeps byte-identical, the
//! redirect its client never follows, and the hosts its token may reach.

use taji_brokerage::egress::harness::{Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant};
use taji_unusual_whales::{Client, UwError};
use zeroize::Zeroizing;

const KEY: &str = "unusual-whales-TEST";

fn client(up: &Upstream) -> Client {
    let (_, login) = fixed("unusual-whales", &["key"], &[("key", KEY)]);
    Client::new(login, &up.http())
}

/// A tape page, a chain page, a year of IV, its daily totals, then the token check.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(
        200,
        r#"{"data":[{"id":"t1","option_chain_id":"SPY261218C00100000","executed_at":"2026-12-11T15:00:00Z","price":"1.00","size":1}]}"#,
    )
    .await;
    up.answer(200, r#"{"data":[{"option_symbol":"SPY261218C00100000"}]}"#)
        .await;
    up.answer(
        200,
        r#"{"data":[{"date":"2026-12-10","volatility":"0.25","updated_at":"2026-12-10 21:00:00 UTC"}]}"#,
    )
    .await;
    up.answer(
        200,
        r#"{"data":[{"date":"2026-12-10","call_volume":1000,"put_volume":800,"call_open_interest":5000,"put_open_interest":4000}]}"#,
    )
    .await;
    up.answer(200, r#"{"data":[]}"#).await;
    let client = client(&up);
    let tape = client
        .tape("SPY", 1_797_000_000_000, 1_797_001_200_000)
        .await
        .expect("the tape");
    assert_eq!(tape.rows.len(), 1);
    let contracts = client
        .contracts("SPY", Some("2026-12-04"), Some("2026-12-18"))
        .await
        .expect("the chain");
    assert_eq!(contracts.len(), 1);
    let days = client.iv_rank("SPY", None).await.expect("the IV");
    assert_eq!(days.len(), 1);
    let totals = client.options_volume("SPY").await.expect("the volume");
    assert_eq!(totals.len(), 1);
    client.check().await.expect("the token accepted");
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/unusual-whales/tests/egress/rest.txt"
        ),
        &up.sent().await,
    );
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(
        302,
        &format!("{}/api/stock/SPY/option-contracts", elsewhere.http()),
    )
    .await;
    let _ = client(&up).check().await;
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A login granted UW's host alone, aimed at a loopback upstream: refused
/// before any byte leaves, in words that hold neither the token nor a URL.
#[tokio::test]
async fn a_send_to_an_ungranted_host_reaches_nothing() {
    let up = Upstream::start().await;
    up.answer(200, r#"{"data":[]}"#).await;
    let login = Egress::new().admit(Grant {
        plugin: "unusual-whales",
        record: "unusual-whales",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
        hosts: &["api.unusualwhales.com"],
        reveal: &[],
    });
    let why = match Client::new(login, &up.http()).check().await {
        Err(UwError::Unreachable(why)) if why.contains("a host it is not granted") => why,
        other => panic!("not a refused host: {other:?}"),
    };
    assert!(!why.contains(KEY) && !why.contains("http"), "{why}");
    assert!(up.sent().await.is_empty(), "the upstream heard it");
}
