//! Rows shaped as the 2026-11-04 HAR's, their figures made up.

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::json;

use taji_plugin::vendor::brokerage::read::Filled;
use taji_trading::hub::fake;

use super::*;

const NOW: i64 = 1_793_860_000_000_000_000;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

/// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
    plugin::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
}

/// What `product`'s `raw` body maps to as rows seen at `NOW`, held to `class`'s fills.
fn holds_read<R: Filled + plugin::Row>(class: InstrumentClass, product: DataProduct, raw: &Value) {
    holds(
        class,
        product,
        &R::of(typed_rows(product, raw, NOW / 1_000_000_000)),
    );
}

/// A candle's bar per class, off the web app's rows (the 2026-11-04 HAR's shape): an index
/// states no `vwap` and counts none, a futures root no `vwap`.
#[test]
fn each_class_candle_fills_what_facts_declares() {
    use InstrumentClass::{Crypto, Equity, Future, Index, Option as Opt};
    let candle = |symbol: &str, vwap: Value, count: u32| json!({"close": 1.5, "eventFlags": 0, "eventSymbol": symbol, "eventType": "Candle", "eventTime": 0, "high": 2.0, "impVolatility": "NaN", "low": 1.0, "open": 1.2, "openInterest": "NaN", "time": 1_793_826_000_000_i64, "volume": 100.0, "vwap": vwap, "sequence": 0, "count": count});
    let bars = |rows: &[Value]| {
        (rows.iter())
            .filter_map(|row| crate::dxlink::candle(row)?.1)
            .collect::<Vec<_>>()
    };
    for (class, rows) in [
        (
            Equity,
            vec![candle("AAPL{=m,tho=false,a=m}", json!(1.4), 3)],
        ),
        (
            Opt,
            vec![candle(
                ".SPXW261104C7690{=2m,a=m,price=mark}",
                json!(1.25),
                100,
            )],
        ),
        (
            Index,
            vec![candle("SPX{=m,tho=false,a=m}", json!("NaN"), 0)],
        ),
        (
            Crypto,
            vec![candle("BTC/USD:CXBITS{=m,a=m}", json!(1.4), 9)],
        ),
        (
            Future,
            vec![
                candle(
                    "/MNQ:XCME{=m,tho=false,a=m,cfmc=category}",
                    json!("NaN"),
                    40,
                ),
                candle("/MNQZ26:XCME{=5m,tho=false,a=m}", json!(1.4), 1),
            ],
        ),
    ] {
        holds(class, DataProduct::Bars, &bars(&rows));
    }
}

#[test]
fn depth_states_its_feeds_venue_where_the_feed_names_one() {
    use taji_plugin::vendor::BookScope;
    assert_eq!(
        FACTS.book,
        &[
            (
                InstrumentClass::Equity,
                BookScope {
                    levels: None,
                    venues: Some(&["XNAS"])
                }
            ),
            (
                InstrumentClass::Crypto,
                BookScope {
                    levels: None,
                    venues: None
                }
            ),
            (
                InstrumentClass::Future,
                BookScope {
                    levels: None,
                    venues: None
                }
            ),
        ]
    );
}

#[test]
fn a_quote_is_its_book_and_a_nan_or_zero_side_is_none() {
    let row = json!({"askPrice": 0.65, "askSize": "NaN", "askTime": 0, "bidPrice": 0, "bidSize": "NaN", "bidTime": 0, "eventSymbol": ".SPXW261104C7690", "eventType": "Quote"});
    let (quote, print) = row_pair(("SPXW261104C07690000", InstrumentClass::Option), &row, NOW);
    let quote = quote.unwrap();
    assert!(print.is_none());
    assert_eq!((quote.bid_price, quote.ask_price), (None, Some(d("0.65"))));
    assert_eq!((quote.bid_size, quote.ask_size), (None, None));
    assert_eq!(
        (quote.ts_event, quote.ts_init),
        (None, NOW),
        "a 0 side time is none"
    );
    assert_eq!(quote.provider, provider());
}

/// A `NaN` greek leaves the figure the row held; the others still update.
#[test]
fn a_nan_greek_keeps_the_prior_figure() {
    let mut row = ChainRow::listing("SPX", "SPXW261208C07410000").unwrap();
    let greeks = json!({"delta": 0.5, "eventSymbol": ".SPXW261208C7410", "eventType": "Greeks", "gamma": 0.004, "volatility": 0.25, "rho": 0.5, "theta": -4.0, "time": 1800000001000_i64, "vega": 3.0});
    assert!(fold(&mut row, &greeks, 0));
    let delta = row.delta;
    assert!(delta.is_some());
    let nan = json!({"delta": "NaN", "eventSymbol": ".SPXW261208C7410", "eventType": "Greeks", "gamma": 0.004, "volatility": "NaN", "rho": "NaN", "theta": "NaN", "time": 1800000002000_i64, "vega": "NaN"});
    assert!(fold(&mut row, &nan, 0));
    assert_eq!((row.delta, row.gamma), (delta, Some(d("0.004"))));
}

/// A quote is the whole book: a `NaN` side is no side now, never the last one
/// kept beside a fresh time.
#[test]
fn a_nan_quote_side_is_no_side() {
    let mut row = ChainRow::listing("SPX", "SPXW261208C07410000").unwrap();
    let quote = json!({"askPrice": 1.30, "bidPrice": 1.10, "askTime": 0, "bidTime": 0, "eventSymbol": ".SPXW261208C7410", "eventType": "Quote"});
    assert!(fold(&mut row, &quote, 0));
    let gone = json!({"askPrice": 1.35, "bidPrice": "NaN", "askTime": 0, "bidTime": 0, "eventSymbol": ".SPXW261208C7410", "eventType": "Quote"});
    assert!(fold(&mut row, &gone, 0));
    assert_eq!((row.bid, row.ask), (None, Some(d("1.35"))));
}

#[test]
fn a_quote_stands_at_its_later_side() {
    let row = json!({"askPrice": 100.1, "askSize": 20.0, "askTime": 1799999999000_i64, "bidPrice": 100.0, "bidSize": 10.0, "bidTime": 1799999998000_i64, "eventSymbol": "BE", "eventType": "Quote"});
    let quote = row_pair(("BE", InstrumentClass::Equity), &row, NOW)
        .0
        .unwrap();
    assert_eq!(
        (quote.bid_price, quote.ask_price),
        (Some(d("100")), Some(d("100.1")))
    );
    assert_eq!(quote.ts_event, Some(1_799_999_999_000_000_000));
}

#[test]
fn a_print_is_its_price_at_its_time() {
    let row = json!({"price": 100.05, "dayVolume": 1000.0, "eventSymbol": "BE", "eventType": "TradeETH", "time": 1800000000000_i64});
    let (quote, print) = row_pair(("BE", InstrumentClass::Equity), &row, NOW);
    let print = print.unwrap();
    assert!(quote.is_none());
    assert_eq!(print.price, d("100.05"));
    assert_eq!(print.size, None);
    assert_eq!(print.ts_event, Some(1_800_000_000_000_000_000));
}

/// Synthetic rows of a captured `Trade`'s shape: only an equity's size is read.
#[test]
fn an_equity_print_is_sized_and_no_other_class_is() {
    let row = |symbol: &str| json!({"price": 100.05, "size": 25.0, "dayVolume": 1000.0, "eventSymbol": symbol, "eventType": "Trade", "time": 1800000000000_i64});
    let sized = |symbol, class| row_pair((symbol, class), &row(symbol), NOW).1.unwrap().size;
    assert_eq!(sized("BE", InstrumentClass::Equity), Some(d("25")));
    for (symbol, class) in [
        ("BTC/USD:CXBITS", InstrumentClass::Crypto),
        (".SPXW261104C7690", InstrumentClass::Option),
        ("SPX", InstrumentClass::Index),
        ("/MNQZ26:XCME", InstrumentClass::Future),
    ] {
        assert_eq!(sized(symbol, class), None, "{class:?}");
    }
    let eth = json!({"price": 100.05, "size": 7.0, "eventSymbol": "BE", "eventType": "TradeETH", "time": 1800000000000_i64});
    let print = row_pair(("BE", InstrumentClass::Equity), &eth, NOW)
        .1
        .unwrap();
    assert_eq!(print.size, Some(d("7")));
    let nan = json!({"price": 100.05, "size": "NaN", "eventSymbol": "BE", "eventType": "Trade", "time": 1800000000000_i64});
    let print = row_pair(("BE", InstrumentClass::Equity), &nan, NOW)
        .1
        .unwrap();
    assert_eq!(print.size, None);
}

#[test]
fn only_its_equity_trades_are_sampled() {
    assert_eq!(
        FACTS.sampled,
        &[(InstrumentClass::Equity, DataProduct::Trades)]
    );
}

#[test]
fn an_index_value_is_its_print() {
    let row = json!({"price": 6850.0, "dayVolume": "NaN", "eventSymbol": "SPX", "eventType": "Trade", "time": 1800000000000_i64});
    let print = row_pair(("$SPX", InstrumentClass::Index), &row, NOW)
        .1
        .unwrap();
    assert_eq!(print.price, d("6850"));
}

#[test]
fn a_row_with_no_price_is_nothing() {
    let row = json!({"price": "NaN", "eventSymbol": "BE", "eventType": "Trade", "time": 1});
    assert_eq!(
        row_pair(("BE", InstrumentClass::Equity), &row, NOW),
        (None, None)
    );
    let row =
        json!({"askPrice": "NaN", "bidPrice": "NaN", "eventSymbol": "BE", "eventType": "Quote"});
    assert_eq!(
        row_pair(("BE", InstrumentClass::Equity), &row, NOW),
        (None, None)
    );
}

#[test]
fn a_quote_reads_its_book_and_prints_and_an_index_its_value() {
    use InstrumentClass::{Crypto, Equity, Index, Option};
    assert_eq!(
        feeds(Equity, DataProduct::Quotes),
        Some(&[Feed::Quotes, Feed::Trades][..])
    );
    assert_eq!(
        feeds(Option, DataProduct::Quotes),
        Some(&[Feed::Quotes, Feed::Trades][..])
    );
    assert_eq!(feeds(Index, DataProduct::Quotes), Some(&[Feed::Trades][..]));
    assert_eq!(
        feeds(Equity, DataProduct::Trades),
        Some(&[Feed::Trades][..])
    );
    assert_eq!(
        feeds(Crypto, DataProduct::Quotes),
        feeds(Equity, DataProduct::Quotes),
        "a pair reads as an equity"
    );
    assert_eq!(
        feeds(Crypto, DataProduct::Trades),
        feeds(Equity, DataProduct::Trades)
    );
    for class in [Equity, Crypto, InstrumentClass::Future] {
        assert_eq!(
            feeds(class, DataProduct::Depth),
            Some(&[Feed::Depth][..]),
            "{class:?}"
        );
    }
    assert_eq!(feeds(Option, DataProduct::Depth), None);
    assert_eq!(feeds(Index, DataProduct::Depth), None);
    assert_eq!(
        feeds(InstrumentClass::Future, DataProduct::Quotes),
        feeds(Equity, DataProduct::Quotes),
        "a future reads as an equity"
    );
    assert_eq!(
        feeds(InstrumentClass::Future, DataProduct::Trades),
        feeds(Equity, DataProduct::Trades)
    );
}

mod futures {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use arrow::array::RecordBatch;
    use taji_brokerage::Policy;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use taji_trading::hub::Hub;

    /// Noon in New York on 2026-11-05.
    const NOV_5: i64 = 1_793_898_000;

    /// One arsenal contract row, its month off its last day.
    fn contract(expiration: jiff::civil::Date, state: &str) -> Value {
        let month = taji_brokerage::data_request::dated_future_id(
            "MNQ",
            u16::try_from(expiration.year()).unwrap(),
            u8::try_from(expiration.month()).unwrap(),
        );
        json!({"id": format!("{month}-id"), "productId": "mnq-id",
            "symbol": format!("/{month}:XCME"), "displaySymbol": format!("/{month}"),
            "description": format!("Micro E-mini Nasdaq-100 Index Futures, {month}"),
            "multiplier": "2", "expiration": expiration.to_string(), "state": state,
            "tradability": "FUTURES_TRADABILITY_TRADABLE"})
    }

    /// `/MNQ`'s contracts as the arsenal lists them, in the fixture's order:
    /// a just-expired one, then the front after a later one.
    fn listed(expired: &str, front: &str, later: &str) -> Value {
        let day = |text: &str| text.parse::<jiff::civil::Date>().unwrap();
        json!({"results": [
            contract(day(expired), "FUTURES_STATE_INACTIVE"),
            contract(day(later), "FUTURES_STATE_ACTIVE"),
            contract(day(front), "FUTURES_STATE_ACTIVE"),
        ]})
    }

    fn contracts() -> Value {
        listed("2026-09-18", "2026-12-18", "2027-03-19")
    }

    fn unit(product: DataProduct, asked: Option<&str>, words: &[(&str, &str)]) -> Unit {
        Unit {
            product,
            class: InstrumentClass::Future,
            asked: asked.map(|item| item.parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect::<BTreeMap<_, _>>(),
            refresh: false,
        }
    }

    /// The arsenal's products page, `/MNQ`'s row naming `active` its active
    /// contract's id (`""` for none).
    fn products(active: &str) -> Value {
        json!({"results": [
            {"id": "mes-id", "symbol": "/MES:XCME", "displaySymbol": "/MES", "activeFuturesContractId": "MESZ26-id"},
            {"id": "mnq-id", "symbol": "/MNQ:XCME", "displaySymbol": "/MNQ", "activeFuturesContractId": active},
        ]})
    }

    fn parsed_with(format: &str, ask: &Unit, active: &str) -> Result<Value, String> {
        let row = products(active)["results"][1].clone();
        let pages = [row, contracts()].map(|page| Bytes::from(page.to_string()));
        parse(format, &pages, ask, NOV_5)
    }

    fn parsed(format: &str, ask: &Unit) -> Value {
        parsed_with(format, ask, "MNQZ26-id").unwrap()
    }

    /// A front continuous states the contract its root's product row names
    /// active, through its last trade day, as Databento's mapping row: here a
    /// later one than the earliest unexpired, its series rolled. A dated one
    /// states itself.
    #[test]
    fn an_instrument_states_the_contract_it_trades_as() {
        let front = unit(DataProduct::Instrument, Some("continuous:@MNQ"), &[]);
        let rolled = parsed_with(INSTRUMENT_FORMAT, &front, "MNQH27-id").unwrap();
        assert_eq!(
            rolled["rows"],
            json!([{"trades_as": "future:MNQH27", "until": "2027-03-19", "ts_utc": NOV_5,
                "symbol": "@MNQ", "resolves_to": "/MNQH27:XCME"}])
        );
        for active in ["", "MNQU26-id", "nowhere"] {
            assert_eq!(
                parsed_with(INSTRUMENT_FORMAT, &front, active),
                Err("robinhood-web names no active contract of /MNQ".into()),
                "{active:?}: none, an expired one or one unlisted"
            );
        }
        let one_page = [Bytes::from(contracts().to_string())];
        assert!(parse(INSTRUMENT_FORMAT, &one_page, &front, NOV_5).is_err());
        assert_eq!(
            parse("robinhood-web.instrument.v1", &one_page, &front, NOV_5),
            Err("no parser for robinhood-web.instrument.v1".into())
        );
        let dated = parsed(
            INSTRUMENT_FORMAT,
            &unit(DataProduct::Instrument, Some("future:MNQH27"), &[]),
        );
        assert_eq!(
            (&dated["rows"][0]["trades_as"], &dated["rows"][0]["until"]),
            (&json!("future:MNQH27"), &json!("2027-03-19"))
        );
        holds(
            InstrumentClass::Future,
            DataProduct::Instrument,
            &instrument_rows(&dated, NOV_5),
        );
        let expired = parsed(
            INSTRUMENT_FORMAT,
            &unit(DataProduct::Instrument, Some("future:MNQU26"), &[]),
        );
        assert_eq!(expired["rows"], json!([]));
    }

    #[test]
    fn a_listing_is_the_roots_continuous_then_each_unexpired_contract() {
        let listed = parsed(
            SEARCH_FORMAT,
            &unit(DataProduct::Search, None, &[("contracts", "mnq")]),
        );
        let rows: Vec<(&Value, &Value)> = listed["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (&row["symbol"], &row["expiry"]))
            .collect();
        assert_eq!(
            rows,
            [
                (&json!("@MNQ"), &Value::Null),
                (&json!("MNQZ26"), &json!("2026-12-18")),
                (&json!("MNQH27"), &json!("2027-03-19")),
            ]
        );
        assert_eq!(listed["rows"][1]["exchange"], "XCME");
        assert_eq!(listed["rows"][1]["facts"]["multiplier"], "2");
        holds(
            InstrumentClass::Future,
            DataProduct::Search,
            &search_rows(&listed, NOV_5),
        );
    }

    #[test]
    fn a_later_rank_is_refused_unread() {
        let ask = unit(DataProduct::Instrument, Some("continuous:MNQ2!"), &[]);
        assert!(matches!(root(&ask), Err(VendorError::Ask(_))));
        let ask = unit(DataProduct::Instrument, Some("continuous:MNQ1!"), &[]);
        assert_eq!(root(&ask).unwrap(), "MNQ");
    }

    /// An arsenal answering `products` and `/MNQ`'s `contracts`.
    async fn arsenal(products: Value, contracts: Value) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 734_000,
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/arsenal/v1/futures/products"))
            .respond_with(ResponseTemplate::new(200).set_body_json(products))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/arsenal/v1/futures/contracts"))
            .and(query_param("productIds", "mnq-id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contracts))
            .mount(&server)
            .await;
        server
    }

    /// A hub over a store with web seated on `server`, and that web.
    fn seated(
        runtime: &tokio::runtime::Runtime,
        server: &MockServer,
    ) -> (tempfile::TempDir, Arc<Hub>, Arc<RobinhoodWeb>) {
        let (tmp, store) = fake::store();
        let client = test_client(&server.uri(), "ws://127.0.0.1:9/");
        let (hub, web) = web_hub(client, runtime.handle().clone(), store);
        (tmp, hub, web)
    }

    fn pinned() -> Policy {
        Policy {
            provider: Some(provider()),
            ..Policy::default()
        }
    }

    /// The hub's own path, at now: a front continuous pinned to web reads its
    /// `instrument` off the arsenal, and trades as the contract its root's
    /// product names active (a later one than the earliest unexpired) until
    /// its last day ends; its raw's first page is the root's products row
    /// verbatim; a root no product names is not listed.
    #[test]
    fn a_front_continuous_trades_as_its_roots_active_contract() {
        let now = taji_plugin::clock::now().as_second();
        let today = plugin::read::today(now)
            .parse::<jiff::civil::Date>()
            .unwrap();
        let day = |days: i64| today.checked_add(jiff::Span::new().days(days)).unwrap();
        let (expired, front, later) = (day(-30), day(30), day(120));
        let month = |date: jiff::civil::Date| {
            taji_brokerage::data_request::dated_future_id(
                "MNQ",
                u16::try_from(date.year()).unwrap(),
                u8::try_from(date.month()).unwrap(),
            )
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let roots = products(&format!("{}-id", month(later)));
        let server = runtime.block_on(arsenal(
            roots.clone(),
            listed(&expired.to_string(), &front.to_string(), &later.to_string()),
        ));
        let (_tmp, hub, web) = seated(&runtime, &server);
        let traded = |item: &str| {
            runtime.block_on(taji_trading::hub::trades_as(
                &*hub,
                &item.parse().unwrap(),
                &pinned(),
                now,
            ))
        };
        let traded_front = traded("continuous:@MNQ").expect("the front");
        assert_eq!(traded_front.instrument.id(), month(later));
        assert_eq!(traded_front.provider, Some(provider()));
        let after_last_day = later
            .tomorrow()
            .unwrap()
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second();
        assert!(traded_front.fresh_until <= after_last_day);
        let raw = runtime
            .block_on(contracts_raw(
                &web,
                &fake::cx(&hub, provider()),
                &unit(DataProduct::Instrument, Some("continuous:@MNQ"), &[]),
                INSTRUMENT_FORMAT,
            ))
            .unwrap();
        let page = |at: usize| serde_json::from_slice::<Value>(&raw.pages[at]).unwrap();
        assert_eq!((raw.pages.len(), page(0)), (2, roots["results"][1].clone()));
        let unlisted = traded("continuous:@ZZ").expect_err("no product");
        assert!(
            matches!(unlisted, taji_brokerage::ReadError::NotListed { .. }),
            "{unlisted:?}"
        );
    }

    /// A product naming no active contract refuses `trades_as`, and no
    /// listing is read: the earliest unexpired may be the contract its series
    /// has rolled off.
    #[test]
    fn no_active_contract_refuses_trades_as_with_no_listing_read() {
        let now = taji_plugin::clock::now().as_second();
        let today = plugin::read::today(now)
            .parse::<jiff::civil::Date>()
            .unwrap();
        let day = |days: i64| today.checked_add(jiff::Span::new().days(days)).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let server = runtime.block_on(arsenal(
            products(""),
            listed(
                &day(-30).to_string(),
                &day(30).to_string(),
                &day(120).to_string(),
            ),
        ));
        let (_tmp, hub, _) = seated(&runtime, &server);
        let refused = runtime
            .block_on(taji_trading::hub::trades_as(
                &*hub,
                &"continuous:@MNQ".parse().unwrap(),
                &pinned(),
                now,
            ))
            .expect_err("no active contract");
        assert!(
            matches!(&refused, taji_brokerage::ReadError::Vendor { reason, .. }
                if reason.contains("robinhood-web names no active contract of /MNQ")),
            "{refused:?}"
        );
        let contract_reads = runtime
            .block_on(server.received_requests())
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/arsenal/v1/futures/contracts")
            .count();
        assert_eq!(contract_reads, 1, "the instrument read's alone");
    }

    /// A contract row as the arsenal answered `/MNQ` on 2026-11-06, every
    /// field the real body's, its dates off `expiration`.
    fn arsenal_row(expiration: jiff::civil::Date) -> Value {
        let month = taji_brokerage::data_request::dated_future_id(
            "MNQ",
            u16::try_from(expiration.year()).unwrap(),
            u8::try_from(expiration.month()).unwrap(),
        );
        let listed = expiration.checked_sub(jiff::Span::new().days(455)).unwrap();
        json!({"customerLastCloseDate": expiration.to_string(),
            "description": format!("Micro E-mini Nasdaq-100 Index Futures, {}", expiration.strftime("%b-%y")),
            "displaySymbol": format!("/{month}"), "expiration": expiration.to_string(),
            "expirationMmy": expiration.strftime("%Y%m").to_string(),
            "firstTradeDate": listed.to_string(), "id": format!("{month}-id"), "multiplier": "2",
            "productId": "mnq-id", "settlementDate": expiration.to_string(),
            "settlementStartTime": "08:30", "state": "FUTURES_STATE_ACTIVE",
            "symbol": format!("/{month}:XCME"), "tradability": "FUTURES_TRADABILITY_TRADABLE"})
    }

    /// `ask` (of the front's id, at now) read through the hub pinned to web,
    /// off an arsenal listing a front and a later contract after today: their
    /// ids, the front's last day, and the rows.
    fn read_web(
        ask: impl Fn(&str, i64) -> taji_brokerage::Get,
    ) -> (String, String, String, RecordBatch) {
        let today = plugin::read::today(taji_plugin::clock::now().as_second())
            .parse::<jiff::civil::Date>()
            .unwrap();
        let day = |days: i64| today.checked_add(jiff::Span::new().days(days)).unwrap();
        let (front, later) = (arsenal_row(day(30)), arsenal_row(day(120)));
        let id = |row: &Value| row["displaySymbol"].as_str().unwrap()[1..].to_string();
        let ids = (
            id(&front),
            id(&later),
            front["expiration"].as_str().unwrap().to_string(),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let server = runtime.block_on(arsenal(
            products(front["id"].as_str().unwrap()),
            json!({"results": [front, later]}),
        ));
        let (_tmp, hub, _) = seated(&runtime, &server);
        let g = ask(&ids.0, taji_plugin::clock::now().as_second());
        let got = runtime.block_on(hub.got(&g, &pinned())).expect("the read");
        let taji_brokerage::Got::Rows(rows) = got else {
            panic!("a miss");
        };
        (ids.0, ids.1, ids.2, rows)
    }

    fn texts(rows: &RecordBatch, name: &str) -> Vec<Option<String>> {
        use arrow::array::AsArray;
        (rows
            .column_by_name(name)
            .expect(name)
            .as_string::<i32>()
            .iter())
        .map(|v| v.map(str::to_string))
        .collect()
    }

    /// `get/instrument` pinned to web, at now: a front continuous and the
    /// dated front each answer one row trading as the front through its last
    /// day.
    #[test]
    fn an_instrument_read_answers_its_row() {
        let dated = |front: &str| format!("future:{front}");
        let continuous = |_: &str| "continuous:@MNQ".to_string();
        for item_of in [&continuous as &dyn Fn(&str) -> String, &dated] {
            let (front, _, until, rows) = read_web(|front, now| {
                let item = item_of(front).parse().unwrap();
                taji_brokerage::Get::new(DataProduct::Instrument, vec![item], now)
            });
            let item = item_of(&front);
            assert_eq!(texts(&rows, "trades_as"), [Some(dated(&front))], "{item}");
            assert_eq!(texts(&rows, "item"), [Some(item.clone())], "{item}");
            let shown = rows.column_by_name("until").expect("until");
            let shown = arrow::util::display::array_value_to_string(shown, 0).unwrap();
            assert_eq!(shown, until, "{item}");
        }
    }

    /// `get/search` `contracts=MNQ` pinned to web, at now: the root's `@MNQ`
    /// row, then each unexpired contract by expiry.
    #[test]
    fn a_contracts_search_answers_the_continuous_then_each_contract() {
        let (front, later, until, rows) = read_web(|_, now| taji_brokerage::Get {
            class: Some(InstrumentClass::Future),
            words: [("contracts".to_string(), "MNQ".to_string())].into(),
            ..taji_brokerage::Get::new(DataProduct::Search, Vec::new(), now)
        });
        assert_eq!(
            texts(&rows, "symbol"),
            [Some("@MNQ".into()), Some(front.clone()), Some(later)]
        );
        assert_eq!(texts(&rows, "item")[0], Some("continuous:@MNQ".into()));
        assert_eq!(texts(&rows, "item")[1], Some(format!("future:{front}")));
        assert_eq!(texts(&rows, "provider")[1], Some("robinhood-web".into()));
        let expiry = rows.column_by_name("expiry_date").expect("expiry_date");
        let expiry = arrow::util::display::array_value_to_string(expiry, 1).unwrap();
        assert_eq!(expiry, until);
    }
}

/// A test's source declares only the loopback its clients go to, never the
/// vendor's hosts.
#[test]
fn a_test_web_source_reaches_only_loopback() {
    assert_eq!(RobinhoodWeb::default().hosts(), ["127.0.0.1"]);
    let at = RobinhoodWeb::at("http://127.0.0.1:1", "ws://127.0.0.1:2/");
    assert_eq!(at.hosts(), ["127.0.0.1"]);
}

fn order(flags: u64, index: &str, side: &str, price: f64, size: Value, time_ms: i64) -> Value {
    json!({"eventFlags": flags, "eventSymbol": "BE", "eventType": "Order", "index": index, "side": side, "sequence": 0, "price": price, "size": size, "time": time_ms})
}

/// The book as `(side, level, price, size)` rows.
fn ladder(book: &Book) -> Vec<(String, i64, Decimal, Decimal)> {
    book.rows("BE", NOW)
        .into_iter()
        .map(|row| {
            (
                row.side.unwrap(),
                row.level,
                row.price.unwrap(),
                row.size.unwrap(),
            )
        })
        .collect()
}

/// The snapshot shaped as the 2026-11-05 HAR's, its figures made up: begun on a removal, ended on
/// an `UNDEFINED`, `NaN` row flagged end and removal.
fn snapshot(book: &mut Book) {
    let rows = [
        order(
            4,
            "10000000000000001",
            "SELL",
            101.0,
            json!("NaN"),
            1_793_922_670_750,
        ),
        order(0, "1", "SELL", 164.02, json!(5.0), 1_793_922_787_497),
        order(0, "2", "BUY", 163.5, json!(100.0), 1_793_922_656_747),
        order(0, "3", "SELL", 164.01, json!(20.0), 1_793_922_635_969),
        order(0, "4", "BUY", 163.6, json!(7.0), 1_793_922_778_672),
        order(0, "5", "BUY", 163.6, json!(9.0), 1_793_922_700_000),
    ];
    for row in &rows {
        book.apply(row).unwrap();
        assert!(book.pending, "a snapshot is one transaction");
    }
    let end = json!({"eventFlags": 10, "eventSymbol": "BE", "eventType": "Order", "index": "10000000000000002", "side": "UNDEFINED", "sequence": 0, "price": "NaN", "size": "NaN", "time": 0});
    book.apply(&end).unwrap();
    assert!(!book.pending);
}

#[test]
fn a_snapshot_is_a_sorted_book_one_row_per_order() {
    let mut book = Book::default();
    book.apply(&order(0, "stale", "BUY", 1.0, json!(1.0), 1))
        .unwrap();
    snapshot(&mut book);
    assert_eq!(
        ladder(&book),
        [
            ("bid".into(), 0, d("163.6"), d("7")),
            ("bid".into(), 1, d("163.6"), d("9")),
            ("bid".into(), 2, d("163.5"), d("100")),
            ("ask".into(), 0, d("164.01"), d("20")),
            ("ask".into(), 1, d("164.02"), d("5")),
        ],
        "the snapshot clears what stood; one price's orders are not summed"
    );
    let rows = book.rows("BE", NOW);
    assert!(
        rows.iter()
            .all(|row| row.ts_event == 1_793_922_787_497_000_000 && row.ts_init == NOW)
    );
    // A pair's book is `Order` rows by `index` too; a future's has no row recorded.
    for class in [InstrumentClass::Equity, InstrumentClass::Crypto] {
        holds(class, DataProduct::Depth, &rows);
    }
}

#[test]
fn a_nan_a_zero_and_a_removal_each_take_an_order_out() {
    let mut book = Book::default();
    snapshot(&mut book);
    book.apply(&order(0, "2", "BUY", 163.5, json!("NaN"), 1))
        .unwrap();
    book.apply(&order(0, "3", "SELL", 164.01, json!(0.0), 1))
        .unwrap();
    book.apply(&order(2, "1", "SELL", 164.02, json!(5.0), 1))
        .unwrap();
    assert_eq!(
        ladder(&book),
        [
            ("bid".into(), 0, d("163.6"), d("7")),
            ("bid".into(), 1, d("163.6"), d("9")),
        ]
    );
}

#[test]
fn a_pending_row_holds_the_frame_until_its_transaction_ends() {
    let mut book = Book::default();
    snapshot(&mut book);
    book.frame("BE", NOW).unwrap();
    let open = order(1, "6", "SELL", 163.66, json!(5.0), 1_793_922_826_170);
    book.apply(&open).unwrap();
    assert!(book.frame("BE", NOW).is_none());
    let close = order(0, "7", "BUY", 163.0, json!(5.0), 1_793_922_826_170);
    book.apply(&close).unwrap();
    match book.frame("BE", NOW) {
        Some(TickEvent::Batch(batch)) => assert_eq!(batch.num_rows(), 7),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_book_frames_nothing_before_a_snapshot_and_then_only_the_snapshot() {
    let mut book = Book::default();
    book.apply(&order(0, "stale", "BUY", 1.0, json!(1.0), 1))
        .unwrap();
    book.apply(&order(0, "stale2", "SELL", 2.0, json!(1.0), 1))
        .unwrap();
    assert!(book.frame("BE", NOW).is_none(), "deltas alone are no book");
    snapshot(&mut book);
    match book.frame("BE", NOW) {
        Some(TickEvent::Batch(batch)) => assert_eq!(batch.num_rows(), 5),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_order_on_an_unknown_side_is_refused() {
    let mut book = Book::default();
    snapshot(&mut book);
    assert!(book.frame("BE", NOW).is_some());
    let before = ladder(&book);
    let odd = order(0, "8", "UNDEFINED", 163.0, json!(5.0), 1);
    assert!(book.apply(&odd).is_err());
    assert!(book.frame("BE", NOW).is_none(), "a refused row is no frame");
    assert_eq!(ladder(&book), before);
}

/// What [`relay`] sends for `ticks`, all queued before it reads, within a
/// second: its events and its end, `None` if it had not ended.
async fn relayed(ticks: Vec<Tick>, capacity: usize) -> (Vec<TickEvent>, Option<TickEvent>) {
    let (feed, rx) = broadcast::channel(capacity);
    for tick in ticks {
        feed.send(tick).unwrap();
    }
    let (tx, mut out) = taji_plugin::vendor::tick_channel(4096);
    let ran = relay(
        ("BE", InstrumentClass::Equity),
        Some(Book::default()),
        vec![rx],
        None,
        &tx,
    );
    let end = tokio::time::timeout(Duration::from_secs(1), ran)
        .await
        .ok()
        .flatten();
    let mut events = Vec::new();
    while let Ok(event) = out.try_recv() {
        events.push(event);
    }
    drop(feed);
    (events, end)
}

/// A snapshot of `n` bids then `n` asks on `index`es past it, a `Rows` each.
fn burst(n: u32) -> Vec<Tick> {
    let mut rows = vec![order(4, "0", "BUY", 100.0, json!(1.0), 1)];
    rows.extend((1..n).map(|i| order(0, &i.to_string(), "BUY", 100.0, json!(1.0), 1)));
    rows.push(order(8, &n.to_string(), "BUY", 100.0, json!(1.0), 1));
    rows.extend((n + 1..=2 * n).map(|i| order(0, &i.to_string(), "SELL", 101.0, json!(1.0), 1)));
    rows.into_iter().map(|row| Tick::Rows(vec![row])).collect()
}

#[tokio::test]
async fn a_queued_burst_is_one_frame_holding_every_order() {
    let (events, _) = relayed(burst(50), 1024).await;
    match &events[..] {
        [TickEvent::Batch(batch)] => assert_eq!(batch.num_rows(), 101),
        other => panic!("{} events: {other:?}", other.len()),
    }
}

#[tokio::test]
async fn a_lagged_book_ends_with_no_frame_off_it() {
    let (events, end) = relayed(burst(50), 8).await;
    assert!(
        !events.iter().any(|e| matches!(e, TickEvent::Batch(_))),
        "a book that lost rows went out"
    );
    assert!(matches!(end, Some(TickEvent::Lapsed(_))), "{end:?}");
}

/// The reference reads over REST, off a vendor on loopback answering the keys
/// Robinhood's web API returns.
mod rest {
    use std::sync::Arc;

    use taji_brokerage::Policy;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use taji_trading::hub::Hub;
    use taji_trading::hub::store::Store;

    const SECRETS: [&str; 4] = ["refresh-1", "refresh-2", "device-1", "access-1"];

    fn web() -> Policy {
        Policy {
            provider: Some(provider()),
            ..Policy::default()
        }
    }

    fn unit(
        product: DataProduct,
        class: InstrumentClass,
        asked: Option<&str>,
        words: &[(&str, &str)],
    ) -> Unit {
        Unit {
            product,
            class,
            asked: asked.map(|item| item.parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            refresh: false,
        }
    }

    async fn get(server: &MockServer, at: &str, query: &[(&str, &str)], body: Value) {
        let mut mock = Mock::given(method("GET")).and(path(at));
        for (key, value) in query {
            mock = mock.and(query_param(*key, *value));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    fn aapl_instrument() -> Value {
        json!({"id": "aapl-id", "symbol": "AAPL", "name": "Apple Inc. - Common Stock",
            "simple_name": "Apple", "type": "stock", "tradeable": true, "tradability": "tradable",
            "tradable_chain_id": "chain-aapl", "state": "active", "country": "US",
            "fractional_tradability": "tradable", "short_selling_tradability": "tradable",
            "internal_halt_reason": "", "internal_halt_start_time": null,
            "internal_halt_end_time": null, "list_date": "1990-01-02", "market": "https://x/"})
    }

    fn indexes() -> Value {
        json!({"next": null, "results": [
            {"id": "spx-id", "symbol": "SPX", "simple_name": "S&P 500", "description": "S&P 500 Index",
             "state": "active", "tradable_chain_ids": ["chain-spx", "chain-spxw"], "url": "https://x/"},
            {"id": "ndx-id", "symbol": "NDX", "simple_name": "Nasdaq-100", "description": "Nasdaq-100 Index",
             "state": "active", "tradable_chain_ids": [], "url": "https://x/"},
        ]})
    }

    fn pairs() -> Value {
        let pair = |id: &str, code: &str, name: &str| {
            json!({"id": id, "symbol": format!("{code}-USD"), "name": name,
                "asset_currency": {"code": code}, "quote_currency": {"code": "USD"},
                "tradability": "tradable", "min_order_price_increment": "0.010000",
                "min_order_quantity_increment": "0.000001", "min_order_size": "0.000001",
                "max_order_size": "20.0", "display_only": false})
        };
        json!({"next": null, "results": [pair("btc-id", "BTC", "Bitcoin"), pair("eth-id", "ETH", "Ethereum")]})
    }

    fn equity_quote() -> Value {
        json!({"results": [{"symbol": "AAPL", "last_trade_price": "100.5000",
            "last_non_reg_trade_price": null, "bid_price": "100.4000", "ask_price": "100.6000",
            "bid_size": 100, "ask_size": 200, "previous_close": "98.0000",
            "adjusted_previous_close": "98.0000", "previous_close_date": "2026-11-04",
            "has_traded": true, "state": "active", "trading_halted": false,
            "venue_last_trade_time": "2026-11-05T16:00:00Z", "venue_bid_time": "2026-11-05T16:00:01Z",
            "venue_ask_time": "2026-11-05T16:00:02Z", "venue_last_non_reg_trade_time": null,
            "updated_at": "2026-11-05T16:00:02Z", "instrument_id": "aapl-id"}]})
    }

    /// The grant and every reference path, each with the keys Robinhood's web API returns.
    async fn vendor() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 734_000,
            })))
            .mount(&server)
            .await;
        // Web's fundamentals are one object with no `symbol` (measured 2026-11-06).
        get(
            &server,
            "/marketdata/fundamentals/aapl-id/",
            &[("include_inactive", "true")],
            fundamentals_body(),
        )
        .await;
        get(
            &server,
            "/marketdata/earnings/",
            &[("instrument", "/instruments/aapl-id/")],
            json!({"next": null, "results": [{
                "symbol": "AAPL", "instrument": "https://x/instruments/aapl-id/", "year": 2026,
                "quarter": 4, "eps": {"estimate": "1.5000", "actual": "1.7500"},
                "report": {"date": "2026-10-30", "timing": "pm", "verified": true}, "call": null,
            }]}),
        )
        .await;
        get(
            &server,
            "/instruments/",
            &[("query", "apple")],
            json!({
                "next": null, "previous": null, "results": [aapl_instrument()],
            }),
        )
        .await;
        get(
            &server,
            "/instruments/",
            &[("symbol", "AAPL")],
            json!({
                "next": null, "previous": null, "results": [aapl_instrument()],
            }),
        )
        .await;
        get(&server, "/indexes/", &[], indexes()).await;
        get(&server, "/currency_pairs/", &[], pairs()).await;
        get(
            &server,
            "/instruments/",
            &[("active_instruments_only", "false"), ("ids", "aapl-id")],
            json!({"next": null, "previous": null, "results": [aapl_instrument()]}),
        )
        .await;
        get(
            &server,
            "/marketdata/quotes/",
            &[
                ("bounds", "24_5"),
                ("ids", "aapl-id"),
                ("include_inactive", "true"),
            ],
            equity_quote(),
        )
        .await;
        get(
            &server,
            "/marketdata/indexes/values/v1/",
            &[("ids", "spx-id")],
            json!({
                "status": "SUCCESS", "data": [{"status": "SUCCESS", "data": {
                    "symbol": "SPX", "value": "6800.5000", "instrument_id": "spx-id",
                    "state": "active", "venue_timestamp": "2026-11-05T20:00:00Z",
                    "updated_at": "2026-11-05T20:00:01Z"}}],
            }),
        )
        .await;
        get(
            &server,
            "/marketdata/forex/quotes/",
            &[("ids", "btc-id"), ("routing_group", "fee")],
            json!({"results": [{
                "ask_price": "101000.00", "bid_price": "100990.00", "id": "btc-id",
                "mark_price": "100995.00", "open_price": "99000.00", "symbol": "BTCUSD",
                "high_price": "102000.00", "low_price": "98000.00", "volume": "0.000000",
                "updated_at": "2026-11-05T20:00:00Z", "routing_group": "fee",
                "ask_source": "x", "bid_source": "x",
            }]}),
        )
        .await;
        server
    }

    /// The two stories the news reads expect, newest first.
    fn two_stories() -> Vec<Value> {
        vec![
            story(
                "n1",
                "Apple ships",
                "2026-11-05T14:00:00Z",
                json!([{"instrument_id": "aapl-id", "symbol": "AAPL", "name": "Apple"}]),
            ),
            story(
                "n2",
                "Chips rally",
                "2026-11-04T09:30:00.250Z",
                json!(["https://api.robinhood.com/instruments/nvda-id/"]),
            ),
        ]
    }

    /// A `dora` story, measured 2026-11-06.
    fn story(id: &str, title: &str, at: &str, related: Value) -> Value {
        json!({"content_type": "news", "id": id, "instrument_id": "aapl-id", "data": {
            "source": "Reuters", "title": title, "published_at": at,
            "url": format!("https://x/{id}"), "preview_text": format!("{title}, in brief"),
            "authors": ["A. Writer"], "related_instruments": related, "related_assets": [],
            "popularity": 3}})
    }

    fn feed(stories: Vec<Value>, next: Option<String>) -> Value {
        json!({"next": next, "previous": null,
            "results": [{"category": "company", "contents": stories}]})
    }

    fn at(text: &str) -> i64 {
        text.parse::<jiff::Timestamp>().unwrap().as_second()
    }

    /// Every `GET` the vendor saw, as path and sorted query pairs.
    async fn gets(server: &MockServer) -> Vec<(String, Vec<(String, String)>)> {
        (server.received_requests().await.unwrap_or_default().iter())
            .filter(|request| request.method.as_str() == "GET")
            .map(|request| {
                let mut query: Vec<_> = (request.url.query_pairs())
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect();
                query.sort();
                (request.url.path().to_string(), query)
            })
            .collect()
    }

    fn asked(path: &str, query: &[(&str, &str)]) -> (String, Vec<(String, String)>) {
        let mut query: Vec<_> = (query.iter())
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        query.sort();
        (path.to_string(), query)
    }

    /// `marketdata/fundamentals/<id>/`, measured 2026-11-06: one object, no `symbol`.
    fn fundamentals_body() -> Value {
        json!({
            "instrument": "https://x/instruments/aapl-id/", "open": "100.0000",
            "high": "102.0000", "low": "98.0000", "volume": "1000000.000000",
            "float": "1000000000.000000", "market_cap": "100000000000.000000",
            "pe_ratio": "25.000000", "market_date": "2026-11-05", "ceo": "Example CEO",
            "num_employees": 1_000, "year_founded": 1990, "sector": "Electronic Technology",
        })
    }

    /// A hub over `store` with web seated on `server`, and that web.
    fn seated(server: &MockServer, store: Store) -> (Arc<Hub>, Arc<RobinhoodWeb>) {
        let client = test_client(&server.uri(), "ws://127.0.0.1:9/");
        web_hub(client, tokio::runtime::Handle::current(), store)
    }

    /// A seated sign-in reads `expired` once its grant was refused as spent.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_spent_sign_in_reads_expired() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(401).set_body_string("{}"))
            .mount(&server)
            .await;
        let (_tmp, store) = fake::store();
        let (_hub, web) = seated(&server, store);
        assert!(!web.expired());
        let client = web.client().expect("seated");
        assert!(client.get(&client.url("marketdata/quotes/")).await.is_err());
        assert!(web.expired());
    }

    /// `ask`'s one pull off web.
    fn the_pull(store: &Store, product: DataProduct) -> taji_trading::hub::store::PullRow {
        let mut pulls: Vec<_> = (store.pull_rows().expect("the log").into_iter())
            .filter(|row| row.product == product.wire() && row.ask["local"] != true)
            .collect();
        assert_eq!(pulls.len(), 1, "{pulls:?}");
        pulls.remove(0)
    }

    /// Each kept read's pull: one `GET` per page, each page `{path, body}`, no
    /// credential anywhere; its stored body parses again, the vendor gone, to
    /// the live answer.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_reference_pull_keeps_its_gets_and_replays_without_the_vendor() {
        use DataProduct::{Earnings, Fundamentals, Instrument, Search};
        use InstrumentClass::{Crypto, Equity, Index};
        let server = dora(vec![two_stories()]).await;
        let reads = [
            (
                unit(Fundamentals, Equity, Some("equity:AAPL"), &[]),
                FUNDAMENTALS_FORMAT,
                "marketdata/fundamentals/aapl-id/?include_inactive=true",
            ),
            (
                unit(Earnings, Equity, Some("equity:AAPL"), &[]),
                EARNINGS_FORMAT,
                "marketdata/earnings/?instrument=%2Finstruments%2Faapl-id%2F",
            ),
            (
                unit(Search, Equity, None, &[("search", "apple")]),
                SEARCH_FORMAT,
                "instruments/?query=apple",
            ),
            (
                unit(Search, Index, None, &[("search", "spx")]),
                SEARCH_FORMAT,
                "indexes/",
            ),
            (
                unit(Search, Crypto, None, &[("search", "btc")]),
                SEARCH_FORMAT,
                "currency_pairs/",
            ),
            (
                unit(Instrument, Equity, Some("equity:AAPL"), &[]),
                INSTRUMENT_FORMAT,
                "instruments/?symbol=AAPL",
            ),
            (
                unit(Instrument, Crypto, Some("crypto:BTC/USD"), &[]),
                INSTRUMENT_FORMAT,
                "currency_pairs/",
            ),
            (
                Unit {
                    from: Some(at("2026-11-01T00:00:00Z")),
                    to: Some(at("2026-11-07T00:00:00Z")),
                    ..unit(DataProduct::News, Equity, Some("equity:AAPL"), &[])
                },
                NEWS_FORMAT,
                "feed/instrument/aapl-id/?size=10",
            ),
        ];
        let mut lives = Vec::new();
        for (ask, format, at) in reads {
            let (tmp, store) = fake::store();
            let (hub, _) = seated(&server, store.clone());
            let live = fake::serve_product(&hub, provider(), &ask, &store)
                .await
                .unwrap_or_else(|e| panic!("{at}: {e}"));
            let pull = the_pull(&store, ask.product);
            assert_eq!(pull.format.as_deref(), Some(format), "{at}");
            assert_eq!(pull.request, json!([{"op": "GET", "path": at}]), "{at}");
            let body = pull.body.expect("a body");
            let text = String::from_utf8(body.clone()).unwrap();
            for secret in SECRETS {
                assert!(
                    !text.contains(secret) && !pull.request.to_string().contains(secret),
                    "{at}: {secret}"
                );
            }
            let page: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(page["path"], at);
            assert!(page["body"].is_object(), "{at}: {page}");
            assert!(
                !live["rows"].as_array().expect("rows").is_empty(),
                "{at}: {live}"
            );
            lives.push((tmp, ask, format, Bytes::from(body), live));
        }
        drop(server);
        // What each read fills: agentic's mappers over web's bodies.
        let body = |i: usize| &lives[i].4;
        holds_read::<reference::fundamentals::Row>(Equity, Fundamentals, body(0));
        holds_read::<reference::earnings::Row>(Equity, Earnings, body(1));
        holds_read::<reference::search::Row>(Equity, Search, body(2));
        holds_read::<reference::search::Row>(Index, Search, body(3));
        holds_read::<reference::search::Row>(Crypto, Search, body(4));
        holds_read::<reference::instrument::Row>(Equity, Instrument, body(5));
        holds_read::<reference::instrument::Row>(Crypto, Instrument, body(6));
        holds_read::<reference::news::Row>(Equity, DataProduct::News, body(7));
        let details = |answered: &[(DataProduct, Value)]| {
            reads::reference_rows::details_of(answered, NOW / 1_000_000_000)
        };
        let from = |product, i: usize| (product, body(i).clone());
        holds(
            Equity,
            DataProduct::Details,
            &details(&[
                from(Instrument, 5),
                from(Fundamentals, 0),
                from(Earnings, 1),
            ]),
        );
        holds(
            Crypto,
            DataProduct::Details,
            &details(&[from(Instrument, 6)]),
        );
        // A now answer is stamped when parsed, so the stamps are not compared.
        let unstamped = |body: &Value| {
            let mut rows = body["rows"].clone();
            rows.as_array_mut()
                .into_iter()
                .flatten()
                .for_each(|row| row["ts_utc"] = Value::Null);
            rows
        };
        for (_tmp, ask, format, body, live) in &lives {
            let at = live["fetched_at_utc"].as_i64().expect("fetched");
            let replay = fake::parse(provider(), format, std::slice::from_ref(body), ask, at)
                .expect("the replay");
            assert_eq!(
                unstamped(&replay),
                unstamped(live),
                "{format} {:?}",
                ask.product
            );
        }
        let rows = |i: usize| &lives[i].4["rows"];
        assert_eq!(
            (&rows(0)[0]["symbol"], &rows(0)[0]["float"]),
            (&json!("AAPL"), &json!(1_000_000_000.0))
        );
        assert_eq!(
            (&rows(1)[0]["date"], &rows(1)[0]["eps_actual"]),
            (&json!("2026-10-30"), &json!("1.7500"))
        );
        assert_eq!(
            (&rows(2)[0]["symbol"], &rows(2)[0]["id"]),
            (&json!("AAPL"), &json!("aapl-id"))
        );
        assert_eq!(
            rows(3).as_array().map(Vec::len),
            Some(1),
            "SPX alone holds spx"
        );
        assert_eq!(rows(3)[0]["asset_type"], "market_index");
        assert_eq!(
            rows(4).as_array().map(Vec::len),
            Some(1),
            "BTC-USD alone holds btc"
        );
        assert_eq!(
            (&rows(5)[0]["tradable"], &rows(5)[0]["halted"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(
            (&rows(6)[0]["symbol"], &rows(6)[0]["tradable"]),
            (&json!("BTC-USD"), &json!(true))
        );
        assert_eq!(
            (&rows(7)[0]["id"], &rows(7)[0]["headline"]),
            (&json!("n1"), &json!("Apple ships"))
        );
    }

    /// `ask` read through the hub pinned to web, its rows.
    async fn got(server: &MockServer, g: taji_brokerage::Get) -> arrow::array::RecordBatch {
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(server, store);
        match hub.got(&g, &web()).await {
            Ok(taji_brokerage::Got::Rows(rows)) => rows,
            other => panic!("{:?}: {other:?}", g.product),
        }
    }

    /// The typed reads pinned to web: agentic's mappers over web's bodies, each
    /// row named web's where the schema names a provider.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_typed_reads_answer_rows_off_web() {
        use arrow::array::AsArray;
        let server = vendor().await;
        let now = taji_plugin::clock::now().as_second();
        let aapl = || vec!["equity:AAPL".parse().unwrap()];
        let ask = |product, items, words: &[(&str, &str)]| taji_brokerage::Get {
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            ..taji_brokerage::Get::new(product, items, now)
        };
        let float = got(
            &server,
            ask(DataProduct::Fundamentals, aapl(), &[("kind", "float")]),
        )
        .await;
        assert_eq!(float.num_rows(), 1);
        let earnings = got(&server, ask(DataProduct::Earnings, aapl(), &[])).await;
        assert_eq!(earnings.num_rows(), 1);
        let instrument = got(&server, ask(DataProduct::Instrument, aapl(), &[])).await;
        assert_eq!(instrument.num_rows(), 1);
        let halted = (instrument.column_by_name("halted").expect("halted"))
            .as_boolean()
            .value(0);
        assert!(!halted, "an empty halt reason is no halt");
        let pair = got(
            &server,
            ask(
                DataProduct::Instrument,
                vec!["crypto:BTC/USD".parse().unwrap()],
                &[],
            ),
        )
        .await;
        assert_eq!(pair.num_rows(), 1);
        let details = got(&server, ask(DataProduct::Details, aapl(), &[])).await;
        assert_eq!(details.num_rows(), 1);
        for (class, text, symbol) in [
            (InstrumentClass::Equity, "apple", "AAPL"),
            (InstrumentClass::Index, "spx", "$SPX"),
            (InstrumentClass::Crypto, "btc", "BTC-USD"),
        ] {
            let found = got(
                &server,
                taji_brokerage::Get {
                    class: Some(class),
                    ..ask(DataProduct::Search, Vec::new(), &[("search", text)])
                },
            )
            .await;
            assert_eq!(
                texts(&found, "symbol").first(),
                Some(&Some(symbol.to_string())),
                "{text}"
            );
            assert_eq!(
                texts(&found, "provider")[0],
                Some("robinhood-web".into()),
                "{text}"
            );
        }
    }

    fn texts(rows: &arrow::array::RecordBatch, name: &str) -> Vec<Option<String>> {
        use arrow::array::AsArray;
        (rows
            .column_by_name(name)
            .expect(name)
            .as_string::<i32>()
            .iter())
        .map(|v| v.map(str::to_string))
        .collect()
    }

    /// A point quote of each class, read as agentic's.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_point_quote_reads_each_class() {
        let server = vendor().await;
        get(&server, "/options/instruments/", &[("chain_symbol", "AAPL"), ("strike_price", "270.0000")], json!({
            "next": null, "results": [contract("2026-11-20", "call", 270), contract("2026-11-20", "call", 275)],
        })).await;
        option_snapshot(&server, "2026-11-20-call-270").await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let quoted = |item: &str| {
            let item: Subject = item.parse().unwrap();
            let (hub, rh) = (&hub, &rh);
            async move {
                quote(rh, &fake::cx(hub, provider()), &item, NOW)
                    .await
                    .unwrap_or_else(|e| panic!("{item}: {e}"))
            }
        };
        let equity = quoted("equity:AAPL").await;
        assert_eq!(equity.1.as_ref().expect("a print").price, d("100.5"));
        assert_eq!(
            equity.0.as_ref().expect("a book").bid_price,
            Some(d("100.4"))
        );
        let index = quoted("index:$SPX").await;
        assert_eq!(index.1.as_ref().expect("a value").price, d("6800.5"));
        let option = quoted("option:AAPL261120C00270000").await;
        assert_eq!(option.0.as_ref().expect("a book").bid_price, Some(d("2")));
        let crypto = quoted("crypto:BTC/USD").await;
        assert_eq!(
            crypto.0.as_ref().expect("a book").ask_price,
            Some(d("101000"))
        );

        // What each class fills, the point quote's pair and the socket's rows (the 2026-11-04
        // HAR's shape): an index quotes its value alone.
        use InstrumentClass::{Crypto, Equity, Future, Index, Option as Opt};
        let socket = |symbol: &str, class, book: bool| {
            let print = json!({"price": 100.05, "size": 5.0, "dayVolume": 1_000.0, "eventSymbol": symbol, "eventType": "Trade", "time": 1_800_000_000_000_i64});
            let quote = json!({"askPrice": 100.1, "askSize": 20.0, "askTime": 1_799_999_999_000_i64, "bidPrice": 100.0, "bidSize": 10.0, "bidTime": 1_799_999_998_000_i64, "eventSymbol": symbol, "eventType": "Quote"});
            let mut rows = vec![row_pair((symbol, class), &print, NOW)];
            if book {
                rows.push(row_pair((symbol, class), &quote, NOW));
            }
            rows
        };
        for (class, symbol, now) in [
            (Equity, "AAPL", Some(equity)),
            (Opt, ".SPXW261104C7690", Some(option)),
            (Crypto, "BTC/USD:CXBITS", Some(crypto)),
            (Future, "/MNQZ26:XCME", None),
            (Index, "SPX", Some(index)),
        ] {
            let mut rows = socket(symbol, class, class != Index);
            let prints: Vec<_> = rows.iter().filter_map(|pair| pair.1.clone()).collect();
            holds(class, DataProduct::Trades, &prints);
            rows.extend(now);
            holds(class, DataProduct::Quotes, &rows);
        }
    }

    /// A path the venue forbids passes to the next provider.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_forbidden_path_is_no_source() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 734_000,
            })))
            .mount(&server)
            .await;
        get(
            &server,
            "/instruments/",
            &[("symbol", "AAPL")],
            json!({"next": null, "results": [aapl_instrument()]}),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/fundamentals/aapl-id/"))
            .respond_with(ResponseTemplate::new(403).set_body_string("{}"))
            .mount(&server)
            .await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let ask = unit(
            DataProduct::Fundamentals,
            InstrumentClass::Equity,
            Some("equity:AAPL"),
            &[],
        );
        let refused = raw_read(&rh, &fake::cx(&hub, provider()), &ask)
            .await
            .expect("kept")
            .expect_err("forbidden");
        assert!(matches!(refused, VendorError::NoSource(_)), "{refused:?}");
    }

    /// A contract's id is read once: a second quote sends no second
    /// `options/instruments/`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_option_quote_reads_no_second_instrument() {
        let server = vendor().await;
        Mock::given(method("GET"))
            .and(path("/options/instruments/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next": null, "results": [contract("2026-11-20", "call", 270)],
            })))
            .expect(1)
            .mount(&server)
            .await;
        option_snapshot(&server, "2026-11-20-call-270").await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let item: Subject = "option:AAPL261120C00270000".parse().unwrap();
        for _ in 0..2 {
            let (book, _) = quote(&rh, &fake::cx(&hub, provider()), &item, NOW)
                .await
                .expect("quoted");
            assert_eq!(book.expect("a book").bid_price, Some(d("2")));
        }
    }

    /// A 429 holds web for its `Retry-After`: the read meanwhile answers the
    /// hold, unsent, for the hub to pass to the next provider.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_429_holds_web_and_the_next_read_answers_the_hold_unsent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 734_000,
            })))
            .mount(&server)
            .await;
        get(
            &server,
            "/instruments/",
            &[("symbol", "AAPL")],
            json!({"next": null, "results": [aapl_instrument()]}),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/quotes/"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
            .expect(1)
            .mount(&server)
            .await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let item: Subject = "equity:AAPL".parse().unwrap();
        for _ in 0..2 {
            let held = quote(&rh, &fake::cx(&hub, provider()), &item, NOW)
                .await
                .expect_err("held");
            assert!(
                matches!(held, VendorError::RateLimited { retry_after_ms } if retry_after_ms > 50_000),
                "{held:?}"
            );
        }
    }

    fn contract(date: &str, kind: &str, strike: u32) -> Value {
        json!({"id": format!("{date}-{kind}-{strike}"), "chain_id": "chain-aapl",
            "chain_symbol": "AAPL", "expiration_date": date,
            "strike_price": format!("{strike}.0000"), "type": kind, "state": "active",
            "tradability": "tradable", "trade_value_multiplier": "100.0000",
            "url": "https://x/", "rhs_tradability": "untradable",
            "min_ticks": {"above_tick": "0.10", "below_tick": "0.05", "cutoff_price": "3.00"}})
    }

    /// A chain's listing row as the web app's `options/chains/?ids=` states it.
    fn chain_listing(dates: &[&str]) -> Value {
        json!({"id": "chain-aapl", "symbol": "AAPL", "expiration_dates": dates,
            "trade_value_multiplier": "100.0000", "can_open_position": true,
            "settle_on_open": false, "cash_component": null,
            "min_ticks_multileg": {"above_tick": "0.01", "below_tick": "0.01", "cutoff_price": "3.00"}})
    }

    /// [`contract`]'s ladder and [`chain_listing`]'s net ladder, as a chain row states them.
    fn stated_ladders() -> Value {
        json!({"ticks": [{"from": "0", "increment": "0.05"}, {"from": "3", "increment": "0.1"}],
            "spread_ticks": [{"from": "0", "increment": "0.01"}]})
    }

    /// The web app's option snapshot of one contract id, asked once.
    async fn option_snapshot(server: &MockServer, id: &str) {
        Mock::given(method("GET"))
            .and(path("/marketdata/options/"))
            .and(query_param("ids", id))
            .and(query_param("include_all_sessions", "true"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"results": [option_quote(id, "2.0000")]})),
            )
            .mount(server)
            .await;
    }

    /// A flat `marketdata/options/` row, with the keys Robinhood's web API returns.
    fn option_quote(id: &str, bid: &str) -> Value {
        json!({"instrument_id": id, "bid_price": bid, "ask_price": "9.9000", "bid_size": 10,
            "ask_size": 12, "mark_price": "5.9500", "implied_volatility": "0.310000",
            "delta": "0.5100", "gamma": "0.0200", "theta": "-0.1000", "vega": "0.2000",
            "rho": "0.0100", "open_interest": 62, "volume": 3, "symbol": "AAPL",
            "occ_symbol": "AAPL  261120C00270000", "updated_at": "2026-11-05T16:00:00Z"})
    }

    /// The New York date `days` on from now.
    fn expiry(days: i64) -> String {
        taji_plugin::clock::now()
            .checked_add(jiff::SignedDuration::from_hours(24 * days))
            .unwrap()
            .in_tz("America/New_York")
            .unwrap()
            .date()
            .to_string()
    }

    /// A chain vendor: the spot, the listing off the instrument row's
    /// `tradable_chain_id` (the web app's `chains/?ids=`), each expiry's walk over
    /// two pages, its cursor page that expiry's alone as the vendor's `next`
    /// carries the walk's keys, and `quotes` for the quote chunks.
    async fn chain_vendor(dates: &[&str], quotes: ResponseTemplate) -> MockServer {
        let server = vendor().await;
        get(
            &server,
            "/options/chains/",
            &[("ids", "chain-aapl")],
            json!({"next": null, "results": [chain_listing(dates)]}),
        )
        .await;
        for date in dates {
            let next = format!(
                "{}/options/instruments/?chain_id=chain-aapl&cursor=c2&expiration_dates={date}&page_size=2000&state=active",
                server.uri()
            );
            // One walk per expiry, both types in the list (measured 2026-11-06).
            Mock::given(method("GET"))
                .and(path("/options/instruments/"))
                .and(query_param("chain_id", "chain-aapl"))
                .and(query_param("expiration_dates", *date))
                .and(query_param("page_size", "2000"))
                .and(query_param("state", "active"))
                .and(query_param_is_missing("type"))
                .and(query_param_is_missing("cursor"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "next": next, "results": [
                        contract(date, "call", 270), contract(date, "put", 270)]})))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/options/instruments/"))
                .and(query_param("cursor", "c2"))
                .and(query_param("expiration_dates", *date))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "next": null, "results": [contract(date, "call", 275)]})))
                .expect(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/marketdata/options/"))
            .and(query_param("include_all_sessions", "true"))
            .respond_with(quotes)
            .mount(&server)
            .await;
        server
    }

    fn quoted(dates: &[&str]) -> ResponseTemplate {
        let rows: Vec<Value> = dates
            .iter()
            .flat_map(|d| {
                [
                    option_quote(&format!("{d}-call-270"), "2.0000"),
                    option_quote(&format!("{d}-call-275"), "1.0000"),
                    option_quote(&format!("{d}-put-270"), "3.0000"),
                ]
            })
            .collect();
        ResponseTemplate::new(200).set_body_json(json!({"results": rows}))
    }

    fn chain_unit() -> Unit {
        unit(
            DataProduct::Chains,
            InstrumentClass::Option,
            Some("equity:AAPL"),
            &[],
        )
    }

    /// A chain over the four reads (listing, both kinds' contracts, quotes and
    /// spot): every contract quoted and the spot priced; its pull replays to the
    /// live answer with the vendor gone.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chain_joins_each_contract_to_its_quote_and_replays() {
        let (near, far) = (expiry(14), expiry(21));
        let dates = [near.as_str(), far.as_str()];
        let server = chain_vendor(&dates, quoted(&dates)).await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        let ask = chain_unit();
        let live = fake::serve_product(&hub, provider(), &ask, &store)
            .await
            .expect("a chain");
        drop(server);
        let rows = live["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 6, "both expiries, three contracts each: {live}");
        assert!(
            rows.iter()
                .all(|row| !row["bid"].is_null() && !row["ask"].is_null()),
            "{live}"
        );
        let ladders = stated_ladders();
        assert!(
            rows.iter().all(|row| {
                (&row["facts"]["ticks"], &row["facts"]["spread_ticks"])
                    == (&ladders["ticks"], &ladders["spread_ticks"])
            }),
            "{live}"
        );
        assert_eq!(
            live["spot"].to_string().trim_matches('"'),
            "100.5",
            "{live}"
        );
        assert_eq!(live["provider"], "robinhood-web", "{live}");
        let pull = the_pull(&store, DataProduct::Chains);
        assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
        let text = String::from_utf8(pull.body.clone().unwrap()).unwrap();
        for secret in SECRETS {
            assert!(
                !text.contains(secret) && !pull.request.to_string().contains(secret),
                "{secret}"
            );
        }
        let at = serde_json::from_value::<jiff::Timestamp>(live["ts"].clone())
            .unwrap()
            .as_second();
        let mut replay = fake::parse(provider(), CHAINS_FORMAT, &[Bytes::from(text)], &ask, at)
            .expect("the replay");
        replay["source"] = live["source"].clone();
        replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
        assert_eq!(replay, live);
    }

    /// An option's `instrument` is its contract's: its ladder off `min_ticks`, its net's off its
    /// chain's `min_ticks_multileg`, and its multiplier; its pull replays with the vendor gone.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_options_instrument_states_its_ladders_and_replays() {
        let server = vendor().await;
        get(
            &server,
            "/options/instruments/",
            &[("chain_symbol", "AAPL"), ("strike_price", "270.0000")],
            json!({"next": null, "results": [
                contract("2026-11-20", "put", 270), contract("2026-11-20", "call", 270)]}),
        )
        .await;
        get(
            &server,
            "/options/chains/",
            &[("ids", "chain-aapl")],
            json!({"next": null, "results": [chain_listing(&["2026-11-20"])]}),
        )
        .await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        let ask = unit(
            DataProduct::Instrument,
            InstrumentClass::Option,
            Some("option:AAPL261120C00270000"),
            &[],
        );
        let live = fake::serve_product(&hub, provider(), &ask, &store)
            .await
            .expect("an instrument");
        drop(server);
        let mut facts = stated_ladders();
        facts["multiplier"] = json!("100.0");
        let row = &live["rows"][0];
        assert_eq!(live["rows"].as_array().map(Vec::len), Some(1), "{live}");
        assert_eq!(
            (&row["symbol"], &row["facts"], &row["tradable"]),
            (&json!("AAPL261120C00270000"), &facts, &json!(true)),
            "{live}"
        );
        let pull = the_pull(&store, DataProduct::Instrument);
        assert_eq!(pull.format.as_deref(), Some(INSTRUMENT_FORMAT));
        assert_eq!(
            pull.request,
            json!([
                {"op": "GET", "path": "options/instruments/?chain_symbol=AAPL&expiration_dates=2026-11-20&strike_price=270.0000&type=call&state=active"},
                {"op": "GET", "path": "options/chains/?ids=chain-aapl"},
            ])
        );
        let body = Bytes::from(pull.body.expect("a body"));
        let at = live["fetched_at_utc"].as_i64().expect("fetched");
        let mut replay =
            fake::parse(provider(), INSTRUMENT_FORMAT, &[body], &ask, at).expect("the replay");
        replay["rows"][0]["ts_utc"] = row["ts_utc"].clone();
        assert_eq!(replay["rows"], live["rows"]);
        holds_read::<reference::instrument::Row>(
            InstrumentClass::Option,
            DataProduct::Instrument,
            &live,
        );
    }

    /// A contract the chain read joins to its quote, and a live chain's contract with four rows
    /// shaped as the 2026-12-03 HAR's folded in, fill what Robinhood states of an option: Taji's table
    /// facts are the kernel's, put under them after.
    #[test]
    fn a_chain_row_fills_what_facts_declares() {
        let page = |path: &str, body: Value| tool_data(&json!({"path": path, "body": body}), 0);
        let date = "2026-11-20";
        let (contracts, _) = market::decode_option_instruments(&page(
            "options/instruments/",
            json!({"next": null, "results": [contract(date, "call", 270)]}),
        ))
        .unwrap();
        let quotes = market::decode_option_quotes(&page(
            "marketdata/options/",
            json!({"results": [option_quote(&format!("{date}-call-270"), "2.0000")]}),
        ))
        .unwrap();
        let listed = market::decode_option_chains(&page(
            "options/chains/",
            json!({"next": null, "results": [chain_listing(&[date])]}),
        ))
        .unwrap();
        let contracts = market::join_listing(contracts, &listed);
        let mut rows: Vec<ChainRow> = market::join_chain(contracts, &quotes, 0)
            .iter()
            .filter_map(|joined| chain::contract_row("AAPL", joined))
            .collect();
        let mut row = chain::contract_row(
            "SPX",
            &json!({"expiration_date": "2026-12-08", "type": "call", "chain_symbol": "SPXW",
                "strike": 7410, "multiplier": 100, "tradability": "tradable"}),
        )
        .unwrap();
        let symbol = ".SPXW261208C7410";
        for md in [
            json!({"askPrice": 41.0, "askSize": "NaN", "askTime": 0, "bidPrice": 40.0, "bidSize": "NaN", "bidTime": 0, "eventSymbol": symbol, "eventType": "Quote"}),
            json!({"delta": 0.5, "eventSymbol": symbol, "eventType": "Greeks", "gamma": 0.004, "volatility": 0.25, "rho": 0.5, "theta": -4.0, "time": 1_800_000_001_000_i64, "vega": 3.0}),
            json!({"price": 40.5, "dayVolume": 1000.0, "eventSymbol": symbol, "eventType": "Trade", "time": 1_799_999_998_000_i64}),
            json!({"dayClosePrice": 40.5, "eventSymbol": symbol, "eventType": "Summary", "openInterest": 100}),
        ] {
            fold(&mut row, &md, 0);
        }
        rows.push(row);
        holds(InstrumentClass::Option, DataProduct::Chains, &rows);
    }

    /// A quote chunk the venue refuses: every contract still answers, unquoted.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_quote_chunk_leaves_its_contracts_unquoted() {
        let near = expiry(14);
        let server = chain_vendor(&[&near], ResponseTemplate::new(400).set_body_string("{}")).await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        let live = fake::serve_product(&hub, provider(), &chain_unit(), &store)
            .await
            .expect("a chain");
        let rows = live["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 3, "{live}");
        assert!(rows.iter().all(|row| row["bid"].is_null()), "{live}");
    }

    /// One point quote of `item` on a fresh vendor: its pair and every `GET`.
    async fn snapshot(item: &str) -> (Pair, Vec<(String, Vec<(String, String)>)>) {
        let server = vendor().await;
        get(
            &server,
            "/options/instruments/",
            &[("chain_symbol", "AAPL"), ("strike_price", "270.0000")],
            json!({
                "next": null, "results": [contract("2026-11-20", "call", 270)],
            }),
        )
        .await;
        option_snapshot(&server, "2026-11-20-call-270").await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let item: Subject = item.parse().unwrap();
        let pair = quote(&rh, &fake::cx(&hub, provider()), &item, NOW)
            .await
            .expect("quoted");
        (pair, gets(&server).await)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_equity_now_quote_asks_the_web_apps_snapshot_by_instrument_id() {
        let ((book, trade), sent) = snapshot("equity:AAPL").await;
        assert_eq!(
            sent,
            [
                asked("/instruments/", &[("symbol", "AAPL")]),
                asked(
                    "/marketdata/quotes/",
                    &[
                        ("bounds", "24_5"),
                        ("ids", "aapl-id"),
                        ("include_inactive", "true")
                    ]
                ),
            ]
        );
        assert_eq!(trade.expect("a print").price, d("100.5"));
        assert_eq!(book.expect("a book").bid_price, Some(d("100.4")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_equity_id_is_read_once_for_the_process() {
        let server = vendor().await;
        let (_tmp, store) = fake::store();
        let (hub, rh) = seated(&server, store);
        let item: Subject = "equity:AAPL".parse().unwrap();
        for _ in 0..2 {
            quote(&rh, &fake::cx(&hub, provider()), &item, NOW)
                .await
                .expect("quoted");
        }
        let lookups = (gets(&server).await.into_iter())
            .filter(|(at, _)| at == "/instruments/")
            .count();
        assert_eq!(lookups, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_option_now_quote_asks_the_web_apps_snapshot() {
        let ((book, _), sent) = snapshot("option:AAPL261120C00270000").await;
        assert_eq!(
            sent.last(),
            Some(&asked(
                "/marketdata/options/",
                &[
                    ("ids", "2026-11-20-call-270"),
                    ("include_all_sessions", "true")
                ]
            ))
        );
        assert_eq!(sent.len(), 2, "the contract lookup, then the snapshot");
        assert_eq!(book.expect("a book").bid_price, Some(d("2")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crypto_now_quote_asks_the_web_apps_snapshot() {
        let ((book, _), sent) = snapshot("crypto:BTC/USD").await;
        assert_eq!(
            sent.last(),
            Some(&asked(
                "/marketdata/forex/quotes/",
                &[("ids", "btc-id"), ("routing_group", "fee")]
            ))
        );
        assert_eq!(sent.len(), 2, "the pair listing, then the snapshot");
        assert_eq!(book.expect("a book").ask_price, Some(d("101000")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_index_now_quote_reads_the_measured_body_alone() {
        let ((_, value), sent) = snapshot("index:$SPX").await;
        assert_eq!(
            sent.last(),
            Some(&asked(
                "/marketdata/indexes/values/v1/",
                &[("ids", "spx-id")]
            ))
        );
        assert_eq!(value.expect("a value").price, d("6800.5"));
        // A body of any other shape is no quote.
        for body in [
            json!({"status": "SUCCESS", "data": {"symbol": "SPX", "value": "1.0",
                "venue_timestamp": "2026-11-05T20:00:00Z"}}),
            json!({"results": [{"symbol": "SPX", "value": "1.0",
                "venue_timestamp": "2026-11-05T20:00:00Z"}]}),
        ] {
            let page = json!({"path": "marketdata/indexes/values/v1/?ids=spx-id", "body": body});
            let data = tool_data(&page, 0);
            assert_eq!(data["quotes"], json!([]), "{page}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fundamentals_and_earnings_ask_by_instrument_id_after_one_lookup() {
        let server = vendor().await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        for product in [DataProduct::Fundamentals, DataProduct::Earnings] {
            let ask = unit(product, InstrumentClass::Equity, Some("equity:AAPL"), &[]);
            fake::serve_product(&hub, provider(), &ask, &store)
                .await
                .expect("answered");
        }
        assert_eq!(
            gets(&server).await,
            [
                asked("/instruments/", &[("symbol", "AAPL")]),
                asked(
                    "/marketdata/fundamentals/aapl-id/",
                    &[("include_inactive", "true")]
                ),
                asked(
                    "/marketdata/earnings/",
                    &[("instrument", "/instruments/aapl-id/")]
                ),
            ]
        );
    }

    /// The measured bodies decode to the rows the old paths' bodies did.
    #[test]
    fn the_measured_bodies_decode_to_the_rows_the_old_paths_did() {
        let page =
            |path: &str, body: Value| Bytes::from(json!({"path": path, "body": body}).to_string());
        let ask = |product| unit(product, InstrumentClass::Equity, Some("equity:AAPL"), &[]);
        let now = 1_793_860_000;

        // Quote: every measured key beside the keys the old body held.
        let measured = json!({"ask_price": "100.6000", "ask_size": 200, "venue_ask_time": "2026-11-05T16:00:02Z",
            "bid_price": "100.4000", "bid_size": 100, "venue_bid_time": "2026-11-05T16:00:01Z",
            "last_trade_price": "100.5000", "venue_last_trade_time": "2026-11-05T16:00:00Z",
            "last_extended_hours_trade_price": "100.7000", "last_non_reg_trade_price": null,
            "venue_last_non_reg_trade_time": null, "previous_close": "98.0000",
            "adjusted_previous_close": "98.0000", "previous_close_date": "2026-11-04",
            "symbol": "AAPL", "trading_halted": false, "has_traded": true,
            "last_trade_price_source": "consolidated", "last_non_reg_trade_price_source": null,
            "updated_at": "2026-11-05T16:00:02Z", "instrument": "https://x/instruments/aapl-id/",
            "instrument_id": "aapl-id", "state": "active"});
        assert_eq!(
            market::equity_quote_row(&measured).unwrap(),
            market::equity_quote_row(&equity_quote()["results"][0]).unwrap()
        );

        // Fundamentals: the old body was `results` rows naming the symbol.
        let one = fundamentals_body();
        let mut old_row = one.clone();
        old_row["symbol"] = "AAPL".into();
        let parsed = parse(
            FUNDAMENTALS_FORMAT,
            &[page(
                "marketdata/fundamentals/aapl-id/?include_inactive=true",
                one,
            )],
            &ask(DataProduct::Fundamentals),
            now,
        )
        .unwrap();
        let old = market::decode_fundamentals(&json!({"results": [old_row]}), now).unwrap();
        assert_eq!(parsed["rows"], json!(old));

        // Earnings: the measured `report.time` and `call` beside the old keys.
        let row = |extra: bool| {
            let mut row = json!({"symbol": "AAPL", "instrument": "https://x/instruments/aapl-id/",
                "year": 2026, "quarter": 4, "eps": {"estimate": "1.5000", "actual": "1.7500"},
                "report": {"date": "2026-10-30", "timing": "pm", "verified": true}, "call": null});
            if extra {
                row["report"]["time"] = "16:30:00".into();
                row["call"] = json!({"broadcast_url": "https://x/", "replay_url": null});
            }
            json!({"next": null, "results": [row]})
        };
        let earnings = |body| {
            parse(
                EARNINGS_FORMAT,
                &[page(
                    "marketdata/earnings/?instrument=%2Finstruments%2Faapl-id%2F",
                    body,
                )],
                &ask(DataProduct::Earnings),
                now,
            )
            .unwrap()["rows"]
                .clone()
        };
        assert_eq!(earnings(row(true)), earnings(row(false)));
    }

    /// An instrument is read by id wherever the id is held.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_instrument_is_read_by_ids_once_the_id_is_held() {
        let server = vendor().await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        let ask = unit(
            DataProduct::Instrument,
            InstrumentClass::Equity,
            Some("equity:AAPL"),
            &[],
        );
        let tradable = |live: &Value| live["rows"][0]["tradable"].clone();
        let first = fake::serve_product(&hub, provider(), &ask, &store)
            .await
            .expect("by symbol");
        let again = Unit {
            refresh: true,
            ..ask
        };
        let second = fake::serve_product(&hub, provider(), &again, &store)
            .await
            .expect("by ids");
        assert_eq!(
            gets(&server).await,
            [
                asked("/instruments/", &[("symbol", "AAPL")]),
                asked(
                    "/instruments/",
                    &[("active_instruments_only", "false"), ("ids", "aapl-id")]
                ),
            ]
        );
        assert_eq!(tradable(&first), json!(true));
        assert_eq!(tradable(&second), json!(true));
    }

    /// One walk per expiry, calls and puts in the one list; the web app's snapshot
    /// of the underlying and of each quote chunk.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chain_asks_one_contracts_walk_per_expiry_and_the_web_apps_snapshots() {
        let (near, far) = (expiry(14), expiry(21));
        let dates = [near.as_str(), far.as_str()];
        let server = chain_vendor(&dates, quoted(&dates)).await;
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(&server, store.clone());
        let live = fake::serve_product(&hub, provider(), &chain_unit(), &store)
            .await
            .expect("a chain");
        let sent = gets(&server).await;
        let at = |path: &str| -> Vec<&Vec<(String, String)>> {
            (sent.iter())
                .filter(|(p, _)| p == path)
                .map(|(_, q)| q)
                .collect()
        };
        let walks = at("/options/instruments/");
        assert_eq!(
            walks.len(),
            2 * dates.len(),
            "a first page and a cursor page each"
        );
        assert!(
            walks
                .iter()
                .all(|q| !q.iter().any(|(key, _)| key == "type")),
            "{walks:?}"
        );
        assert_eq!(
            at("/marketdata/quotes/"),
            [&asked(
                "",
                &[
                    ("bounds", "24_5"),
                    ("ids", "aapl-id"),
                    ("include_inactive", "true")
                ]
            )
            .1]
        );
        assert!(at("/quotes/").is_empty());
        let rows = live["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 6, "calls and puts of both expiries: {live}");
    }

    fn news_ask(from: &str, to: &str, limit: Option<usize>) -> Unit {
        Unit {
            from: Some(at(from)),
            to: Some(at(to)),
            limit,
            ..unit(
                DataProduct::News,
                InstrumentClass::Equity,
                Some("equity:AAPL"),
                &[],
            )
        }
    }

    /// A feed server holding `pages`: page `i` names page `i + 1` as its `next`,
    /// the last none; a page past them repeats the last.
    async fn dora(pages: Vec<Vec<Value>>) -> MockServer {
        let server = vendor().await;
        let n = pages.len();
        for (i, stories) in pages.into_iter().enumerate() {
            let next = (i + 1 < n).then(|| {
                format!(
                    "{}/feed/instrument/aapl-id/?cursor=c{}",
                    server.uri(),
                    i + 1
                )
            });
            let mut mock = Mock::given(method("GET")).and(path("/feed/instrument/aapl-id/"));
            mock = if i == 0 {
                mock.and(query_param_is_missing("cursor"))
            } else {
                mock.and(query_param("cursor", format!("c{i}")))
            };
            mock.respond_with(ResponseTemplate::new(200).set_body_json(feed(stories, next)))
                .mount(&server)
                .await;
        }
        server
    }

    async fn feeds_read(server: &MockServer) -> usize {
        (gets(server).await.into_iter())
            .filter(|(at, _)| at == "/feed/instrument/aapl-id/")
            .count()
    }

    async fn news_of(server: &MockServer, ask: &Unit) -> Value {
        let (_tmp, store) = fake::store();
        let (hub, _) = seated(server, store.clone());
        fake::serve_product(&hub, provider(), ask, &store)
            .await
            .expect("news")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn news_maps_a_story_to_the_hubs_row() {
        let server = dora(vec![two_stories()]).await;
        let live = news_of(
            &server,
            &news_ask("2026-11-01T00:00:00Z", "2026-11-07T00:00:00Z", None),
        )
        .await;
        let sent = gets(&server).await;
        assert_eq!(
            sent.last(),
            Some(&asked("/feed/instrument/aapl-id/", &[("size", "10")]))
        );
        let rows = news_rows(&live, 0);
        assert_eq!(rows.len(), 2, "{live}");
        let (apple, chips) = (&rows[0], &rows[1]);
        assert_eq!(
            (apple.id.as_str(), apple.headline.as_str()),
            ("n1", "Apple ships")
        );
        assert_eq!(apple.summary.as_deref(), Some("Apple ships, in brief"));
        assert_eq!(apple.url.as_deref(), Some("https://x/n1"));
        assert_eq!(apple.source.as_deref(), Some("Reuters"));
        assert_eq!(apple.published_utc, at("2026-11-05T14:00:00Z"));
        assert_eq!(apple.symbols, ["AAPL"]);
        // A story naming no symbol has none, whatever its URLs say; a
        // fraction rounds the second up.
        assert!(chips.symbols.is_empty(), "{chips:?}");
        assert_eq!(chips.published_utc, at("2026-11-04T09:30:01Z"));
        reference::news::to_batch(&rows).expect("the hub's row");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn news_outside_the_span_is_not_the_reads() {
        let server = dora(vec![two_stories()]).await;
        let live = news_of(
            &server,
            &news_ask("2026-11-05T00:00:00Z", "2026-11-07T00:00:00Z", None),
        )
        .await;
        assert_eq!(live["rows"].as_array().map(Vec::len), Some(1), "{live}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn news_paging_stops_at_ten_pages() {
        let page = |i: usize| {
            vec![story(
                &format!("n{i}"),
                "t",
                "2026-11-05T14:00:00Z",
                json!([]),
            )]
        };
        let server = dora((0..12).map(page).collect()).await;
        let live = news_of(
            &server,
            &news_ask("2026-11-01T00:00:00Z", "2026-11-07T00:00:00Z", None),
        )
        .await;
        let feeds = (gets(&server).await.into_iter())
            .filter(|(at, _)| at == "/feed/instrument/aapl-id/")
            .count();
        assert_eq!(feeds, 10);
        assert_eq!(live["rows"].as_array().map(Vec::len), Some(10), "{live}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn news_paging_stops_at_the_spans_start_and_at_the_limit() {
        let page = |i: usize, at: &str| vec![story(&format!("n{i}"), "t", at, json!([]))];
        let pages = || {
            vec![
                page(0, "2026-11-05T14:00:00Z"),
                page(1, "2026-11-03T14:00:00Z"),
                page(2, "2026-10-01T14:00:00Z"),
                page(3, "2026-09-01T14:00:00Z"),
            ]
        };
        // The third page holds the first story before the span's start.
        let server = dora(pages()).await;
        let ask = news_ask("2026-11-02T00:00:00Z", "2026-11-07T00:00:00Z", None);
        let live = news_of(&server, &ask).await;
        assert_eq!(feeds_read(&server).await, 3);
        assert_eq!(live["rows"].as_array().map(Vec::len), Some(2), "{live}");
        // A limit of one is met on page 1.
        let server = dora(pages()).await;
        let ask = news_ask("2026-11-02T00:00:00Z", "2026-11-07T00:00:00Z", Some(1));
        news_of(&server, &ask).await;
        assert_eq!(feeds_read(&server).await, 1);
    }

    #[test]
    fn the_reads_gain_equity_news_history() {
        assert!(READS.contains(&(InstrumentClass::Equity, DataProduct::News, Span::History)));
    }
}

mod proved {
    use taji_plugin::vendor::brokerage::data_request::Access;
    use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
    use taji_plugin::vendor::{Env, Host, Warm};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// A host that holds one login for the source's seat to read.
    struct Holds(Mutex<Option<Login>>);

    impl Host for Holds {
        fn gate(&self, id: &str) -> Result<Arc<plugin::Gate>, VendorError> {
            Err(VendorError::NoSource(id.into()))
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
        fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
            lock(&self.0).clone()
        }
    }

    fn login(device: &str) -> Login {
        let pair = [(DEVICE_TOKEN, device), (REFRESH_TOKEN, "refresh-1")];
        let identity = [DEVICE_TOKEN, REFRESH_TOKEN];
        taji_brokerage::egress::harness::fixed(FACTS.id, &identity, &pair).1
    }

    async fn vendor() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-1", "refresh_token": "refresh-2",
                "expires_in": 734_000, "token_type": "Bearer",
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/token/v1/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "SUCCESS",
                "data": {"status": "SUCCESS", "data": {
                    "token": "dx-token", "wss_url": "ws://127.0.0.1:9/",
                    "expiration": "2026-11-05T00:00:00Z", "ttl_ms": "14400000", "dxfeed_id": "x",
                }},
            })))
            .mount(&server)
            .await;
        server
    }

    /// A sign-in the vendor accepted but the vault refused to store is not
    /// the login the host admitted: its proved client is dropped at the next
    /// seat, which builds a new client on the host's login. The login the
    /// check ran on, once admitted, is seated on the proved client.
    #[tokio::test]
    async fn a_proved_client_seats_only_on_its_own_login() {
        let server = vendor().await;
        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        let (checked, stored) = (login("device-a"), login("device-b"));
        let host = Arc::new(Holds(Mutex::new(Some(stored.clone()))));
        let dyn_host: Arc<dyn Host> = host.clone();
        let cx = Cx::hub(
            Arc::downgrade(&dyn_host),
            tokio::runtime::Handle::current(),
            FACTS.id,
        );

        let (verdict, _) = web.check(&checked).await.expect("a check");
        assert_eq!(verdict, KeyVerdict::Accepted);
        web.seat(&cx).expect("seated");
        assert!(lock(&web.proved).is_none(), "taken by the seat");
        assert_eq!(web.client().unwrap().login().id(), stored.id());

        web.check(&checked).await.expect("a check");
        let proved = lock(&web.proved).clone().expect("proved");
        *lock(&host.0) = Some(checked.clone());
        web.seat(&cx).expect("seated");
        assert!(Arc::ptr_eq(&web.client().unwrap(), &proved));
    }

    use std::collections::BTreeMap;
    use taji_brokerage::egress::{Egress, Grant, Keep};
    use zeroize::Zeroizing;

    /// Models the vault's `keep_captured`: only named records persist;
    /// `"check"` rotations never touch the named record.
    #[derive(Default)]
    struct KeepRecords {
        records: Mutex<BTreeMap<String, (String, String)>>,
        seen: Mutex<Vec<(String, String)>>,
    }

    impl KeepRecords {
        fn seed(&self, record: &str, refresh: &str, device: &str) {
            lock(&self.records).insert(record.into(), (refresh.into(), device.into()));
        }

        fn get(&self, record: &str) -> Option<(String, String)> {
            lock(&self.records).get(record).cloned()
        }

        fn seen(&self) -> Vec<(String, String)> {
            lock(&self.seen).clone()
        }
    }

    impl Keep for KeepRecords {
        fn keep(
            &self,
            _: &str,
            record: &str,
            fields: &[(String, Zeroizing<String>)],
            _: &[(String, Zeroizing<String>)],
        ) -> bool {
            for (name, value) in fields {
                if name == REFRESH_TOKEN {
                    lock(&self.seen).push((record.to_owned(), value.to_string()));
                }
            }
            let mut records = lock(&self.records);
            let Some(entry) = records.get_mut(record) else {
                return true;
            };
            for (name, value) in fields {
                match name.as_str() {
                    REFRESH_TOKEN => entry.0 = value.to_string(),
                    DEVICE_TOKEN => entry.1 = value.to_string(),
                    _ => {}
                }
            }
            true
        }
    }

    fn admit_pair(egress: &Egress, record: &str, refresh: &str, device: &str) -> Login {
        egress.admit(Grant {
            plugin: FACTS.id,
            record,
            identity: &[DEVICE_TOKEN, REFRESH_TOKEN],
            fields: vec![
                (DEVICE_TOKEN, Zeroizing::new(device.to_owned())),
                (REFRESH_TOKEN, Zeroizing::new(refresh.to_owned())),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        })
    }

    fn granted(refresh: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "access-1",
            "refresh_token": refresh,
            "expires_in": 734_000,
            "token_type": "Bearer",
        }))
    }

    fn md_token() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "status": "SUCCESS",
            "data": {"status": "SUCCESS", "data": {
                "token": "dx-token",
                "wss_url": "ws://127.0.0.1:9/",
                "expiration": "2026-11-05T00:00:00Z",
                "ttl_ms": "14400000",
                "dxfeed_id": "x",
            }},
        }))
    }

    async fn vendor_with(grant: ResponseTemplate, md: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(grant)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/token/v1/"))
            .respond_with(md)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn a_proved_pair_seals_its_rotated_token() {
        let records = Arc::new(KeepRecords::default());
        let egress = Egress::keeping(records.clone());
        let server = vendor_with(granted("refresh-2"), md_token()).await;
        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        let check_login = admit_pair(&egress, "check", "refresh-1", "device-1");
        let (verdict, _) = web.check(&check_login).await.expect("a check");
        assert_eq!(verdict, KeyVerdict::Accepted);
        assert!(lock(&web.proved).is_some());
        assert_eq!(records.seen(), [("check".into(), "refresh-2".into())]);
        assert_eq!(records.get(FACTS.id), None);
    }

    #[tokio::test]
    async fn a_spent_pair_is_refused_and_seals_nothing() {
        let records = Arc::new(KeepRecords::default());
        let egress = Egress::keeping(records.clone());
        let spent = ResponseTemplate::new(401).set_body_string(r#"{"error":"invalid_grant"}"#);
        let server = vendor_with(spent, md_token()).await;
        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        let check_login = admit_pair(&egress, "check", "refresh-1", "device-1");
        let (verdict, _) = web.check(&check_login).await.expect("a check");
        assert!(matches!(verdict, KeyVerdict::Refused(_)), "{verdict:?}");
        assert!(lock(&web.proved).is_none());
        assert!(records.seen().is_empty());
        assert_eq!(records.get(FACTS.id), None);
    }

    #[tokio::test]
    async fn a_pair_refused_after_its_grant_leaves_no_record() {
        let records = Arc::new(KeepRecords::default());
        let egress = Egress::keeping(records.clone());
        let server = vendor_with(granted("refresh-2"), ResponseTemplate::new(403)).await;
        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        let check_login = admit_pair(&egress, "check", "refresh-1", "device-1");
        let (verdict, _) = web.check(&check_login).await.expect("a check");
        assert!(matches!(verdict, KeyVerdict::Refused(_)), "{verdict:?}");
        assert!(lock(&web.proved).is_none());
        assert_eq!(
            records.get(FACTS.id),
            None,
            "the rotated token left the vault"
        );
    }

    #[tokio::test]
    async fn a_relink_refused_after_its_grant_keeps_the_older_pair() {
        let records = Arc::new(KeepRecords::default());
        records.seed(FACTS.id, "refresh-0", "device-0");
        let egress = Egress::keeping(records.clone());
        let older = admit_pair(&egress, FACTS.id, "refresh-0", "device-0");
        let host = Arc::new(Holds(Mutex::new(Some(older.clone()))));
        let dyn_host: Arc<dyn Host> = host;
        let cx = Cx::hub(
            Arc::downgrade(&dyn_host),
            tokio::runtime::Handle::current(),
            FACTS.id,
        );
        let server = vendor_with(granted("refresh-2"), ResponseTemplate::new(403)).await;
        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        web.seat(&cx).expect("seated");

        let check_login = admit_pair(&egress, "check", "refresh-1", "device-1");
        let (verdict, _) = web.check(&check_login).await.expect("a check");
        assert!(matches!(verdict, KeyVerdict::Refused(_)), "{verdict:?}");
        assert!(lock(&web.proved).is_none());
        assert_eq!(
            records.get(FACTS.id),
            Some(("refresh-0".into(), "device-0".into()))
        );
        assert_eq!(
            egress.login(FACTS.id, FACTS.id).map(|l| l.id().clone()),
            Some(older.id().clone())
        );
        assert_eq!(web.client().unwrap().login().id(), older.id());
    }

    #[tokio::test]
    async fn a_rotation_landed_before_a_relinks_refusal_is_kept() {
        let records = Arc::new(KeepRecords::default());
        records.seed(FACTS.id, "refresh-0", "device-0");
        let egress = Egress::keeping(records.clone());
        let older_login = admit_pair(&egress, FACTS.id, "refresh-0", "device-0");

        let older_server = vendor_with(granted("refresh-0b"), md_token()).await;
        let older_client = WebClient::new(older_login)
            .expect("older client")
            .at(&older_server.uri(), "ws://127.0.0.1:9/");

        let (hit_tx, hit_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let hit_tx = Mutex::new(Some(hit_tx));
        let done_rx = Mutex::new(done_rx);

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(granted("refresh-2"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/token/v1/"))
            .respond_with(move |_: &wiremock::Request| {
                if let Some(tx) = lock(&hit_tx).take() {
                    let _ = tx.send(());
                }
                let _ = lock(&done_rx).recv();
                ResponseTemplate::new(403)
            })
            .mount(&server)
            .await;

        let web = RobinhoodWeb::at(&server.uri(), "ws://127.0.0.1:9/");
        let check_login = admit_pair(&egress, "check", "refresh-1", "device-1");
        let rotate = async {
            hit_rx.await.expect("md token hit");
            older_client.stream_token().await.expect("older rotation");
            let _ = done_tx.send(());
        };
        let ((verdict, _), ()) = tokio::join!(
            async { web.check(&check_login).await.expect("a check") },
            rotate
        );
        assert!(matches!(verdict, KeyVerdict::Refused(_)), "{verdict:?}");
        assert!(lock(&web.proved).is_none());
        assert_eq!(
            records.get(FACTS.id),
            Some(("refresh-0b".into(), "device-0".into()))
        );
    }
}

/// A `statistics` ask of `$SPX`, now.
fn spx_statistics() -> Unit {
    Unit {
        product: DataProduct::Statistics,
        class: InstrumentClass::Index,
        asked: Some("index:$SPX".parse().unwrap()),
        from: None,
        to: None,
        limit: None,
        words: Default::default(),
        refresh: false,
    }
}

/// `page`, `{optstat, candles}`, parsed for `ask` at `at` and mapped first seen then.
fn statistics_for(ask: &Unit, page: &Value, at: i64) -> Vec<reference::statistics::Row> {
    let pages = [Bytes::from(page.to_string())];
    let body = parse(STATISTICS_FORMAT, &pages, ask, at).unwrap();
    statistics_rows(&body, at)
}

fn statistics_of(page: &Value, at: i64) -> Vec<reference::statistics::Row> {
    statistics_for(&spx_statistics(), page, at)
}

/// An `optstat` row shaped as the SPX option page's, its figures made up.
fn spx_optstat() -> Value {
    json!({"eventSymbol": "SPX{type=optstat}", "eventType": "Configuration", "attachment": {
        "iv": 0.2, "hv": 0.25, "putVolume": 2000.0, "callVolume": 1000.0,
        "putCallRatio": 2.0, "vwap": "NaN", "ivPercentile": 50.0,
        "52wIVHigh": 0.4, "52wIVLow": 0.1, "52wHVHigh": 0.35,
        "52wHVLow": 0.05, "putBelowBidFrac": 0.2, "perDeltaPut": [],
    }})
}

/// An `optstat` row is eight statistics, each stamped and initiated
/// when seen; a `"NaN"` figure is no row.
#[test]
fn an_optstat_row_is_its_eight_statistics() {
    use reference::Stat;
    const AT: i64 = 1_796_400_000;
    let rows = statistics_of(&json!({"optstat": spx_optstat(), "candles": []}), AT);
    let figures: Vec<(Option<Stat>, Option<Decimal>)> =
        rows.iter().map(|row| (row.stat, row.price)).collect();
    assert_eq!(
        figures,
        [
            (Stat::Iv, "0.2"),
            (Stat::Hv, "0.25"),
            (Stat::IvPercentile, "50"),
            (Stat::IvHigh52w, "0.4"),
            (Stat::IvLow52w, "0.1"),
            (Stat::CallVolume, "1000"),
            (Stat::PutVolume, "2000"),
            (Stat::PutCallVolume, "2"),
        ]
        .map(|(stat, figure)| (Some(stat), Some(d(figure))))
    );
    let at = AT * 1_000_000_000;
    assert!(
        rows.iter()
            .all(|row| (row.symbol.as_str(), row.ts_event, row.ts_init) == ("$SPX", at, at))
    );
    holds(
        InstrumentClass::Index,
        DataProduct::Statistics,
        &[rows.clone(), live_day("SPX", true)].concat(),
    );
    let mut nan = spx_optstat();
    nan["attachment"]["hv"] = json!("NaN");
    let rows = statistics_of(&json!({"optstat": nan, "candles": []}), AT);
    assert_eq!(rows.len(), 7);
    assert!(!rows.iter().any(|row| row.stat == Some(Stat::Hv)));
    assert!(statistics_of(&json!({"optstat": null, "candles": []}), AT).is_empty());
}

/// A daily candle's `impVolatility` is its session's `iv`, stamped at the
/// session's UTC midnight and initiated once the session's New York day has
/// ended; `"NaN"` is no row.
#[test]
fn a_daily_candles_iv_is_its_sessions_row() {
    use reference::Stat;
    let second = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_second();
    let (dec_2, dec_3) = (
        second("2026-12-02T00:00:00Z"),
        second("2026-12-03T00:00:00Z"),
    );
    let candle = |time: i64, iv: Value| {
        json!({"eventSymbol": "SPX{=d,a=m}", "eventType": "Candle", "time": time * 1000,
            "close": 100.0, "impVolatility": iv, "openInterest": "NaN"})
    };
    let page = json!({"optstat": null, "candles": [candle(dec_2, json!(0.25)), candle(dec_3, json!("NaN"))]});
    let seen = second("2026-12-04T15:00:00Z");
    let rows = statistics_of(&page, seen);
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}")
    };
    assert_eq!(
        (row.stat, row.price, row.symbol.as_str()),
        (Some(Stat::Iv), Some(d("0.25")), "$SPX")
    );
    assert_eq!(row.ts_event, dec_2 * 1_000_000_000);
    assert_eq!(
        row.ts_init,
        second("2026-12-03T05:00:00Z") * 1_000_000_000,
        "midnight in New York after the session"
    );

    // An equity's `optstat` states what an index's does.
    let spy = Unit {
        class: InstrumentClass::Equity,
        asked: Some("equity:SPY".parse().unwrap()),
        ..spx_statistics()
    };
    let mut optstat = spx_optstat();
    optstat["eventSymbol"] = json!("SPY{type=optstat}");
    let page = json!({"optstat": optstat, "candles": [
        {"eventSymbol": "SPY{=d,a=m}", "eventType": "Candle", "time": dec_2 * 1000,
         "close": 100.0, "impVolatility": 0.3, "openInterest": "NaN"}]});
    holds(
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &[statistics_for(&spy, &page, seen), live_day("SPY", true)].concat(),
    );
}

const DAY: i64 = 86_400 * 1_000_000_000;
const SESSION: i64 = 20_800;

/// A `Summary` row shaped as dxFeed's, its figures made up.
fn summary(symbol: &str, close_type: Value) -> Value {
    json!({"eventSymbol": symbol, "eventType": "Summary", "dayId": SESSION,
        "dayOpenPrice": 100.5, "dayHighPrice": 103.25, "dayLowPrice": 99.75,
        "dayClosePrice": 102.0, "dayClosePriceType": close_type,
        "prevDayClosePrice": 100.0, "prevDayVolume": 1000.0, "openInterest": "NaN"})
}

fn underlying(symbol: &str) -> Value {
    json!({"eventSymbol": symbol, "eventType": "Underlying", "callVolume": 1200.0,
        "putVolume": 1500.0, "time": 1_800_000_000_000_i64, "volatility": 0.17})
}

fn series(symbol: &str, expiration: Value) -> Value {
    json!({"eventSymbol": symbol, "eventType": "Series", "expiration": expiration, "volatility": 0.19})
}

/// What an underlying's three live kinds map to at `NOW`: a `Summary` (its
/// close `FINAL` or not), an `Underlying` and a `Series`.
fn live_day(symbol: &str, last: bool) -> Vec<reference::statistics::Row> {
    let close = if last {
        json!("FINAL")
    } else {
        json!("INDICATIVE")
    };
    [
        summary(symbol, close),
        underlying(symbol),
        series(symbol, json!(SESSION + 7)),
    ]
    .iter()
    .flat_map(|md| live_statistics_rows(symbol, md, NOW))
    .collect()
}

fn figures(rows: &[reference::statistics::Row]) -> Vec<(reference::Stat, Decimal)> {
    rows.iter()
        .map(|row| (row.stat.unwrap(), row.price.unwrap()))
        .collect()
}

/// A `Summary` is its open, high and low, each naming the session `dayId`
/// gives, and its close only once `FINAL`.
#[test]
fn a_summary_is_the_days_figures_and_its_close_only_once_final() {
    use reference::Stat::{Close, High, Low, Open};
    let rows = live_statistics_rows("SPY", &summary("SPY", json!("FINAL")), NOW);
    assert_eq!(
        figures(&rows),
        [
            (Open, d("100.5")),
            (High, d("103.25")),
            (Low, d("99.75")),
            (Close, d("102")),
        ]
    );
    for row in &rows {
        assert_eq!(
            (row.symbol.as_str(), row.ts_event, row.ts_init, row.ts_ref),
            ("SPY", NOW, NOW, Some(SESSION * DAY))
        );
        assert_eq!((row.quantity, row.provider.as_deref()), (None, None));
    }
    for close_type in [
        json!("INDICATIVE"),
        json!("PRELIMINARY"),
        json!("REGULAR"),
        json!(null),
        json!("final"),
    ] {
        let rows = live_statistics_rows("SPY", &summary("SPY", close_type.clone()), NOW);
        assert_eq!(rows.len(), 3, "a close typed {close_type}");
        assert!(rows.iter().all(|row| row.stat != Some(Close)));
    }
    let mut untyped = summary("SPY", json!(null));
    untyped.as_object_mut().unwrap().remove("dayClosePriceType");
    assert_eq!(live_statistics_rows("SPY", &untyped, NOW).len(), 3);
}

/// A `Summary` with no `dayId` states no day figure, never a date of the plugin's own.
#[test]
fn a_summary_with_no_day_id_is_no_row() {
    for id in [json!("NaN"), json!(0), json!(-1), json!(null)] {
        let mut md = summary("SPY", json!("FINAL"));
        md["dayId"] = id;
        assert!(live_statistics_rows("SPY", &md, NOW).is_empty());
    }
    let mut md = summary("SPY", json!("FINAL"));
    md.as_object_mut().unwrap().remove("dayId");
    assert!(live_statistics_rows("SPY", &md, NOW).is_empty());
}

/// A `NaN` day price is no row; the day's other figures stay.
#[test]
fn a_nan_day_figure_is_no_row_and_the_others_stay() {
    use reference::Stat::{High, Low};
    let mut md = summary("SPY", json!("FINAL"));
    md["dayOpenPrice"] = json!("NaN");
    md["dayClosePrice"] = json!("NaN");
    assert_eq!(
        figures(&live_statistics_rows("SPY", &md, NOW)),
        [(High, d("103.25")), (Low, d("99.75"))]
    );
}

/// An `Underlying` is the underlying's `iv` and the day's call and put volume
/// at its `time`, no `ts_ref`; with no `time` it is stamped when seen.
#[test]
fn an_underlying_is_its_iv_and_the_days_volumes() {
    use reference::Stat::{CallVolume, Iv, PutVolume};
    let rows = live_statistics_rows("SPX", &underlying("SPX"), NOW);
    assert_eq!(
        figures(&rows),
        [
            (Iv, d("0.17")),
            (CallVolume, d("1200")),
            (PutVolume, d("1500"))
        ]
    );
    assert!(rows.iter().all(|row| {
        (row.ts_event, row.ts_init, row.ts_ref) == (1_800_000_000_000_000_000, NOW, None)
    }));
    let mut md = underlying("SPX");
    md["time"] = json!(0);
    md["volatility"] = json!("NaN");
    let rows = live_statistics_rows("SPX", &md, NOW);
    assert_eq!(
        figures(&rows),
        [(CallVolume, d("1200")), (PutVolume, d("1500"))]
    );
    assert!(rows.iter().all(|row| row.ts_event == NOW));
}

/// A `Series` is its expiration's `expiry_iv`, `ts_ref` that expiration's UTC
/// midnight; no `expiration` is no row.
#[test]
fn a_series_is_its_expirations_iv() {
    let rows = live_statistics_rows("SPX", &series("SPX", json!(SESSION + 7)), NOW);
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}")
    };
    assert_eq!(
        (row.stat, row.price, row.ts_event, row.ts_ref),
        (
            Some(reference::Stat::ExpiryIv),
            Some(d("0.19")),
            NOW,
            Some((SESSION + 7) * DAY)
        )
    );
    for expiration in [json!("NaN"), json!(null), json!(0)] {
        assert!(live_statistics_rows("SPX", &series("SPX", expiration), NOW).is_empty());
    }
    let mut md = series("SPX", json!(1));
    md.as_object_mut().unwrap().remove("expiration");
    assert!(live_statistics_rows("SPX", &md, NOW).is_empty());
}

/// Any other kind states no statistic.
#[test]
fn another_kind_is_no_statistic() {
    let greeks = json!({"eventSymbol": "SPX", "eventType": "Greeks", "volatility": 0.2});
    assert!(live_statistics_rows("SPX", &greeks, NOW).is_empty());
    assert!(live_statistics_rows("SPX", &json!({"volatility": 0.2}), NOW).is_empty());
}

/// An option's and a future's live statistics are their `Summary`'s day
/// figures, and their fills are the day's four.
#[test]
fn a_contracts_statistics_are_its_summarys_day_figures() {
    for (class, symbol) in [
        (InstrumentClass::Option, ".SPXW261208C7410"),
        (InstrumentClass::Future, "/MNQZ26:XCME"),
    ] {
        let rows = live_statistics_rows(symbol, &summary(symbol, json!("FINAL")), NOW);
        holds(class, DataProduct::Statistics, &rows);
        assert_eq!(
            statistics_feeds(class),
            Some([Feed::Summary].as_slice()),
            "{class:?}"
        );
    }
    assert_eq!(
        statistics_feeds(InstrumentClass::Equity),
        Some([Feed::Summary, Feed::Underlying, Feed::Series].as_slice())
    );
    assert_eq!(statistics_feeds(InstrumentClass::Crypto), None);
}

/// With the window on: keyless, live 1m equity, crypto and front future bars alone, one symbol, no host; a seat on no
/// login is a window stream, live and kept, and starts nothing; the switch on starts the window once, down with its
/// Reopen until ready; off, it is not down. No hub: facts are admitted once per id per process, and every other test
/// here admits [`FACTS`].
#[tokio::test]
async fn a_windowed_source_seats_keyless_reads_live_equity_bars_and_runs_while_switched_on() {
    use std::sync::atomic::Ordering;

    let launch = Arc::new(crate::tests::Unanswered::default());
    let dir = tempfile::tempdir().unwrap();
    let web = RobinhoodWeb::windowed(crate::tests::shared(&launch, dir.path()));
    let facts = web.facts();
    assert_eq!(facts.seat, taji_plugin::vendor::Seat::Keyless);
    assert_eq!(
        facts.reads,
        [
            (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
            (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
            (InstrumentClass::Future, DataProduct::Bars, Span::Live),
        ]
    );
    assert_eq!(facts.capacity, [(DataProduct::Bars, 1)]);
    assert!(web.hosts().is_empty());
    assert_eq!(web.down(), None);
    assert!(web.reopens());

    let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
    for _ in 0..2 {
        let seated = web.seat(&cx).expect("a seat on no login");
        assert!(seated.history.is_none() && seated.live.is_some() && seated.kept);
    }
    assert!(lock(&web.seated).is_none(), "no login's stream");
    assert!(web.rate_limits().is_empty() && !web.expired());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        launch.starts.load(Ordering::SeqCst),
        0,
        "a seat starts nothing"
    );

    web.switch(&cx, true);
    web.switch(&cx, true);
    let starting = Some("Robinhood's window is starting");
    assert_eq!(web.down().map(|down| down.reason).as_deref(), starting);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(launch.starts.load(Ordering::SeqCst), 1, "one window");
    assert_eq!(web.down().map(|down| down.reason).as_deref(), starting);
    web.switch(&cx, false);
    assert_eq!(web.down(), None);
}

#[test]
fn the_default_source_is_never_down_and_has_no_reopen() {
    let web = RobinhoodWeb::default();
    assert!(std::ptr::eq(web.facts(), &FACTS));
    assert_eq!(web.down(), None);
    assert!(!web.reopens());
}

/// With the window off the source does not reopen, so `link/data/reopen` answers it 409 `not_reopenable`; on, a
/// reopen lets the window's sidecar start again.
#[test]
fn reopen_with_the_window_off_is_409() {
    use std::sync::atomic::Ordering;

    let launch = Arc::new(crate::tests::Unanswered::default());
    let off = RobinhoodWeb::default();
    assert!(!off.reopens());
    off.reopen();

    let dir = tempfile::tempdir().unwrap();
    let on = RobinhoodWeb::windowed(crate::tests::shared(&launch, dir.path()));
    assert!(on.reopens());
    assert_eq!(launch.anew.load(Ordering::SeqCst), 0);
    on.reopen();
    assert_eq!(
        launch.anew.load(Ordering::SeqCst),
        1,
        "an off sidecar may start again"
    );
}
