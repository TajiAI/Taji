//! What FRED sends, over a loopback `Upstream` with a synthetic key: the
//! golden its `Egress` client keeps byte-identical, the redirect its
//! client never follows, and the hosts its key may reach.

use chrono::NaiveDate;
use taji_brokerage::egress::harness::{Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant};
use taji_fred::{Client, FredError};
use zeroize::Zeroizing;

const KEY: &str = "fred-TEST";

fn client(up: &Upstream) -> Client {
    let (_, login) = fixed("fred", &["key"], &[("key", KEY)]);
    Client::new(login, &up.http())
}

fn day(s: &str) -> NaiveDate {
    s.parse().expect("a date")
}

/// The releases of a span over two pages, a series at two vintages, then the
/// key check.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(
        200,
        r#"{"count":1001,"release_dates":[{"release_id":10,"release_name":"Consumer Price Index","date":"2026-10-14"}]}"#,
    )
    .await;
    up.answer(200, r#"{"count":1001,"release_dates":[]}"#).await;
    up.answer(200, r#"{"observations":[]}"#).await;
    up.answer(200, "{}").await;
    let client = client(&up);
    let dates = client
        .release_dates(day("2026-10-12"), day("2026-10-19"))
        .await
        .expect("both pages");
    assert_eq!(dates.len(), 1);
    client
        .vintages(
            "CPIAUCSL",
            &[day("2026-10-13"), day("2026-10-14")],
            day("2026-06-01"),
        )
        .await
        .expect("the observations");
    client.check().await.expect("the key accepted");
    golden(
        concat!(env!("TAJI_CHECKOUT"), "/plugins/fred/tests/egress/rest.txt"),
        &up.sent().await,
    );
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(302, &format!("{}/series", elsewhere.http()))
        .await;
    let _ = client(&up).check().await;
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A login granted FRED's host alone, aimed at a loopback upstream: refused
/// before any byte leaves, in words that hold neither the key nor a URL.
#[tokio::test]
async fn a_send_to_an_ungranted_host_reaches_nothing() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let login = Egress::new().admit(Grant {
        plugin: "fred",
        record: "fred",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
        hosts: &["api.stlouisfed.org"],
        reveal: &[],
    });
    let why = match Client::new(login, &up.http()).check().await {
        Err(FredError::Unreachable(why)) if why.contains("a host it is not granted") => why,
        other => panic!("not a refused host: {other:?}"),
    };
    assert!(!why.contains(KEY) && !why.contains("http"), "{why}");
    assert!(up.sent().await.is_empty(), "the upstream heard it");
}
