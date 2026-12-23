use serde_json::json;
use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::egress::Egress;
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::{Get, Policy};
use taji_trading::hub::{Hub, fake};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::live::tests::{asked, listen, queued};
use crate::tests::{MONDAY, admitted, answering, client, sent, text};

/// 2026-12-21 14:30Z, a Monday's open.
const OPEN: i64 = 1_797_863_400;

/// Receipt, in ns.
const NOW: i64 = (OPEN + 3_600) * 1_000_000_000;

fn it(text: &str) -> Subject {
    text.parse().expect("an item")
}

fn row(symbol: &str, timestamp: i64) -> Value {
    json!({"symbol": symbol, "name": "Zed Corp", "price": 11.0, "changePercentage": 10.0,
           "change": 1.0, "volume": 1000, "dayLow": 9.0, "dayHigh": 12.0, "yearHigh": 20.0,
           "yearLow": 5.0, "marketCap": null, "priceAvg50": 10.0, "priceAvg200": 9.5,
           "exchange": "NYSE", "open": 10.0, "previousClose": 10.0, "timestamp": timestamp})
}

#[test]
fn the_manifest_parses_and_names_the_source() {
    let manifest = taji_plugin::Plugin::manifest(&crate::Plugin);
    assert_eq!(manifest.id, crate::ID);
}

/// FMP counts requests against a key it knows and answers any other a 401, so
/// a spent key is a good one.
#[tokio::test]
async fn a_key_out_of_requests_links_and_an_unknown_one_does_not() {
    let refused = json!({"Error Message": "Invalid API KEY."});
    for (answer, key, verdict) in [
        (
            text(200, "[]"),
            "CHECKED0000000000000000000000000",
            KeyVerdict::Accepted,
        ),
        (
            text(429, r#"{"Error Message": "Limit Reach ."}"#),
            "SPENT000000000000000000000000000",
            KeyVerdict::Accepted,
        ),
        (
            ResponseTemplate::new(401).set_body_json(refused),
            "UNKNOWN0000000000000000000000000",
            KeyVerdict::Refused("Invalid API KEY.".into()),
        ),
    ] {
        let (server, _) = answering(answer).await;
        let login = admitted(&Egress::new(), key);
        let checked = Fmp::at(&server.uri()).check(&login).await;
        assert_eq!(checked.expect("a verdict").0, verdict, "{key}");
    }
}

#[test]
fn a_quote_is_the_last_price_and_the_stated_day_with_no_book() {
    let pair = quote_pair(("ZZZ", EQUITY), &row("ZZZ", OPEN + 60), NOW);
    let (quote, trade) = pair;
    let (quote, trade) = (quote.expect("the day"), trade.expect("the print"));
    assert_eq!((quote.bid_price, quote.ask_price), (None, None));
    assert_eq!(quote.volume, Some(1000.into()));
    let day = quote.day.expect("stated");
    assert_eq!(
        [day.prev_close, day.change, day.change_pct],
        [Some(10.into()), Some(1.into()), Some(10.into())]
    );
    assert_eq!(trade.price, 11.into());
    assert_eq!(trade.ts_event, Some((OPEN + 60) * 1_000_000_000));
    assert_eq!((quote.delayed, trade.delayed), (None, None));
}

#[tokio::test]
async fn an_index_a_coin_and_a_pair_are_quoted_as_their_class_a_coin_alone_with_volume() {
    for (item, class, fmp, volume) in [
        ("index:$SPX", INDEX, "^GSPC", None),
        ("crypto:BTC/USD", CRYPTO, "BTCUSD", Some(1000.into())),
        ("forex:EUR/USD", FOREX, "EURUSD", None),
    ] {
        let answer = json!([row(fmp, OPEN + 60)]);
        let (server, c) = answering(ResponseTemplate::new(200).set_body_json(answer)).await;
        let item = it(item);
        let pair = quote(&c, &item, NOW).await.unwrap();
        let listed = quotes(&c, class, std::slice::from_ref(&item), NOW).await;
        assert_eq!(listed.unwrap()[0].0, item);
        for request in server.received_requests().await.unwrap() {
            let symbol = request.url.query_pairs().next().unwrap().1.into_owned();
            assert_eq!(symbol, fmp);
        }
        let (quote, trade) = pair;
        let (quote, trade) = (quote.expect("the day"), trade.expect("the print"));
        assert_eq!(
            (quote.symbol.as_str(), quote.volume),
            (&*item.key(), volume)
        );
        assert_eq!((quote.class, trade.class), (class, class));
        assert_eq!(trade.price, 11.into());
    }
}

/// A stand-in's quote frame at 14:31Z, in ms.
fn quoted(symbol: &str) -> Value {
    json!({"s": symbol, "t": (OPEN + 60) * 1_000, "type": "Q",
           "bp": 10.5, "bs": 3, "ap": 10.75, "as": 4})
}

fn printed(symbol: &str) -> Value {
    json!({"s": symbol, "t": (OPEN + 61) * 1_000, "type": "T", "lp": 10.625, "ls": 5})
}

#[test]
fn a_socket_quote_is_a_book_and_a_socket_trade_a_print_and_a_quotes_last() {
    let of = ("ZZZ", EQUITY);
    let Some(TickEvent::Quote(quote)) = tick(of, DataProduct::Quotes, &quoted("ZZZ"), NOW) else {
        panic!("no quote");
    };
    assert_eq!(
        [
            quote.bid_price,
            quote.bid_size,
            quote.ask_price,
            quote.ask_size
        ],
        [px("10.5"), px("3"), px("10.75"), px("4")]
    );
    assert_eq!(quote.ts_event, Some((OPEN + 60) * 1_000_000_000));
    assert_eq!((quote.ts_init, quote.delayed), (NOW, None));
    for product in [DataProduct::Quotes, DataProduct::Trades] {
        let Some(TickEvent::Trade(trade)) = tick(of, product, &printed("ZZZ"), NOW) else {
            panic!("no trade");
        };
        assert_eq!((Some(trade.price), trade.size), (px("10.625"), px("5")));
        assert_eq!(trade.ts_event, Some((OPEN + 61) * 1_000_000_000));
        assert_eq!((trade.ts_init, trade.delayed), (NOW, None));
    }
    assert_eq!(tick(of, DataProduct::Trades, &quoted("ZZZ"), NOW), None);
}

fn px(text: &str) -> Option<Decimal> {
    text.parse().ok()
}

#[test]
fn a_zero_on_the_socket_is_not_stated() {
    let of = ("ZZZ", EQUITY);
    let mut frame = quoted("ZZZ");
    for key in ["bp", "bs"] {
        frame[key] = json!(0);
    }
    let Some(TickEvent::Quote(quote)) = tick(of, DataProduct::Quotes, &frame, NOW) else {
        panic!("no quote");
    };
    assert_eq!((quote.bid_price, quote.bid_size), (None, None));
    assert_eq!(quote.ask_price, px("10.75"));
    for key in ["ap", "as"] {
        frame[key] = json!(0);
    }
    assert_eq!(tick(of, DataProduct::Quotes, &frame, NOW), None);

    let mut frame = printed("ZZZ");
    frame["ls"] = json!(0);
    let Some(TickEvent::Trade(trade)) = tick(of, DataProduct::Trades, &frame, NOW) else {
        panic!("no trade");
    };
    assert_eq!(trade.size, None);
    frame["lp"] = json!(0);
    assert_eq!(tick(of, DataProduct::Trades, &frame, NOW), None);
}

#[test]
fn a_socket_instants_unit_is_its_size() {
    let ns = OPEN * 1_000_000_000;
    for t in [OPEN, OPEN * 1_000, OPEN * 1_000_000, ns] {
        assert_eq!(instant(&json!(t)), Some(ns), "{t}");
    }
    for t in [
        json!(null),
        json!(0),
        json!(-OPEN),
        json!(OPEN * 10),
        json!(9_999_999_999_i64),
        json!(u64::MAX),
    ] {
        assert_eq!(instant(&t), None, "{t}");
    }
}

/// A quote now and a live one fill between them what the facts declare.
#[test]
fn a_quote_and_a_trade_fill_what_facts_declares() {
    for (class, streams) in [
        (EQUITY, true),
        (INDEX, false),
        (CRYPTO, true),
        (FOREX, true),
    ] {
        let of = ("ZZZ", class);
        let mut quotes = quote_pair(of, &row("ZZZ", OPEN + 60), NOW).filled();
        let mut trades = Vec::new();
        if streams {
            for frame in [quoted("ZZZ"), printed("ZZZ")] {
                match tick(of, DataProduct::Quotes, &frame, NOW) {
                    Some(TickEvent::Quote(quote)) => quotes.extend(quote.filled()),
                    Some(TickEvent::Trade(trade)) => trades.extend(trade.filled()),
                    other => panic!("{other:?}"),
                }
            }
        }
        assert_fills(&FACTS, class, DataProduct::Quotes, quotes);
        assert_fills(&FACTS, class, DataProduct::Trades, trades);
    }
}

fn hold(product: DataProduct, item: &str) -> TickAsk {
    let asked = it(item);
    TickAsk {
        class: asked.class().expect("a class"),
        product,
        asked,
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    }
}

fn no_source_hub() -> (impl Sized, Arc<Hub>) {
    let (tmp, store) = fake::store();
    let runtime = tokio::runtime::Handle::current();
    (tmp, Hub::sourced(Vec::new(), Vec::new(), runtime, store))
}

/// A coin's and a stock's holds, each on its own socket under FMP's spelling,
/// heard as Taji's; the plan's refusal of one leaves the other.
#[tokio::test(start_paused = true)]
async fn a_hold_streams_off_its_classes_socket_until_the_plan_refuses_it() {
    let (_tmp, hub) = no_source_hub();
    let cx = fake::cx(&hub, provider());
    let ((stocks, stock_dials), (coins, coin_dials)) = (queued(), queued());
    let (stock, mut coin) = (listen(&stock_dials), listen(&coin_dials));
    let fmp = Fmp::default();
    *fmp.streams.lock().unwrap() = vec![(EQUITY, Arc::new(stocks)), (CRYPTO, Arc::new(coins))];

    let (tx, mut quotes) = taji_plugin::vendor::tick_channel(8);
    let ask = hold(DataProduct::Quotes, "crypto:BTC/USD");
    fmp.open_ticks(&cx, &ask, tx).expect("opened");
    let (tx, mut trades) = taji_plugin::vendor::tick_channel(8);
    let ask = hold(DataProduct::Trades, "equity:ZZ.B");
    fmp.open_ticks(&cx, &ask, tx).expect("opened");

    coin.answer(200, "Welcome");
    assert_eq!(coin.hears().await, asked("subscribe", &["btcusd"]));
    stock.answer(401, "Unauthorized");
    let refused = trades.recv().await.expect("an end");
    assert_eq!(refused, TickEvent::PlanRefused(live::NOT_STREAMED.into()));

    coin.say(quoted("BTCUSD"));
    coin.say(printed("btcusd"));
    let Ok(TickEvent::Quote(quote)) = quotes.recv().await else {
        panic!("no quote");
    };
    assert_eq!((&*quote.symbol, quote.class), ("BTC/USD", CRYPTO));
    assert!(matches!(quotes.recv().await, Ok(TickEvent::Trade(t)) if t.symbol == "BTC/USD"));
    drop(coin);
    assert_eq!(
        quotes.recv().await.expect("told"),
        TickEvent::Shut(live::RECONNECTING.into())
    );
}

#[tokio::test]
async fn what_fmp_does_not_stream_is_no_source() {
    let (_tmp, hub) = no_source_hub();
    let cx = fake::cx(&hub, provider());
    let fmp = Fmp::default();
    let open = |product, item: &str| {
        let (tx, _rx) = taji_plugin::vendor::tick_channel(8);
        fmp.open_ticks(&cx, &hold(product, item), tx)
    };
    for (product, item) in [
        (DataProduct::Quotes, "index:$SPX"),
        (DataProduct::Depth, "equity:ZZZ"),
    ] {
        let none = open(product, item);
        assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    }
    let unlinked = open(DataProduct::Quotes, "equity:ZZZ");
    assert!(
        matches!(unlinked, Err(VendorError::NoStoredCredentials)),
        "{unlinked:?}"
    );
}

#[tokio::test]
async fn a_new_logins_sockets_replace_the_old_ones_and_the_same_logins_stay() {
    let egress = Egress::new();
    // A loopback port nothing listens at.
    let fmp = Fmp::at("http://127.0.0.1:1");
    let stock = || fmp.streams.lock().unwrap()[0].1.clone();
    let login = admitted(&egress, "FIRST000000000000000000000000000");
    fmp.stream_on(Some(login.clone()));
    let first = stock();
    fmp.stream_on(Some(login));
    assert!(Arc::ptr_eq(&first, &stock()), "the same login's");

    let mut heard = first.subscribe("ZZZ");
    fmp.stream_on(Some(admitted(&egress, "SECOND00000000000000000000000000")));
    assert!(!Arc::ptr_eq(&first, &stock()), "the new login's");
    let end = loop {
        match heard.recv().await.expect("an end") {
            Heard::Shut(_) => {}
            end => break end,
        }
    };
    assert!(matches!(end, Heard::Lapsed(_)), "{end:?}");
    fmp.stream_on(None);
    assert!(fmp.streams.lock().unwrap().is_empty());
}

#[test]
fn a_bar_fills_what_facts_declares() {
    for (item, class) in [
        ("equity:ZZZ", EQUITY),
        ("index:$SPX", INDEX),
        ("crypto:BTC/USD", CRYPTO),
        ("forex:EUR/USD", FOREX),
    ] {
        for (timeframe, date) in [
            (Timeframe::Daily, "2026-12-21"),
            (Timeframe::OneMinute, "2026-12-21 09:30:00"),
        ] {
            let served = CAP.intervals_of(class).iter();
            if !served.map(|i| i.timeframe()).any(|t| t == timeframe) {
                continue;
            }
            let page = json!([{"symbol": "ZZZ", "date": date, "open": 10.0, "high": 12.0,
                               "low": 9.0, "close": 11.0, "volume": 1000, "vwap": 10.5}]);
            let pulled = Pulled {
                timeframe,
                session: EquitySession::Regular,
                span: (0, OPEN + 60),
                now: OPEN + 60,
            };
            let page = Bytes::from(page.to_string());
            let bars = bars(crate::BARS_FORMAT, &[page], &it(item), pulled).unwrap();
            assert_eq!(bars.len(), 1, "{item} {timeframe}");
            assert_fills(&FACTS, class, DataProduct::Bars, bars[0].filled());
        }
    }
}

/// Each class's tiers are what its client asks for, at their own size.
#[test]
fn a_coin_and_a_pair_are_daily_alone() {
    for class in [CRYPTO, FOREX] {
        assert_eq!(CAP.intervals_of(class), [Interval::Daily]);
    }
    for class in [EQUITY, INDEX] {
        assert_eq!(CAP.intervals_of(class).len(), 4);
        for tier in [Interval::FiveMinute, Interval::HalfHour] {
            assert!(CAP.native(class, EquitySession::Regular, tier));
        }
    }
}

#[tokio::test]
async fn one_symbol_asks_quote_and_two_ask_batch_quote() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/quote"))
        .and(query_param("symbol", "ZZZ"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([row("ZZZ", OPEN)])))
        .expect(1)
        .mount(&server)
        .await;
    let listed = json!([row("ZZ-B", OPEN), row("ELSE", OPEN)]);
    Mock::given(path("/stable/batch-quote"))
        .and(query_param("symbols", "ZZZ,ZZ-B"))
        .respond_with(ResponseTemplate::new(200).set_body_json(listed))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let (zzz, zzb) = (it("equity:ZZZ"), it("equity:ZZ.B"));

    let one = quotes(&c, EQUITY, std::slice::from_ref(&zzz), NOW)
        .await
        .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].0, zzz);

    let two = quotes(&c, EQUITY, &[zzz, zzb.clone()], NOW).await.unwrap();
    assert_eq!(two.len(), 1, "a symbol unanswered or unasked is left out");
    let (item, pair) = &two[0];
    let trade = pair.as_ref().unwrap().1.as_ref().unwrap();
    assert_eq!((item, trade.symbol.as_str()), (&zzb, "ZZ.B"));
}

const RESTRICTED: &str =
    "Restricted Endpoint: This endpoint is not available under your current subscription";

#[tokio::test]
async fn a_list_the_plan_lacks_is_no_source_and_never_a_fan_out() {
    let (server, c) = answering(ResponseTemplate::new(402).set_body_string(RESTRICTED)).await;
    let items = [it("equity:ZZZ"), it("equity:ZZ.B")];
    for _ in 0..2 {
        let got = quotes(&c, EQUITY, &items, NOW).await;
        assert!(
            matches!(&got, Err(VendorError::NoSource(why)) if why.contains(RESTRICTED)),
            "{got:?}"
        );
    }
    assert_eq!(sent(&server).await, 1);
    let one = quotes(&c, EQUITY, &items[..1], NOW).await;
    assert!(matches!(one, Err(VendorError::PlanRefused(_))), "{one:?}");
}

#[tokio::test]
async fn an_item_fmp_does_not_spell_is_no_source_unsent() {
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(json!([]))).await;
    let index = it("index:$PUT");
    let one = quote(&c, &index, NOW).await;
    assert!(matches!(one, Err(VendorError::NoSource(_))), "{one:?}");
    let list = quotes(&c, INDEX, &[index], NOW).await;
    assert!(matches!(list, Err(VendorError::NoSource(_))), "{list:?}");
    assert_eq!(sent(&server).await, 0);
}

#[test]
fn the_forming_day_is_the_opens_own() {
    let day = day_of(EQUITY, &row("ZZZ", OPEN + 60), OPEN).expect("today's");
    assert_eq!(day.as_of, OPEN + 60);
    assert_eq!(day.bar.time, OPEN - 52_200, "UTC midnight");
    assert_eq!(
        [
            day.bar.open,
            day.bar.high,
            day.bar.low,
            day.bar.close,
            day.bar.volume
        ],
        [10, 12, 9, 11, 1000].map(Into::into)
    );
    assert_eq!(day_of(EQUITY, &row("ZZZ", OPEN - 86_400), OPEN), None);
}

#[tokio::test]
async fn an_index_and_a_coin_form_a_day_and_a_pair_none_unsent() {
    let answer = json!([row("ANY", OPEN + 60)]);
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(answer)).await;
    for (item, volume) in [("index:$SPX", 0), ("crypto:BTC/USD", 1000)] {
        let day = forming_day(&c, &it(item), OPEN).await.unwrap();
        assert_eq!(day.expect("today's").bar.volume, volume.into(), "{item}");
    }
    let pair = forming_day(&c, &it("forex:EUR/USD"), OPEN).await.unwrap();
    assert_eq!(pair, None);
    assert_eq!(sent(&server).await, 2);
}

/// Each refusal of the bars client, as the hub routes it.
#[test]
fn a_bars_refusal_keeps_its_route() {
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

#[test]
fn its_key_reaches_fmps_hosts_alone() {
    assert_eq!(
        Fmp::default().hosts(),
        [
            "financialmodelingprep.com",
            "websockets.financialmodelingprep.com",
            "crypto.financialmodelingprep.com",
            "forex.financialmodelingprep.com",
        ]
    );
}

/// Asked of a hub, which keeps a span's rows by their `ts_utc` and drops one
/// without: a reader called alone cannot show it.
#[test]
fn a_span_of_each_dated_product_reaches_the_hubs_answer() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(MockServer::start());
    let story = json!([{"symbol": "ZZZ", "publishedDate": "2026-12-15 09:30:00", "title": "Zed",
        "url": "https://zed.example/1"}]);
    let report = json!([{"symbol": "ZZZ", "date": "2026-12-15", "epsActual": 1.25}]);
    let paid = json!([{"symbol": "ZZZ", "date": "2026-12-15", "dividend": 0.25}]);
    let filed = json!([{"symbol": "ZZZ", "filingDate": "2026-12-15", "companyCik": "0000000007",
        "formType": "4", "url": "https://filings.example/7/0000000007-26-000001-index.htm"}]);
    let disclosed = json!([{"symbol": "ZZZ", "disclosureDate": "2026-12-15", "lastName": "Zed"}]);
    let graded = json!([{"symbol": "ZZZ", "date": "2026-12-15", "gradingCompany": "Zed Research",
        "newGrade": "Buy", "action": "upgrade"}]);
    let targeted = json!([{"symbol": "ZZZ", "publishedDate": "2026-12-15T09:30:00.000Z",
        "analystCompany": "Zed Research", "priceTarget": 12.5}]);
    for (route, rows) in [
        ("news/stock", &story),
        ("news/stock-latest", &story),
        ("news/press-releases", &json!([])),
        ("earnings", &report),
        ("earnings-calendar", &report),
        ("dividends", &paid),
        ("dividends-calendar", &paid),
        ("splits", &json!([])),
        ("splits-calendar", &json!([])),
        ("insider-trading/search", &filed),
        ("insider-trading/latest", &filed),
        ("senate-trades", &disclosed),
        ("senate-latest", &disclosed),
        ("house-trades", &json!([])),
        ("house-latest", &json!([])),
        ("grades", &graded),
        ("grades-latest-news", &json!([])),
        ("price-target-news", &json!([])),
        ("price-target-latest-news", &targeted),
    ] {
        let answer = ResponseTemplate::new(200).set_body_json(rows);
        rt.block_on(
            Mock::given(path(format!("/stable/{route}")))
                .respond_with(answer)
                .mount(&server),
        );
    }
    let (_tmp, store) = fake::store();
    let source: Arc<dyn Source> = Arc::new(Fmp::over(client(&server)));
    let hub = Hub::sourced(Vec::new(), vec![source], rt.handle().clone(), store);
    fake::reseat(&hub, provider());
    for product in super::MARKET_WIDE {
        for items in [vec!["equity:ZZZ".parse().expect("an item")], Vec::new()] {
            let ask = Get {
                class: Some(EQUITY),
                from: Some(MONDAY - 7 * 86_400),
                ..Get::new(*product, items, MONDAY)
            };
            let answer = rt.block_on(hub.fetch_cut(&ask, &Policy::default()));
            let answer = answer.expect("an answer");
            let rows: usize = answer.parts.iter().map(|part| part.count).sum();
            assert_eq!(rows, 1, "{product:?} {:?}: {answer:?}", ask.symbols);
        }
    }
}
