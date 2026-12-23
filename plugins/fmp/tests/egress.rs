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

/// A symbol search that finds none, so its names too, then a profile.
#[tokio::test]
async fn lookup() {
    let up = Upstream::start().await;
    for _ in 0..3 {
        up.answer(200, "[]").await;
    }
    let client = client(&up);
    let search = ask(DataProduct::Search, &[("search", "berkshire")]);
    answer(&client, &search).await.expect("none found");
    let none = answer(&client, &ask(DataProduct::Instrument, &[])).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/lookup.txt"
        ),
        &up.sent().await,
    );
}

/// Each statement and the float.
#[tokio::test]
async fn statements() {
    let up = Upstream::start().await;
    let client = client(&up);
    for (kind, asks) in [
        ("income", 2),
        ("balance", 2),
        ("cash_flow", 2),
        ("float", 1),
        ("analyst", 2),
    ] {
        for _ in 0..asks {
            up.answer(200, "[]").await;
        }
        let ask = ask(DataProduct::Fundamentals, &[("kind", kind)]);
        let got = answer(&client, &ask).await;
        assert!(matches!(got, Err(VendorError::NoSource(_))), "{got:?}");
    }
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/statements.txt"
        ),
        &up.sent().await,
    );
}

/// Reports and actions of a stock, then the market's, its offerings and the
/// economic calendar, whose countries FMP is not told.
#[tokio::test]
async fn calendar() {
    let up = Upstream::start().await;
    let client = client(&up);
    let (earnings, actions) = (DataProduct::Earnings, DataProduct::CorporateActions);
    up.answer(200, "[]").await;
    let none = answer(&client, &ask(earnings, &[])).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    for _ in 0..2 {
        up.answer(200, "[]").await;
    }
    (answer(&client, &ask(actions, &[])).await).expect("a stock of none");
    for (product, asks) in [(earnings, 1), (actions, 2), (DataProduct::Ipos, 1)] {
        for _ in 0..asks {
            up.answer(200, "[]").await;
        }
        let market = Unit {
            asked: None,
            from: Some(WEEK.0),
            to: Some(WEEK.1),
            ..ask(product, &[])
        };
        answer(&client, &market).await.expect("a week of none");
    }
    up.answer(200, "[]").await;
    let day = |text: &str| text.parse().expect("a date");
    let week = events_ask(day("2026-12-14"), day("2026-12-18"), &["US".into()]);
    answer(&client, &week).await.expect("a week of none");
    // Corporate actions' two routes are asked at once, in no set order.
    let mut sent = up.sent().await;
    sent.sort_by_key(|sent| match sent {
        Sent::Http { target, .. } => target.clone(),
        _ => panic!("not a GET"),
    });
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/calendar.txt"
        ),
        &sent,
    );
}

/// A symbol's news and releases, the market's latest, each hotlist, a screen,
/// then a screen by a tag FMP does not know, unsent.
#[tokio::test]
async fn market() {
    let up = Upstream::start().await;
    for _ in 0..7 {
        up.answer(200, "[]").await;
    }
    let client = client(&up);
    let news = Unit {
        from: Some(WEEK.0),
        to: Some(WEEK.1),
        limit: Some(20),
        ..ask(DataProduct::News, &[])
    };
    answer(&client, &news).await.expect("the symbol's");
    let latest = Unit {
        asked: None,
        ..news
    };
    answer(&client, &latest).await.expect("the market's");
    let screen = |words: &[(&str, &str)]| Unit {
        asked: None,
        ..ask(DataProduct::Screener, words)
    };
    for scan in ["gainers", "losers", "most_actives"] {
        let hotlist = screen(&[("scan", scan)]);
        answer(&client, &hotlist).await.expect("the list");
    }
    let filter = "marketCapMoreThan=1000000000;sector=Consumer Cyclical;isEtf=false";
    let filtered = screen(&[("scan", "screen"), ("filter", filter)]);
    answer(&client, &filtered).await.expect("the screen");
    let unknown = screen(&[("scan", "screen"), ("filter", "abovePrice=10")]);
    let none = answer(&client, &unknown).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    let mut sent = up.sent().await;
    // The symbol's two run at once and arrive in either order.
    sent[..2].sort_by_key(|sent| match sent {
        Sent::Http { target, .. } => target.clone(),
        _ => String::new(),
    });
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/market.txt"
        ),
        &sent,
    );
}

/// A stock's, an insider's and the market's trades, Congress's of each kind,
/// a stock's executives' pay and each index's members, then those of an index
/// FMP does not list, unsent.
#[tokio::test]
async fn disclosures() {
    let up = Upstream::start().await;
    let client = client(&up);
    let stock = |product| Unit {
        from: Some(WEEK.0),
        to: Some(WEEK.1),
        ..ask(product, &[])
    };
    let market = |product, words: &[(&str, &str)]| Unit {
        asked: None,
        from: Some(WEEK.0),
        to: Some(WEEK.1),
        ..ask(product, words)
    };
    let members = |index: &str| Unit {
        class: InstrumentClass::Index,
        asked: Some(index.parse().expect("an item")),
        ..ask(DataProduct::Constituents, &[])
    };
    let (insiders, congress) = (DataProduct::InsiderTrades, DataProduct::PoliticalTrades);
    for (ask, routes) in [
        (stock(insiders), 1),
        (market(insiders, &[("insider", "42")]), 1),
        (market(insiders, &[]), 1),
        (stock(congress), 2),
        (market(congress, &[("politician", "Avery Example")]), 2),
        (market(congress, &[]), 2),
        (stock(DataProduct::ExecutiveComp), 1),
        (members("index:$SPX"), 1),
        (members("index:$NDX"), 1),
        (members("index:$DJI"), 1),
    ] {
        for _ in 0..routes {
            up.answer(200, "[]").await;
        }
        answer(&client, &ask).await.expect("none disclosed");
    }
    let none = answer(&client, &members("index:$RUT")).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    // Congress's two chambers are asked at once, in no set order.
    let mut sent = up.sent().await;
    sent.sort_by_key(|sent| match sent {
        Sent::Http { target, .. } => target.clone(),
        _ => panic!("not a GET"),
    });
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/disclosures.txt"
        ),
        &sent,
    );
}

/// A fund's holdings, of which a stock has none.
#[tokio::test]
async fn funds() {
    let up = Upstream::start().await;
    up.answer(200, "[]").await;
    let none = answer(&client(&up), &ask(DataProduct::Constituents, &[])).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    golden(
        concat!(env!("TAJI_CHECKOUT"), "/plugins/fmp/tests/egress/funds.txt"),
        &up.sent().await,
    );
}

/// A stock's estimates of both periods, its ratings and the market's latest, the
/// list of its calls and one of them, which it has none of.
#[tokio::test]
async fn analysts() {
    let up = Upstream::start().await;
    let client = client(&up);
    let (ratings, calls) = (DataProduct::Ratings, DataProduct::Transcripts);
    let latest = Unit {
        asked: None,
        from: Some(WEEK.0),
        to: Some(WEEK.1),
        limit: Some(20),
        ..ask(ratings, &[])
    };
    for (ask, routes) in [
        (ask(DataProduct::Estimates, &[]), 2),
        (ask(ratings, &[]), 2),
        (latest, 2),
        (ask(calls, &[]), 1),
        (ask(calls, &[("call", "2026Q3")]), 1),
    ] {
        for _ in 0..routes {
            up.answer(200, "[]").await;
        }
        match answer(&client, &ask).await {
            Ok(_) if ask.asked.is_none() => {}
            Err(VendorError::NoSource(_)) if ask.asked.is_some() => {}
            got => panic!("{ask:?}: {got:?}"),
        }
    }
    // Two routes of one ask are asked at once, in no set order.
    let mut sent = up.sent().await;
    sent.sort_by_key(|sent| match sent {
        Sent::Http { target, .. } => target.clone(),
        _ => panic!("not a GET"),
    });
    golden(
        concat!(
            env!("TAJI_CHECKOUT"),
            "/plugins/fmp/tests/egress/analysts.txt"
        ),
        &sent,
    );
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
        ("equity:AAPL", T::FifteenMinute, Adjustment::SplitSpinoff),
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
