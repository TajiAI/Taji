//! What FMP's client and sockets send, over a loopback `Upstream` with a
//! synthetic key: the goldens its `Egress` client keeps byte-identical, the
//! redirect its client never follows, and the hosts its key may reach.

use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Grant};
use taji_fmp::live::{FmpStream, Heard};
use taji_fmp::source::answer;
use taji_fmp::{Client, FmpError};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::releases::events_ask;
use taji_plugin::vendor::types::{Adjustment, Timeframe};
use taji_plugin::vendor::{Unit, VendorError};
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroizing;

const KEY: &str = "fmp-TEST";

/// 2026-12-14 to 2026-12-19, 00:00Z.
const WEEK: (i64, i64) = (1_797_206_400, 1_797_638_400);

fn client(up: &Upstream) -> Client {
    let (_, login) = fixed("fmp", &["key"], &[("key", KEY)]);
    Client::new(login, &up.http())
}

/// A quote, a list, a page of bars on each basis, then the key check.
#[tokio::test]
async fn rest() {
    let up = Upstream::start().await;
    for _ in 0..6 {
        up.answer(200, "[]").await;
    }
    let client = client(&up);
    let aapl = "equity:AAPL".parse().expect("an item");
    client.quote("BRK-B").await.expect("the quote");
    client.quotes(&["AAPL", "MSFT"]).await.expect("the list");
    for basis in [
        Adjustment::SplitSpinoff,
        Adjustment::Raw,
        Adjustment::SplitDividendSpinoff,
    ] {
        client
            .bars_raw(&aapl, Timeframe::Daily, WEEK, basis)
            .await
            .expect("the bars");
    }
    client.check().await.expect("the key accepted");
    golden(
        concat!(env!("TAJI_CHECKOUT"), "/plugins/fmp/tests/egress/rest.txt"),
        &up.sent().await,
    );
}

/// `product` of BRK.B, as the hub asks it.
fn ask(product: DataProduct, words: &[(&str, &str)]) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Equity,
        asked: Some("equity:BRK.B".parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect(),
        refresh: false,
    }
}

/// Each golden's asks, every route answered none: how many routes each asks, and
/// whether none is an answer or no source. One of no route goes unsent. Routes
/// asked at once arrive in no set order, so a golden's first `loose` requests are
/// sorted.
#[tokio::test]
async fn each_read_sends_its_golden() {
    use DataProduct as P;
    let of = |product| ask(product, &[]);
    let kind = |kind: &str| ask(P::Fundamentals, &[("kind", kind)]);
    let week = |ask: Unit| Unit {
        from: Some(WEEK.0),
        to: Some(WEEK.1),
        ..ask
    };
    let market = |ask: Unit| Unit {
        asked: None,
        ..week(ask)
    };
    let latest = |ask: Unit| Unit {
        limit: Some(20),
        ..market(ask)
    };
    let news = Unit {
        limit: Some(20),
        ..week(of(P::News))
    };
    let screen = |words: &[(&str, &str)]| Unit {
        asked: None,
        ..ask(P::Screener, words)
    };
    let filter = "marketCapMoreThan=1000000000;sector=Consumer Cyclical;isEtf=false";
    let members = |index: &str| Unit {
        class: InstrumentClass::Index,
        asked: Some(index.parse().expect("an item")),
        ..of(P::Constituents)
    };
    let day = |text: &str| text.parse().expect("a date");
    // Whose countries FMP is not told.
    let events = events_ask(day("2026-12-14"), day("2026-12-18"), &["US".into()]);
    let politician = ask(P::PoliticalTrades, &[("politician", "Avery Example")]);
    for (name, loose, asks) in [
        (
            "disclosures",
            13,
            vec![
                (week(of(P::InsiderTrades)), 1, true),
                (market(ask(P::InsiderTrades, &[("insider", "42")])), 1, true),
                (market(of(P::InsiderTrades)), 1, true),
                (week(of(P::PoliticalTrades)), 2, true),
                (market(politician), 2, true),
                (market(of(P::PoliticalTrades)), 2, true),
                (week(of(P::ExecutiveComp)), 1, true),
                (members("index:$SPX"), 1, true),
                (members("index:$NDX"), 1, true),
                (members("index:$DJI"), 1, true),
                (members("index:$RUT"), 0, false),
            ],
        ),
        ("funds", 0, vec![(of(P::Constituents), 1, false)]),
        (
            "lookup",
            0,
            vec![
                (ask(P::Search, &[("search", "berkshire")]), 2, true),
                (of(P::Instrument), 1, false),
            ],
        ),
        (
            "statements",
            0,
            vec![
                (kind("income"), 2, false),
                (kind("balance"), 2, false),
                (kind("cash_flow"), 2, false),
                (kind("float"), 1, false),
                (kind("analyst"), 2, false),
            ],
        ),
        (
            "calendar",
            8,
            vec![
                (of(P::Earnings), 1, false),
                (of(P::CorporateActions), 2, true),
                (market(of(P::Earnings)), 1, true),
                (market(of(P::CorporateActions)), 2, true),
                (market(of(P::Ipos)), 1, true),
                (events, 1, true),
            ],
        ),
        (
            "market",
            2,
            vec![
                (news, 2, true),
                (latest(of(P::News)), 1, true),
                (screen(&[("scan", "gainers")]), 1, true),
                (screen(&[("scan", "losers")]), 1, true),
                (screen(&[("scan", "most_actives")]), 1, true),
                (screen(&[("scan", "screen"), ("filter", filter)]), 1, true),
                (
                    screen(&[("scan", "screen"), ("filter", "abovePrice=10")]),
                    0,
                    false,
                ),
            ],
        ),
        (
            "analysts",
            8,
            vec![
                (of(P::Estimates), 2, false),
                (of(P::Ratings), 2, false),
                (latest(of(P::Ratings)), 2, true),
                (of(P::Transcripts), 1, false),
                (ask(P::Transcripts, &[("call", "2026Q3")]), 1, false),
            ],
        ),
    ] {
        let up = Upstream::start().await;
        let client = client(&up);
        for (ask, routes, answered) in asks {
            for _ in 0..routes {
                up.answer(200, "[]").await;
            }
            match answer(&client, &ask).await {
                Ok(_) if answered => {}
                Err(VendorError::NoSource(_)) if !answered => {}
                got => panic!("{name}: {ask:?}: {got:?}"),
            }
        }
        let mut sent = up.sent().await;
        let loose = sent.len().min(loose);
        sent[..loose].sort_by_key(|sent| match sent {
            Sent::Http { target, .. } => target.clone(),
            _ => panic!("not a GET"),
        });
        let path = format!(
            "{}/plugins/fmp/tests/egress/{name}.txt",
            env!("TAJI_CHECKOUT")
        );
        golden(&path, &sent);
    }
}

/// Bars of each class, then an equity's at each intraday size, raw and not.
#[tokio::test]
async fn bars() {
    use Timeframe as T;
    let up = Upstream::start().await;
    let asks = [
        ("index:$SPX", T::Daily, Adjustment::SplitSpinoff),
        ("crypto:BTC/USD", T::Daily, Adjustment::SplitSpinoff),
        ("forex:EUR/USD", T::Daily, Adjustment::SplitSpinoff),
        ("index:$SPX", T::OneMinute, Adjustment::SplitSpinoff),
        ("equity:AAPL", T::OneMinute, Adjustment::SplitSpinoff),
        ("equity:AAPL", T::FiveMinute, Adjustment::Raw),
        ("equity:AAPL", T::ThirtyMinute, Adjustment::Raw),
    ];
    let client = client(&up);
    for (item, timeframe, basis) in asks {
        up.answer(200, "[]").await;
        client
            .bars_raw(&item.parse().expect("an item"), timeframe, WEEK, basis)
            .await
            .expect("the bars");
    }
    golden(
        concat!(env!("TAJI_CHECKOUT"), "/plugins/fmp/tests/egress/bars.txt"),
        &up.sent().await,
    );
}

/// A socket's handshake, its login with the key in the frame alone, and a
/// subscription once that is answered.
#[tokio::test]
async fn socket() {
    let up = Upstream::start().await;
    let quote = r#"{"s":"zzz","t":1797863460000,"type":"Q","bp":10.5,"bs":3,"ap":10.75,"as":4}"#;
    up.say(vec![
        // One goes out at the accept, before the login.
        Message::text(r#"{"event":"heartbeat"}"#),
        Message::text(r#"{"event":"login","status":200,"message":"Welcome"}"#),
        Message::text(quote),
    ])
    .await;
    let (_, login) = fixed("fmp", &["key"], &[("key", KEY)]);
    let stream = FmpStream::new(login, &up.ws());
    let mut heard = stream.subscribe("ZZZ");
    let quote = serde_json::from_str(quote).expect("a frame");
    assert_eq!(heard.recv().await, Ok(Heard::Tick(quote)));
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/socket.txt"
        ),
        &up.sent().await,
    );
    assert!(!format!("{stream:?}").contains(KEY));
}

/// A redirect elsewhere is answered as it came, never followed.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (up, elsewhere) = (Upstream::start().await, Upstream::start().await);
    up.redirect(302, &format!("{}/stable/quote", elsewhere.http()))
        .await;
    let got = client(&up).check().await;
    assert!(matches!(got, Err(FmpError::Refused(_))), "{got:?}");
    assert_eq!(up.sent().await.len(), 1);
    assert!(
        elsewhere.sent().await.is_empty(),
        "the redirect was followed"
    );
}

/// A login granted FMP's host alone, aimed at a loopback upstream: refused
/// before any byte leaves, in words that hold neither the key nor a URL.
#[tokio::test]
async fn a_send_to_an_ungranted_host_reaches_nothing() {
    let up = Upstream::start().await;
    up.answer(200, "[]").await;
    let login = Egress::new().admit(Grant {
        plugin: "fmp",
        record: "fmp",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(KEY.to_owned()))],
        hosts: &["financialmodelingprep.com"],
        reveal: &[],
    });
    let why = match Client::new(login, &up.http()).check().await {
        Err(FmpError::Unreachable(why)) if why.contains("a host it is not granted") => why,
        other => panic!("not a refused host: {other:?}"),
    };
    assert!(!why.contains(KEY) && !why.contains("http"), "{why}");
    assert!(up.sent().await.is_empty(), "the upstream heard it");
}
