use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::TcpListener;

use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::FACTS;
use crate::tests::{answering, client, sent};

/// 2026-12-21 14:30Z, 09:30 in New York.
const OPEN: i64 = 1_797_863_400;

const RESTRICTED: &str =
    "Restricted Endpoint: This endpoint is not available under your current subscription";

fn ask(product: DataProduct, words: &[(&str, &str)]) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Equity,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect::<BTreeMap<_, _>>(),
        refresh: false,
    }
}

fn of_zed() -> Unit {
    Unit {
        asked: Some("equity:ZZZ.B".parse().expect("an item")),
        ..ask(DataProduct::News, &[])
    }
}

fn written(symbol: Value, published: &str, slug: &str) -> Value {
    json!({"symbol": symbol, "publishedDate": published, "publisher": "Zed Wire",
           "title": "Zed makes a widget", "image": "https://images.example/zed.jpg",
           "site": "zed.example", "text": "It is a widget.",
           "url": format!("https://zed.example/{slug}")})
}

fn ok(rows: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(rows)
}

#[tokio::test]
async fn a_symbols_news_is_its_stories_and_its_releases_inside_the_span() {
    let server = MockServer::start().await;
    for (route, rows) in [
        (
            "stock",
            json!([
                written(json!("ZZZ-B"), "2026-12-21 09:30:00", "at-the-end"),
                written(json!("ZZZ-B"), "2026-12-21 09:29:59", "story"),
                written(json!("ZZZ-B"), "2026-12-20 09:29:59", "before"),
            ]),
        ),
        (
            "press-releases",
            json!([written(json!("ZZZ-B"), "2026-12-20 09:30:00", "release")]),
        ),
    ] {
        Mock::given(path(format!("/stable/news/{route}")))
            .and(query_param("symbols", "ZZZ-B"))
            .and(query_param("from", "2026-12-20"))
            .and(query_param("to", "2026-12-21"))
            .and(query_param("limit", "7"))
            .respond_with(ok(rows))
            .expect(1)
            .mount(&server)
            .await;
    }
    let ask = Unit {
        from: Some(OPEN - 86_400),
        to: Some(OPEN),
        limit: Some(7),
        ..of_zed()
    };
    let rows = news_rows(&news(&client(&server), &ask).await.unwrap(), OPEN);
    let got: Vec<_> = (rows.iter())
        .map(|row| (row.id.as_str(), row.published_utc, row.knowable_utc))
        .collect();
    let (story, release) = (OPEN - 1, OPEN - 86_400);
    assert_eq!(
        got,
        [
            ("https://zed.example/story", story, story),
            ("https://zed.example/release", release, release),
        ]
    );
    assert_eq!(rows[0].symbols, ["ZZZ.B"]);
    assert_eq!(rows[0].source.as_deref(), Some("Zed Wire"));
    let filled: BTreeSet<&str> = rows.iter().flat_map(Filled::filled).collect();
    assert_fills(&FACTS, InstrumentClass::Equity, DataProduct::News, filled);
}

#[tokio::test]
async fn an_ask_naming_no_symbol_is_the_markets_latest() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/news/stock-latest"))
        .and(query_param("limit", "250"))
        .respond_with(ok(json!([written(
            Value::Null,
            "2026-07-01 09:30:00",
            "summer"
        )])))
        .expect(1)
        .mount(&server)
        .await;
    let ask = Unit {
        limit: Some(5_000),
        ..ask(DataProduct::News, &[])
    };
    let rows = news_rows(&news(&client(&server), &ask).await.unwrap(), OPEN);
    assert!(rows[0].symbols.is_empty());
    assert_eq!(rows[0].published_utc, 1_782_912_600, "13:30Z in summer");
}

#[test]
fn one_story_under_several_symbols_is_one_row_naming_them_all() {
    let at = "2026-12-21 09:30:00";
    let body = json!({"rows": [
        written(json!("ZZZ-B"), at, "both"),
        written(json!("YYY"), at, "other"),
        written(json!("YYY"), at, "both"),
        written(json!("ZZZ-B"), at, "both"),
        written(json!("ZZZ.TO"), at, "both"),
    ]});
    let rows = news_rows(&body, OPEN);
    let got: Vec<_> = (rows.iter())
        .map(|row| (row.id.as_str(), row.symbols.join(" ")))
        .collect();
    assert_eq!(
        got,
        [
            ("https://zed.example/both", "ZZZ.B YYY".to_string()),
            ("https://zed.example/other", "YYY".to_string()),
        ]
    );
    assert!(reference::news::to_batch(&rows).is_ok());
}

/// The upstream answers neither read until it has heard both.
#[tokio::test]
async fn a_symbols_two_reads_run_at_once() {
    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", upstream.local_addr().unwrap());
    let heard = std::thread::spawn(move || {
        let both = [(); 2].map(|()| {
            let (mut stream, _) = upstream.accept().unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                head.extend(byte);
            }
            let head = String::from_utf8(head).unwrap();
            (stream, head.split(['?', ' ']).nth(1).unwrap().to_string())
        });
        both.map(|(mut stream, route)| {
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n[]");
            route
        })
    });
    let c = Client {
        base,
        ..client(&MockServer::start().await)
    };
    let got = news(&c, &of_zed()).await;
    let mut routes = heard.join().unwrap();
    routes.sort();
    assert_eq!(
        routes,
        ["/stable/news/press-releases", "/stable/news/stock"]
    );
    assert_eq!(got.unwrap(), json!({"rows": []}));
}

#[tokio::test]
async fn a_plan_without_releases_has_its_news_and_any_other_refusal_is_the_asks() {
    let story = || {
        let row = written(json!("ZZZ-B"), "2026-12-21 09:30:00", "story");
        ok(json!([row]))
    };
    let gated = || ResponseTemplate::new(402).set_body_string(RESTRICTED);
    let limited = || ResponseTemplate::new(429);
    for (stories, releases, served) in [
        (story(), gated(), true),
        (gated(), story(), false),
        (story(), limited(), false),
    ] {
        let server = MockServer::start().await;
        for (route, answer) in [("stock", stories), ("press-releases", releases)] {
            Mock::given(path(format!("/stable/news/{route}")))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        let got = news(&client(&server), &of_zed()).await;
        assert_eq!(got.is_ok(), served, "{got:?}");
        assert!(!matches!(got, Err(VendorError::PlanRefused(_))), "{got:?}");
    }
}

fn mover(symbol: &str) -> Value {
    json!({"symbol": symbol, "price": 11.0, "name": "Zed Corp", "change": 1.0,
           "changesPercentage": 10.0, "exchange": "NYSE"})
}

fn screened(symbol: &str) -> Value {
    json!({"symbol": symbol, "companyName": "Zed Corp", "marketCap": 5_000_000,
           "sector": "Industrials", "industry": "Widgets", "beta": 1.5, "price": 11.0,
           "lastAnnualDividend": 0.4, "volume": 1000, "exchange": "New York Stock Exchange",
           "exchangeShortName": "NYSE", "country": "US", "isEtf": false, "isFund": false,
           "isActivelyTrading": true})
}

#[tokio::test]
async fn each_hotlist_is_its_own_route_and_a_screen_carries_its_filter() {
    let server = MockServer::start().await;
    let routes = ["biggest-gainers", "biggest-losers", "most-actives"];
    for route in routes {
        Mock::given(path(format!("/stable/{route}")))
            .respond_with(ok(json!([mover(route), mover("ZZZ-B")])))
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(path("/stable/company-screener"))
        .and(query_param("sector", "Consumer Cyclical"))
        .and(query_param("priceMoreThan", "10"))
        .and(query_param("isActivelyTrading", "true"))
        .respond_with(ok(json!([
            screened("ZZZ.TO"),
            screened("ZZZ-B"),
            screened("YYY")
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let mut filled = BTreeSet::new();
    for (hotlist, route) in HOTLISTS.iter().zip(routes) {
        let body = screener(&c, &ask(DataProduct::Screener, hotlist.words))
            .await
            .unwrap();
        let rows = screener_rows(&body, OPEN);
        assert_eq!(rows[0].symbol, route.replace('-', "."));
        let row = &rows[1];
        assert_eq!((row.rank, row.symbol.as_str()), (2, "ZZZ.B"));
        assert_eq!(row.list.as_deref(), Some(hotlist.list));
        assert_eq!(
            [row.last, row.change, row.change_pct, row.volume],
            [Some(11.into()), Some(1.into()), Some(10.into()), None]
        );
        filled.extend(row.filled());
    }
    let filter = "sector=Consumer Cyclical; priceMoreThan = 10;";
    let words = [("scan", "screen"), ("filter", filter)];
    let body = screener(&c, &ask(DataProduct::Screener, &words))
        .await
        .unwrap();
    let rows = screener_rows(&body, OPEN);
    let got: Vec<_> = (rows.iter())
        .map(|row| (row.rank, row.symbol.as_str(), row.list.as_deref()))
        .collect();
    assert_eq!(got, [(1, "ZZZ.B", None), (2, "YYY", None)]);
    assert_eq!(rows[0].name.as_deref(), Some("Zed Corp"));
    assert_eq!(rows[0].volume, Some(1000.into()));
    filled.extend(rows[0].filled());
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::Screener,
        filled,
    );
}

#[tokio::test]
async fn a_filter_fmp_would_ignore_is_no_source_unsent() {
    let (server, c) = answering(ok(json!([]))).await;
    for (scan, filter) in [
        ("screen", "abovePrice=10"),
        ("screen", "sector=Energy;pricemorethan=10"),
        ("gainers", "sector=Energy"),
    ] {
        let words = [("scan", scan), ("filter", filter)];
        let got = screener(&c, &ask(DataProduct::Screener, &words)).await;
        assert!(
            matches!(got, Err(VendorError::NoSource(_))),
            "{filter}: {got:?}"
        );
    }
    let words = [("scan", "screen"), ("filter", "sector")];
    let got = screener(&c, &ask(DataProduct::Screener, &words)).await;
    assert!(matches!(got, Err(VendorError::Ask(_))), "{got:?}");
    assert_eq!(sent(&server).await, 0);
}

#[tokio::test]
async fn a_screen_the_plan_lacks_leaves_the_hotlists_on() {
    let (_server, c) = answering(ResponseTemplate::new(402).set_body_string(RESTRICTED)).await;
    let got = screener(&c, &ask(DataProduct::Screener, &[("scan", "screen")])).await;
    assert!(
        matches!(&got, Err(VendorError::NoSource(why)) if why.contains(RESTRICTED)),
        "{got:?}"
    );
}
