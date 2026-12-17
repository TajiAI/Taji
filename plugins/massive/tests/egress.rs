//! What Massive sends, over a loopback `Upstream` with a synthetic key: the
//! goldens its `Egress` client keeps byte-identical, and the redirect
//! its client never follows.

use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::{Access, BrokerageError, InstrumentClass, Subject};
use taji_massive::MassiveClient;
use taji_massive::live::{Cluster, MassiveStream};
use tokio_tungstenite::tungstenite::Message;

const KEY: &str = "k-TEST";
/// 2024-01-02 14:30 UTC.
const FROM: i64 = 1_704_205_800;

fn client(up: &Upstream) -> MassiveClient {
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    MassiveClient::new(login, &up.http())
}

fn it(text: &str) -> Subject {
    text.parse().expect("a subject")
}

fn headers(sent: &[Sent]) -> Vec<&std::collections::BTreeMap<String, String>> {
    sent.iter()
        .filter_map(|s| match s {
            Sent::Http { headers, .. } => Some(headers),
            _ => None,
        })
        .collect()
}

/// An option quote, then a paged read whose first `next_url` carries an `apiKey`.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    up.answer(200, r#"{"status":"OK","results":{}}"#).await;
    up.answer(
        200,
        &format!(
            r#"{{"results":[{{"price":1.0,"sip_timestamp":1704205800000000000}}],"next_url":"{}/v3/trades/AAPL?cursor=p2&apiKey=leak"}}"#,
            up.http()
        ),
    )
    .await;
    up.answer(
        200,
        r#"{"results":[{"price":2.0,"sip_timestamp":1704205801000000000}]}"#,
    )
    .await;
    let client = client(&up);
    let _ = client.quote(&it("option:SPY251219C00650000")).await;
    let (rows, clamped) = client
        .trades(&it("equity:AAPL"), FROM, FROM + 60)
        .await
        .expect("both pages");
    assert!(!clamped);
    assert_eq!(rows.len(), 2);
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/massive/tests/egress/rest.txt"
        ),
        &up.sent().await,
    );
}

/// The stocks probe's handshake and auth frame.
#[tokio::test]
async fn socket() {
    let up = Upstream::start().await;
    up.say(vec![
        Message::text(
            r#"[{"ev":"status","status":"connected","message":"Connected Successfully"}]"#,
        ),
        Message::text(r#"[{"ev":"status","status":"auth_success","message":"authenticated"}]"#),
    ])
    .await;
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    let stream = MassiveStream::new(login, (up.ws(), up.ws()));
    assert_eq!(stream.probe(Cluster::Stocks).await, Some(Access::Realtime));
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/massive/tests/egress/socket.txt"
        ),
        &up.sent().await,
    );
}

/// The probe's URL carries today's date, so it is no golden: its headers are a read's.
#[tokio::test]
async fn the_probe_sends_what_a_read_sends() {
    let up = Upstream::start().await;
    let client = client(&up);
    let _ = client.probe_class(InstrumentClass::Equity).await;
    let probed = up.sent().await.len();
    assert_eq!(probed, 1, "one GET");
    let _ = client.quote(&it("equity:AAPL")).await;
    let sent = up.sent().await;
    let all = headers(&sent);
    assert_eq!(all.len(), probed + 1);
    assert_eq!(
        all[0], all[probed],
        "a probe's headers differ from a read's"
    );
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(302, &format!("{}/v2/last/nbbo/AAPL", elsewhere.http()))
        .await;
    let _ = client(&up).quote(&it("equity:AAPL")).await;
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A login granted the vendor's host alone sends nothing to another.
#[tokio::test]
async fn a_send_to_an_ungranted_host_reaches_nothing() {
    let up = Upstream::start().await;
    let login = Egress::new().admit(Grant {
        plugin: "massive",
        record: "massive",
        identity: &["key"],
        fields: vec![("key", zeroize::Zeroizing::new(KEY.into()))],
        hosts: &["api.massive.com"],
        reveal: &[],
    });
    let refused = MassiveClient::new(login, &up.http())
        .quote(&it("equity:AAPL"))
        .await;
    assert!(
        matches!(&refused, Err(BrokerageError::Network(why)) if why.starts_with("refused: massive:")),
        "{refused:?}"
    );
    assert!(up.sent().await.is_empty());
}
