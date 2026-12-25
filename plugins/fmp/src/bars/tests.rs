use serde_json::json;
use taji_plugin::vendor::{Source, VendorError};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::Fmp;
use crate::tests::{MONDAY, RESTRICTED_BODY, answering, client, it, sent, text};

/// `at`'s UTC date, as FMP spells it.
fn day(at: i64) -> String {
    date(at, UTC).unwrap().to_string()
}

/// A `full` row `n` days before [`MONDAY`], its `vwap` stated.
fn full(n: i64) -> Value {
    json!({"symbol": "ZZZ", "date": day(MONDAY - n * DAY),
           "open": 10.0, "high": 12.0, "low": 9.0, "close": 11.0, "volume": 1000,
           "change": 1.0, "changePercent": 10.0, "vwap": 10.5})
}

fn full_bar(time: i64) -> OHLCV {
    OHLCV {
        time,
        open: 10.into(),
        high: 12.into(),
        low: 9.into(),
        close: 11.into(),
        volume: 1000.into(),
        ..OHLCV::default()
    }
}

/// Each case's pages by the last day asked, one of no rows rate limited.
#[tokio::test]
async fn a_page_is_followed_from_its_oldest_day_and_one_rate_limited_leaves_the_days_held_whole() {
    use Timeframe::{Daily, ThirtyMinute};
    let page = PAGE as i64;
    let start = MONDAY - (page + 2) * DAY;
    let oldest = MONDAY - (page - 1) * DAY;
    let monday = at("2026-12-14T00:00:00Z");
    let friday = at("2026-12-18T14:30:00Z");
    let days = |n: std::ops::Range<i64>| Some(n.map(full).collect::<Vec<_>>());
    let minutes =
        |stamps: &[&str]| Some(stamps.iter().map(|stamp| minute(stamp)).collect::<Vec<_>>());
    let ats = |utc: &[&str]| utc.iter().map(|utc| at(utc)).collect::<Vec<_>>();
    for (case, timeframe, (from, to), pages, times, whole_from) in [
        (
            "a full page of days, then one ending the day before its oldest",
            Daily,
            (start, MONDAY + DAY),
            vec![
                (day(MONDAY), days(0..page)),
                (day(MONDAY - page * DAY), days(page..page + 3)),
            ],
            (0..page + 3).map(|n| start + n * DAY).collect(),
            None,
        ),
        (
            "a full page of days, then a 429",
            Daily,
            (0, MONDAY + DAY),
            vec![
                (day(MONDAY), days(0..page)),
                (day(MONDAY - page * DAY), None),
            ],
            (0..page).map(|n| oldest + n * DAY).collect(),
            Some(oldest),
        ),
        (
            "the first page's cap cuts Wednesday and the second holds it whole",
            ThirtyMinute,
            (monday, monday + 5 * DAY),
            vec![
                (
                    "2026-12-18".into(),
                    minutes(&["2026-12-18 09:30:00", "2026-12-16 15:30:00"]),
                ),
                (
                    "2026-12-16".into(),
                    minutes(&[
                        "2026-12-16 15:30:00",
                        "2026-12-16 09:30:00",
                        "2026-12-14 09:30:00",
                    ]),
                ),
            ],
            ats(&[
                "2026-12-14T14:30:00Z",
                "2026-12-16T14:30:00Z",
                "2026-12-16T20:30:00Z",
                "2026-12-18T14:30:00Z",
            ]),
            None,
        ),
        (
            "pages of one day each, until one is empty",
            ThirtyMinute,
            (monday, monday + 5 * DAY),
            vec![
                ("2026-12-18".into(), minutes(&["2026-12-18 09:30:00"])),
                (
                    "2026-12-17".into(),
                    minutes(&["2026-12-17 10:00:00", "2026-12-17 09:30:00"]),
                ),
                ("2026-12-16".into(), minutes(&[])),
            ],
            ats(&[
                "2026-12-17T14:30:00Z",
                "2026-12-17T15:00:00Z",
                "2026-12-18T14:30:00Z",
            ]),
            None,
        ),
        (
            "a 429 where the first page's cap cuts Wednesday",
            ThirtyMinute,
            (at("2026-12-14T14:30:00Z"), friday + 1),
            vec![
                (
                    "2026-12-18".into(),
                    minutes(&["2026-12-18 09:30:00", "2026-12-16 15:30:00"]),
                ),
                ("2026-12-16".into(), None),
            ],
            vec![friday],
            Some(at("2026-12-17T05:00:00Z")), // New York's midnight
        ),
    ] {
        let server = MockServer::start().await;
        for (last, rows) in &pages {
            let answer = match rows {
                Some(rows) => ResponseTemplate::new(200).set_body_json(rows),
                None => text(429, ""),
            };
            Mock::given(query_param("to", last.as_str()))
                .respond_with(answer)
                .expect(1)
                .mount(&server)
                .await;
        }
        let got = client(&server)
            .get_bars(&it("equity:ZZZ"), timeframe, from, to)
            .await;
        let (route, first) = match timeframe {
            Daily => ("historical-price-eod/full", day(from)),
            _ => ("historical-chart/30min", "2026-12-14".to_string()),
        };
        let asks: Vec<String> = (pages.iter())
            .map(|(last, _)| format!("/stable/{route}?symbol=ZZZ&from={first}&to={last}"))
            .collect();
        assert_eq!(asked(&server).await, asks, "{case}");
        let (bars, held) = match got {
            Ok(bars) => (bars, None),
            Err(BrokerageError::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            }) => (bars, Some((retry_after_ms, from))),
            Err(e) => panic!("{case}: {e:?}"),
        };
        assert_eq!(held, whole_from.map(|from| (60_000, from)), "{case}");
        let got: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        assert_eq!(got, times, "{case}");
    }
}

/// Raw and dividend-adjusted rows name their prices `adj…`.
fn adjusted(volume: f64) -> Value {
    json!([{"symbol": "ZZZ", "date": "2026-12-21", "adjOpen": 10.0, "adjHigh": 12.0,
            "adjLow": 9.0, "adjClose": 11.0, "volume": volume}])
}

#[tokio::test]
async fn each_size_and_basis_asks_its_own_route_and_a_plain_split_none() {
    use Adjustment as A;
    use Timeframe as T;
    let server = MockServer::start().await;
    for (route, body) in [
        ("full", json!([full(0)])),
        ("non-split-adjusted", adjusted(999.6)),
        ("dividend-adjusted", adjusted(1000.0)),
    ] {
        Mock::given(path(format!("/stable/historical-price-eod/{route}")))
            .and(query_param("symbol", "ZZZ"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let c = client(&server);
    let read = |item, timeframe, basis| {
        c.get_bars_adjusted(&it(item), timeframe, MONDAY, MONDAY + DAY, basis)
    };
    // `full` states a `vwap` and raw a fraction of a share: neither is a bar's.
    let day = [full_bar(MONDAY)];
    let none = &day[..0];
    for (item, timeframe, basis, want) in [
        ("equity:ZZZ", T::Daily, A::SplitSpinoff, &day[..]),
        ("equity:ZZZ", T::Daily, A::Raw, &day[..]),
        ("equity:ZZZ", T::Daily, A::SplitDividendSpinoff, &day[..]),
        ("equity:ZZZ", T::OneMinute, A::SplitSpinoff, none),
        ("equity:ZZZ", T::FiveMinute, A::Raw, none),
        ("index:$SPX", T::ThirtyMinute, A::Raw, none),
        ("index:$SPX", T::Daily, A::Split, none),
        ("crypto:BTC/USD", T::Daily, A::Raw, none),
        ("forex:EUR/USD", T::Daily, A::SplitDividendSpinoff, none),
    ] {
        let bars = read(item, timeframe, basis).await.unwrap();
        assert_eq!(bars, want, "{item} {timeframe} {basis:?}");
    }
    assert!(matches!(
        read("equity:ZZZ", T::Daily, A::Split).await,
        Err(BrokerageError::Unsupported(_))
    ));
    let on = "from=2026-12-21&to=2026-12-21";
    assert_eq!(
        asked(&server).await,
        [
            format!("/stable/historical-price-eod/full?symbol=ZZZ&{on}"),
            format!("/stable/historical-price-eod/non-split-adjusted?symbol=ZZZ&{on}"),
            format!("/stable/historical-price-eod/dividend-adjusted?symbol=ZZZ&{on}"),
            format!("/stable/historical-chart/1min?symbol=ZZZ&{on}"),
            format!("/stable/historical-chart/5min?symbol=ZZZ&{on}&nonadjusted=true"),
            format!("/stable/historical-chart/30min?symbol=%5EGSPC&{on}"),
            format!("/stable/historical-price-eod/full?symbol=%5EGSPC&{on}"),
            format!("/stable/historical-price-eod/full?symbol=BTCUSD&{on}"),
            format!("/stable/historical-price-eod/full?symbol=EURUSD&{on}"),
        ]
    );
}

#[tokio::test]
async fn a_span_asks_its_own_days_and_keeps_the_page_as_sent_and_bars_not_served_go_unsent() {
    use Adjustment as A;
    use Timeframe as T;
    let server = MockServer::start().await;
    let body = json!((0..4).map(full).collect::<Vec<_>>()).to_string();
    Mock::given(path("/stable/historical-price-eod/full"))
        .respond_with(text(200, &body))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let c = client(&server);
    for (item, timeframe, basis, session) in [
        ("option:SPY261218C00100000", T::Daily, A::Raw, "regular"),
        ("equity:ZZZ", T::Daily, A::Raw, "extended"),
        ("equity:ZZZ", T::OneMinute, A::Raw, "extended"),
        ("equity:ZZZ", T::OneMinute, A::Split, "regular"),
        (
            "equity:ZZZ",
            T::OneMinute,
            A::SplitDividendSpinoff,
            "regular",
        ),
        ("equity:ZZZ", T::OneHour, A::Raw, "regular"),
        ("index:$SPX", T::OneHour, A::Raw, "regular"),
        ("equity:ZZZ", T::FourHour, A::Raw, "regular"),
        ("crypto:BTC/USD", T::OneMinute, A::Raw, "regular"),
        ("forex:EUR/USD", T::ThirtyMinute, A::Raw, "regular"),
    ] {
        let session = EquitySession::of_wire(session).unwrap();
        let got = c
            .get_bars_session_raw(
                &it(item),
                timeframe,
                MONDAY,
                MONDAY + 2 * DAY,
                basis,
                session,
            )
            .expect("offered")
            .await;
        assert!(
            matches!(got, Err(BrokerageError::Unsupported(_))),
            "{item} {timeframe} {basis:?} {session:?}: {got:?}"
        );
    }
    assert_eq!(sent(&server).await, 0);

    // A span of no regular minute asks nothing.
    let (item, saturday) = (it("equity:ZZZ"), MONDAY - 2 * DAY);
    for (to, requests) in [(MONDAY + 3_600, 0), (MONDAY + DAY, 1)] {
        let bars = c.get_bars(&item, T::OneMinute, saturday, to).await.unwrap();
        assert_eq!(bars, []);
        assert_eq!(sent(&server).await, requests, "to {to}");
    }

    // A second past Friday's midnight up to Monday's own: Saturday and Sunday.
    let (from, to) = (MONDAY - 3 * DAY + 1, MONDAY);
    let bars = c.get_bars(&item, T::Daily, from, to).await.unwrap();
    let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [MONDAY - 2 * DAY, MONDAY - DAY]);
    assert_eq!(
        asked(&server).await[1..],
        ["/stable/historical-price-eod/full?symbol=ZZZ&from=2026-12-19&to=2026-12-20"]
    );

    let span = (MONDAY, MONDAY + DAY);
    let raw = c.bars_raw(&item, T::Daily, span, A::SplitSpinoff).await;
    let raw = raw.unwrap();
    assert_eq!(raw.format, BARS_FORMAT);
    assert_eq!(raw.pages, [Bytes::from(body)]);
    assert_eq!(
        raw.request,
        [json!({"method": "GET",
                "url": format!("{}/stable/historical-price-eod/full", server.uri()),
                "params": {"symbol": "ZZZ", "from": "2026-12-21", "to": "2026-12-21"}})],
        "it holds no key"
    );
}

#[test]
fn pages_parse_to_their_classes_bars_at_a_days_midnight_or_a_regular_minute_of_new_yorks_clock() {
    let parse = |format, body: String| {
        let (item, span) = (it("equity:ZZZ"), (0, MONDAY + DAY));
        parse_bars(format, &[body.into()], &item, Timeframe::Daily, span)
    };
    let body = format!("{}{}", json!([full(0)]), json!([full(1)]));
    assert_eq!(
        parse(BARS_FORMAT, body).unwrap(),
        [full_bar(MONDAY - DAY), full_bar(MONDAY)],
        "two pages back to back"
    );
    assert!(parse("yahoo.bars.v1", "[]".into()).is_err());
    assert!(parse(BARS_FORMAT, r#"[{"date": "2026-12-21"}]"#.into()).is_err());
    assert!(parse(BARS_FORMAT, r#"{"Error Message": "no"}"#.into()).is_err());

    // An index and a pair carry no volume, and a coin its fraction.
    for (item, volume) in [
        ("index:$SPX", "0"),
        ("forex:EUR/USD", "0"),
        ("crypto:BTC/USD", "1000.25"),
        ("equity:ZZZ", "1000"),
    ] {
        let bars = parsed(item, Timeframe::Daily, &[minute("2026-12-21")]);
        assert_eq!(bars[0].volume, volume.parse().unwrap(), "{item}");
    }
    let bars = parsed(
        "index:$SPX",
        Timeframe::OneMinute,
        &[minute("2026-12-21 09:30:00")],
    );
    assert_eq!(bars[0].volume, 0.into());

    let rows = [
        "2026-12-24 13:00:00", // the half day's close
        "2026-12-24 12:59:00",
        "2026-12-21 19:00:00", // a UTC midnight
        "2026-12-21 16:10:00",
        "2026-12-21 16:09:00", // an index's last minute
        "2026-12-21 16:00:00",
        "2026-12-21 15:59:00",
        "2026-12-21 09:30:00",
        "2026-12-21 09:29:00",
        "2026-07-06 09:30:00",
    ]
    .map(minute);
    for (item, late) in [
        ("equity:ZZZ", &[][..]),
        (
            "index:$SPX",
            &["2026-12-21T21:00:00Z", "2026-12-21T21:09:00Z"],
        ),
    ] {
        let bars = parsed(item, Timeframe::OneMinute, &rows);
        let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
        let mut want = vec![
            "2026-07-06T13:30:00Z",
            "2026-12-21T14:30:00Z",
            "2026-12-21T20:59:00Z",
        ];
        want.extend(late);
        want.push("2026-12-24T17:59:00Z");
        let want: Vec<i64> = want.into_iter().map(at).collect();
        assert_eq!(times, want, "{item}");
    }
}

/// An intraday row stamped `date`, its volume a fraction as a coin's is.
fn minute(date: &str) -> Value {
    json!({"date": date, "open": 10.0, "low": 9.0, "high": 12.0, "close": 11.0,
           "volume": 1000.25})
}

fn at(utc: &str) -> i64 {
    utc.parse::<jiff::Timestamp>().unwrap().as_second()
}

/// `rows` as one kept page of `item`, parsed over all time.
fn parsed(item: &str, timeframe: Timeframe, rows: &[Value]) -> Vec<OHLCV> {
    let page = Bytes::from(Value::from(rows).to_string());
    parse_bars(BARS_FORMAT, &[page], &it(item), timeframe, (0, i64::MAX)).unwrap()
}

/// The path and query of each request `server` got.
async fn asked(server: &MockServer) -> Vec<String> {
    (server.received_requests().await.unwrap().iter())
        .map(|r| format!("{}?{}", r.url.path(), r.url.query().unwrap_or_default()))
        .collect()
}

/// The hub reads a plan's refusal as the class's every bar, so minutes and the
/// other bases pass on alone.
#[tokio::test]
async fn a_bars_refusal_keeps_its_route_and_the_daily_routes_alone_is_the_plans() {
    let (server, c) = answering(text(402, RESTRICTED_BODY)).await;
    let read = |timeframe, basis| {
        c.get_bars_adjusted(&it("equity:ZZZ"), timeframe, MONDAY, MONDAY + DAY, basis)
    };
    for _ in 0..2 {
        for (timeframe, basis) in [
            (Timeframe::OneMinute, Adjustment::SplitSpinoff),
            (Timeframe::Daily, Adjustment::Raw),
        ] {
            let got = read(timeframe, basis).await;
            assert!(
                matches!(&got, Err(BrokerageError::Unsupported(why)) if why.contains(RESTRICTED_BODY)),
                "{timeframe}: {got:?}"
            );
        }
    }
    assert_eq!(sent(&server).await, 2, "each route is asked once");
    let days = read(Timeframe::Daily, Adjustment::SplitSpinoff).await;
    assert!(
        matches!(days, Err(BrokerageError::Refused { status: 402, .. })),
        "{days:?}"
    );

    // Each as the hub routes it.
    let (fmp, item) = (Fmp::default(), it("equity:ZZZ"));
    let routed = |e: FmpError| fmp.error(&item, e.into());
    assert!(matches!(
        routed(FmpError::PlanRefused("x".into())),
        VendorError::PlanRefused(_)
    ));
    assert!(matches!(
        routed(FmpError::NoSource("x".into())),
        VendorError::NoSource(_)
    ));
    assert!(matches!(
        routed(FmpError::RateLimited { retry_after_s: 60 }),
        VendorError::RateLimited {
            retry_after_ms: 60_000
        }
    ));
    assert!(matches!(
        routed(FmpError::Refused("x".into())),
        VendorError::Vendor(_)
    ));
}
