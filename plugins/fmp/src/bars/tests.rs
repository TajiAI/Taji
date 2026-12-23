use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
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

#[tokio::test]
async fn a_full_page_is_followed_by_one_ending_the_day_before_its_oldest() {
    let server = MockServer::start().await;
    let page = PAGE as i64;
    let start = MONDAY - (page + 2) * DAY;
    for (to, rows) in [
        (0, (0..page).map(full).collect::<Vec<_>>()),
        (page, (page..page + 3).map(full).collect()),
    ] {
        Mock::given(path("/stable/historical-price-eod/full"))
            .and(query_param("symbol", "ZZZ"))
            .and(query_param("from", day(start)))
            .and(query_param("to", day(MONDAY - to * DAY)))
            .respond_with(ResponseTemplate::new(200).set_body_json(rows))
            .expect(1)
            .mount(&server)
            .await;
    }
    let bars = client(&server)
        .get_bars(&it("equity:ZZZ"), Timeframe::Daily, start, MONDAY + DAY)
        .await
        .unwrap();
    let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
    let want: Vec<i64> = (0..page + 3).map(|n| start + n * DAY).collect();
    assert_eq!(times, want);
}

#[tokio::test]
async fn a_later_page_rate_limited_answers_the_part_that_landed() {
    let server = MockServer::start().await;
    let page = PAGE as i64;
    let rows: Vec<Value> = (0..page).map(full).collect();
    Mock::given(query_param("to", "2026-12-21"))
        .respond_with(ResponseTemplate::new(200).set_body_json(rows))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(text(429, ""))
        .mount(&server)
        .await;
    let got = client(&server)
        .bars_raw(
            &it("equity:ZZZ"),
            Timeframe::Daily,
            (0, MONDAY + DAY),
            Adjustment::SplitSpinoff,
        )
        .await;
    let Err(BrokerageError::RateLimitedPart {
        retry_after_ms,
        bars,
        from,
    }) = got
    else {
        panic!("{got:?}")
    };
    assert_eq!(retry_after_ms, 60_000);
    assert_eq!(from, MONDAY - (page - 1) * DAY);
    assert_eq!((bars.len(), bars[0].time), (PAGE, from));
}

/// Raw and dividend-adjusted rows name their prices `adj…`.
fn adjusted(volume: f64) -> Value {
    json!([{"symbol": "ZZZ", "date": "2026-12-21", "adjOpen": 10.0, "adjHigh": 12.0,
            "adjLow": 9.0, "adjClose": 11.0, "volume": volume}])
}

#[tokio::test]
async fn each_basis_asks_its_own_route_and_a_plain_split_none() {
    let server = MockServer::start().await;
    for (route, body) in [
        ("full", json!([full(0)])),
        ("non-split-adjusted", adjusted(999.6)),
        ("dividend-adjusted", adjusted(1000.0)),
    ] {
        Mock::given(path(format!("/stable/historical-price-eod/{route}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    let c = client(&server);
    let read = |basis| {
        c.get_bars_adjusted(
            &it("equity:ZZZ"),
            Timeframe::Daily,
            MONDAY,
            MONDAY + DAY,
            basis,
        )
    };
    for basis in [
        Adjustment::SplitSpinoff,
        Adjustment::Raw,
        Adjustment::SplitDividendSpinoff,
    ] {
        // `full` states a `vwap` and raw a fraction of a share: neither is a bar's.
        assert_eq!(read(basis).await.unwrap(), [full_bar(MONDAY)], "{basis:?}");
    }
    assert!(matches!(
        read(Adjustment::Split).await,
        Err(BrokerageError::Unsupported(_))
    ));
    assert_eq!(sent(&server).await, 3);
}

#[tokio::test]
async fn the_ask_is_half_open_on_utc_midnights() {
    let (server, c) =
        answering(ResponseTemplate::new(200).set_body_json((0..4).map(full).collect::<Vec<_>>()))
            .await;
    // A second past Friday's midnight up to Monday's own: Saturday and Sunday.
    let (from, to) = (MONDAY - 3 * DAY + 1, MONDAY);
    let bars = c
        .get_bars(&it("equity:ZZZ"), Timeframe::Daily, from, to)
        .await
        .unwrap();
    let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [MONDAY - 2 * DAY, MONDAY - DAY]);
    let asked = &server.received_requests().await.unwrap()[0];
    assert_eq!(
        asked.url.query(),
        Some("symbol=ZZZ&from=2026-12-19&to=2026-12-20")
    );
}

#[tokio::test]
async fn bars_it_does_not_serve_are_refused_unsent() {
    use Adjustment as A;
    use Timeframe as T;
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(json!([]))).await;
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
}

#[tokio::test]
async fn the_raw_answer_is_the_page_as_sent_and_its_request_holds_no_key() {
    let body = json!([full(0)]).to_string();
    let (server, c) = answering(text(200, &body)).await;
    let raw = c
        .bars_raw(
            &it("equity:ZZZ"),
            Timeframe::Daily,
            (MONDAY, MONDAY + DAY),
            Adjustment::SplitSpinoff,
        )
        .await
        .unwrap();
    assert_eq!(raw.format, BARS_FORMAT);
    assert_eq!(raw.pages, [Bytes::from(body)]);
    assert_eq!(
        raw.request,
        [json!({"method": "GET",
                "url": format!("{}/stable/historical-price-eod/full", server.uri()),
                "params": {"symbol": "ZZZ", "from": "2026-12-21", "to": "2026-12-21"}})]
    );
}

#[test]
fn a_body_of_pages_back_to_back_parses_and_what_is_no_bar_does_not() {
    let parse = |format, body: String| {
        let (item, span) = (it("equity:ZZZ"), (0, MONDAY + DAY));
        parse_bars(format, &[body.into()], &item, Timeframe::Daily, span)
    };
    let body = format!("{}{}", json!([full(0)]), json!([full(1)]));
    assert_eq!(
        parse(BARS_FORMAT, body).unwrap(),
        [full_bar(MONDAY - DAY), full_bar(MONDAY)]
    );
    assert!(parse("yahoo.bars.v1", "[]".into()).is_err());
    assert!(parse(BARS_FORMAT, r#"[{"date": "2026-12-21"}]"#.into()).is_err());
    assert!(parse(BARS_FORMAT, r#"{"Error Message": "no"}"#.into()).is_err());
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

#[test]
fn an_index_and_a_pair_carry_no_volume_and_a_coin_its_fraction() {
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
}

#[test]
fn a_minute_is_new_yorks_clock_in_winter_and_in_summer() {
    for (stamp, utc) in [
        ("2026-12-21 09:30:00", "2026-12-21T14:30:00Z"),
        ("2026-07-06 09:30:00", "2026-07-06T13:30:00Z"),
    ] {
        let bars = parsed("equity:ZZZ", Timeframe::OneMinute, &[minute(stamp)]);
        assert_eq!(bars[0].time, at(utc), "{stamp}");
    }
}

#[test]
fn a_minute_outside_the_regular_session_is_dropped() {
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
        let mut want = vec!["2026-12-21T14:30:00Z", "2026-12-21T20:59:00Z"];
        want.extend(late);
        want.push("2026-12-24T17:59:00Z");
        let want: Vec<i64> = want.into_iter().map(at).collect();
        assert_eq!(times, want, "{item}");
    }
}

/// The path and query of each request `server` got.
async fn asked(server: &MockServer) -> Vec<String> {
    (server.received_requests().await.unwrap().iter())
        .map(|r| format!("{}?{}", r.url.path(), r.url.query().unwrap_or_default()))
        .collect()
}

#[tokio::test]
async fn each_intraday_size_and_basis_is_asked_as_fmp_names_it() {
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(json!([]))).await;
    use Adjustment as A;
    use Timeframe as T;
    for (item, timeframe, basis) in [
        ("equity:ZZZ", T::OneMinute, A::SplitSpinoff),
        ("equity:ZZZ", T::FiveMinute, A::Raw),
        ("equity:ZZZ", T::FifteenMinute, A::SplitSpinoff),
        ("index:$SPX", T::ThirtyMinute, A::Raw),
        ("index:$SPX", T::Daily, A::Split),
        ("crypto:BTC/USD", T::Daily, A::Raw),
        ("forex:EUR/USD", T::Daily, A::SplitDividendSpinoff),
    ] {
        c.get_bars_adjusted(&it(item), timeframe, MONDAY, MONDAY + DAY, basis)
            .await
            .unwrap();
    }
    let on = "from=2026-12-21&to=2026-12-21";
    assert_eq!(
        asked(&server).await,
        [
            format!("/stable/historical-chart/1min?symbol=ZZZ&{on}"),
            format!("/stable/historical-chart/5min?symbol=ZZZ&{on}&nonadjusted=true"),
            format!("/stable/historical-chart/15min?symbol=ZZZ&{on}"),
            format!("/stable/historical-chart/30min?symbol=%5EGSPC&{on}"),
            format!("/stable/historical-price-eod/full?symbol=%5EGSPC&{on}"),
            format!("/stable/historical-price-eod/full?symbol=BTCUSD&{on}"),
            format!("/stable/historical-price-eod/full?symbol=EURUSD&{on}"),
        ]
    );
}

/// A server of one intraday page per last day asked.
async fn paged(pages: &[(&str, &[&str])]) -> (MockServer, Client) {
    let server = MockServer::start().await;
    for (to, stamps) in pages {
        let rows: Vec<Value> = stamps.iter().map(|stamp| minute(stamp)).collect();
        Mock::given(query_param("to", *to))
            .respond_with(ResponseTemplate::new(200).set_body_json(rows))
            .mount(&server)
            .await;
    }
    let c = client(&server);
    (server, c)
}

/// The last day of each request, and the bars, of `equity:ZZZ`'s 30m over the
/// week of Monday the 14th from its midnight UTC.
async fn week(server: &MockServer, c: &Client) -> (Vec<String>, Vec<i64>) {
    let from = at("2026-12-14T00:00:00Z");
    let bars = c
        .get_bars(
            &it("equity:ZZZ"),
            Timeframe::ThirtyMinute,
            from,
            from + 5 * DAY,
        )
        .await
        .unwrap();
    let to = (asked(server).await.iter())
        .map(|url| url.split_once("&to=").unwrap().1.to_string())
        .collect();
    (to, bars.iter().map(|bar| bar.time).collect())
}

#[tokio::test]
async fn an_intraday_page_short_of_from_is_followed_by_one_ending_on_its_oldest_day() {
    // The first page's cap cuts Wednesday; the second holds it whole.
    let (server, c) = paged(&[
        (
            "2026-12-18",
            &["2026-12-18 09:30:00", "2026-12-16 15:30:00"],
        ),
        (
            "2026-12-16",
            &[
                "2026-12-16 15:30:00",
                "2026-12-16 09:30:00",
                "2026-12-14 09:30:00",
            ],
        ),
    ])
    .await;
    let (to, times) = week(&server, &c).await;
    assert_eq!(to, ["2026-12-18", "2026-12-16"]);
    let want = [
        "2026-12-14T14:30:00Z",
        "2026-12-16T14:30:00Z",
        "2026-12-16T20:30:00Z",
        "2026-12-18T14:30:00Z",
    ]
    .map(at);
    assert_eq!(times, want);
}

#[tokio::test]
async fn an_intraday_page_of_one_day_is_followed_by_one_ending_the_day_before_until_one_is_empty() {
    let (server, c) = paged(&[
        ("2026-12-18", &["2026-12-18 09:30:00"]),
        (
            "2026-12-17",
            &["2026-12-17 10:00:00", "2026-12-17 09:30:00"],
        ),
        ("2026-12-16", &[]),
    ])
    .await;
    let (to, times) = week(&server, &c).await;
    assert_eq!(to, ["2026-12-18", "2026-12-17", "2026-12-16"]);
    assert_eq!(times.len(), 3);
}

#[tokio::test]
async fn a_later_intraday_page_rate_limited_answers_the_days_it_holds_whole() {
    let server = MockServer::start().await;
    let rows = ["2026-12-18 09:30:00", "2026-12-16 15:30:00"].map(minute);
    Mock::given(query_param("to", "2026-12-18"))
        .respond_with(ResponseTemplate::new(200).set_body_json(rows))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(text(429, ""))
        .mount(&server)
        .await;
    let (from, item) = (at("2026-12-14T14:30:00Z"), it("equity:ZZZ"));
    let got = client(&server)
        .get_bars(&item, Timeframe::ThirtyMinute, from, from + 4 * DAY + 1)
        .await;
    let Err(BrokerageError::RateLimitedPart { bars, from, .. }) = got else {
        panic!("{got:?}")
    };
    assert_eq!(from, at("2026-12-17T05:00:00Z"), "New York's midnight");
    let times: Vec<i64> = bars.iter().map(|bar| bar.time).collect();
    assert_eq!(times, [at("2026-12-18T14:30:00Z")]);
}

/// The hub reads a plan's refusal as the class's every bar, so minutes and the
/// other bases pass on alone.
#[tokio::test]
async fn a_gated_route_but_the_daily_one_passes_its_own_ask_on() {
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
}

#[tokio::test]
async fn a_span_with_no_regular_minute_asks_nothing() {
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(json!([]))).await;
    let saturday = MONDAY - 2 * DAY;
    let bars = c
        .get_bars(
            &it("equity:ZZZ"),
            Timeframe::OneMinute,
            saturday,
            MONDAY + 3_600,
        )
        .await
        .unwrap();
    assert_eq!(bars, []);
    assert_eq!(sent(&server).await, 0);
}
