//! Yahoo's stored non-bars products over a worker answering `yahoo.py`'s calls:
//! each pull's raw answer, the worker's JSON, and a rebuild that answers the same
//! JSON with no worker call. No yfinance call, no network, no Python.

use std::future::Ready;

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass};

use super::super::products::serve_read;
use super::super::store::Store;
use super::super::{Hub, tests::store as a_store};
use super::*;

/// 2024-01-02, a Tuesday, at UTC midnight.
const JAN_2: i64 = 1_704_153_600;
const DAY: i64 = 86_400;
/// An offering is read from now on: a span in the future.
const JAN_1_2100: i64 = 4_102_444_800;

/// What `yahoo.py`'s functions answer, of the shapes it documents.
fn answer(name: &str, args: &[Value]) -> Value {
    let symbol = || args[0].as_str().expect("a symbol");
    let symbols = || -> Vec<&str> {
        (args[0].as_array().expect("symbols").iter())
            .map(|s| s.as_str().expect("a symbol"))
            .collect()
    };
    let zone = |s: &str| (s != "ZZZZ").then_some("America/New_York");
    match name {
        "info" => (symbols().into_iter())
            .map(|s| {
                json!({"symbol": s, "float_shares": 15_000_000_000.0, "quote_type": "EQUITY",
                "time_zone": zone(s)})
            })
            .collect(),
        "listings" => (symbols().into_iter())
            .map(|s| {
                json!({"symbol": s, "quote_type": "EQUITY", "exchange": "NMS",
                "exchange_name": "NasdaqGS", "currency": "USD", "market_state": "REGULAR",
                "front": null, "tradeable": false, "time_zone": zone(s),
                "first_trade_utc": 345_479_400, "expire_utc": null})
            })
            .collect(),
        "search" => json!([
            {"symbol": "AAPL", "kind": "EQUITY", "name": "Apple Inc.", "exchange": "NASDAQ"},
            {"symbol": "SPY", "kind": "ETF", "name": "SPDR S&P 500", "exchange": "NYSEArca"},
            {"symbol": "AAPL.TO", "kind": "EQUITY", "name": "Apple CDR", "exchange": "Toronto"}
        ]),
        "screen" => json!([
            {"symbol": "UP", "quote_type": "EQUITY", "name": "Up Inc", "last": 2.5, "change": 0.5,
             "change_pct": 25.0, "volume": 1000.0, "market_cap": 9_000_000.0, "exchange": "NMS"},
            {"symbol": "DN", "quote_type": null, "name": null, "last": 1.0, "change": -1.0,
             "change_pct": -50.0, "volume": 10.0, "market_cap": null, "exchange": "NYQ"}
        ]),
        "actions" => json!({"dividends": [{"day": "2024-01-03", "amount": 0.24}],
            "splits": [{"day": "2024-01-05", "ratio": 4.0}], "currency": "USD"}),
        "earnings" => json!([
            {"day": "2024-01-04", "timing": "amc", "revenue_estimate": 120_000_000_000.0,
             "estimate": 2.1, "actual": 2.18},
            {"day": "2023-11-02", "timing": "amc", "revenue_estimate": null,
             "estimate": 1.39, "actual": 1.46}
        ]),
        "calendar" => calendar(args),
        "open_interest" => json!(1234),
        "statements" if ["ZZZZ", "NOSTMT"].contains(&symbol()) => {
            json!({"annual": [], "quarterly": [], "currency": null})
        }
        "statements" => {
            let period =
                |end: &str| json!({"end": end, "lines": {"TotalRevenue": 383_285_000_000.0}});
            json!({"annual": [period("2023-09-30")], "quarterly": [period("2023-12-31")],
                "currency": "USD"})
        }
        "shorts" => json!({"shares": 100_000_000.0, "day": "2023-12-29",
            "prior_shares": 90_000_000.0, "prior_day": "2023-11-30", "days_to_cover": 1.5,
            "percent_of_float": 0.007}),
        "analyst" => json!({
            "target": {"current": 190.0, "high": 250.0, "low": 150.0, "mean": 200.0, "median": 205.0},
            "ratings": [{"period": "0m", "strong_buy": 10, "buy": 20, "hold": 15, "sell": 1,
                "strong_sell": 0}],
            "changes": [{"day": "2024-01-03", "firm": "Acme", "to_grade": "Buy",
                "from_grade": "Hold", "action": "up", "target_action": "Raises", "target": 210.0,
                "prior_target": 190.0}]
        }),
        "news" => json!([{"id": "u1", "title": "Apple ships", "publisher": "Wire",
            "url": "https://x.test/a", "time": 1_704_250_000, "kind": "STORY", "image_url": null,
            "symbols": ["AAPL", "^GSPC"]}]),
        other => panic!("yahoo.{other} is not stubbed"),
    }
}

/// One page of `calendar(kind, start, end, offset, limit)`: its row count and
/// rows. 2024-01-02 holds a full page and one row over; every other day one row.
fn calendar(args: &[Value]) -> Value {
    let (kind, start) = (args[0].as_str().expect("a kind"), &args[1]);
    let at = |i: usize| usize::try_from(args[i].as_u64().expect("a count")).expect("a count");
    let (offset, limit) = (at(3), at(4));
    let rows: Vec<Value> = match kind {
        "earnings" => {
            let names = if start == "2024-01-02" { 101 } else { 1 };
            // Three letters of ABCDEFGHIJ in their order, AAA first.
            let name = |n: usize| -> String {
                [n / 100, n / 10 % 10, n % 10]
                    .map(|d| char::from(b'A' + u8::try_from(d).expect("a digit")))
                    .iter()
                    .collect()
            };
            (offset..names.min(offset + limit))
                .map(|n| {
                    json!([name(n), {"day": start, "timing": "bmo", "estimate": 1.0,
                        "actual": null}])
                })
                .collect()
        }
        "splits" if start == "2024-01-03" => {
            vec![json!(["ABC", {"day": start, "old": 2.0, "new": 3.0}])]
        }
        "splits" => Vec::new(),
        _ => vec![json!(["ACME", {"company": "Acme", "exchange": "Nasdaq",
            "filed": "2023-12-01", "amended": null, "listing": start, "price_low": 10.0,
            "price_high": 12.0, "offer_price": null, "shares": 1_000_000.0, "currency": "USD",
            "deal_type": "Expected"}])],
    };
    json!([rows.len(), rows])
}

/// A hub over `store` with Yahoo seated on a client over [`answer`].
async fn seated(store: &Store) -> Arc<Hub> {
    let client = super::yahoo_answering(answer);
    crate::hub::tests::yahoo_hub(client, tokio::runtime::Handle::current(), store.clone())
}

fn unit(
    product: DataProduct,
    class: InstrumentClass,
    symbol: Option<&str>,
    span: Option<(i64, i64)>,
    words: &[(&str, &str)],
) -> Unit {
    Unit {
        product,
        class,
        asked: symbol.map(|s| Subject::of_row(class, s).expect("an item")),
        from: span.map(|s| s.0),
        to: span.map(|s| s.1),
        limit: None,
        words: words
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// Every stored Yahoo product, with the format its pull holds, and the
/// calls it makes.
fn stored_asks() -> Vec<(&'static str, usize, Unit)> {
    use DataProduct as P;
    use InstrumentClass as C;
    let week = Some((JAN_2, JAN_2 + 7 * DAY));
    let two_days = Some((JAN_2, JAN_2 + 2 * DAY));
    let aapl = Some("AAPL");
    let kind = |kind| unit(P::Fundamentals, C::Equity, aapl, None, &[("kind", kind)]);
    vec![
        (
            taji_yahoo::SEARCH_FORMAT,
            1,
            unit(P::Search, C::Equity, None, None, &[("search", "Apple")]),
        ),
        (
            taji_yahoo::SCREENER_FORMAT,
            1,
            unit(P::Screener, C::Equity, None, None, &[]),
        ),
        (
            taji_yahoo::INSTRUMENT_FORMAT,
            1,
            unit(P::Instrument, C::Equity, aapl, None, &[]),
        ),
        (taji_yahoo::FUNDAMENTALS_FORMAT, 1, kind("income")),
        (taji_yahoo::FUNDAMENTALS_FORMAT, 1, kind("float")),
        (taji_yahoo::FUNDAMENTALS_FORMAT, 1, kind("short_interest")),
        (taji_yahoo::FUNDAMENTALS_FORMAT, 1, kind("analyst")),
        (
            taji_yahoo::STATISTICS_FORMAT,
            1,
            unit(P::Statistics, C::Future, Some("ESZ26"), None, &[]),
        ),
        (
            taji_yahoo::NEWS_FORMAT,
            1,
            unit(P::News, C::Equity, aapl, None, &[]),
        ),
        (
            taji_yahoo::EARNINGS_FORMAT,
            2,
            unit(P::Earnings, C::Equity, aapl, week, &[]),
        ),
        (
            taji_yahoo::EARNINGS_FORMAT,
            3,
            unit(P::Earnings, C::Equity, None, two_days, &[]),
        ),
        (
            taji_yahoo::CORPORATE_ACTIONS_FORMAT,
            1,
            unit(P::CorporateActions, C::Equity, aapl, week, &[]),
        ),
        (
            taji_yahoo::CORPORATE_ACTIONS_FORMAT,
            2,
            unit(P::CorporateActions, C::Equity, None, two_days, &[]),
        ),
        (
            taji_yahoo::IPOS_FORMAT,
            2,
            unit(
                P::Ipos,
                C::Equity,
                None,
                Some((JAN_1_2100, JAN_1_2100 + 2 * DAY)),
                &[],
            ),
        ),
    ]
}

/// What the store alone answers `ask`: the worker would not be asked.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_yahoo::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// Each pull: `format`, the worker's JSON in `body` a document per call, `request`
/// its calls and no secret.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_yahoo_product_keeps_its_raw_answer() {
    let (_tmp, store) = a_store();
    let hub = seated(&store).await;
    for (format, calls, ask) in stored_asks() {
        let before = store.pull_rows().expect("the log").len();
        hub.serve_product(taji_yahoo::provider(), &ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        let rows = store.pull_rows().expect("the log");
        // A range's write logs a free pull of its tail beside the vendor's.
        let vendors: Vec<_> = rows[before..]
            .iter()
            .filter(|row| row.ask["local"] != true)
            .collect();
        let [pull] = vendors.as_slice() else {
            panic!("one pull of {ask:?}: {vendors:?}")
        };
        assert_eq!(pull.format.as_deref(), Some(format), "{ask:?}");
        assert_eq!(pull.status, "ok", "{ask:?}");
        let body = pull.body.as_deref().expect("a body");
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        let documents = serde_json::Deserializer::from_slice(body)
            .into_iter::<Value>()
            .count();
        assert_eq!(documents, calls, "{ask:?}: one document a call");
        assert_eq!(
            pull.request.as_array().map(Vec::len),
            Some(calls),
            "{ask:?}"
        );
        assert_eq!(pull.request[0]["method"], "yfinance", "{ask:?}");
        let request = pull.request.to_string().to_lowercase();
        for secret in ["authorization", "cookie", "crumb", "token", "key"] {
            assert!(!request.contains(secret), "{request}");
        }
    }
}

/// The first life of [`a_rebuild_answers_every_product_from_the_log`]: what the
/// store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn products_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let hub = rt.block_on(seated(&store));
    let asks = stored_asks();
    for (_, _, ask) in &asks {
        rt.block_on(hub.serve_product(taji_yahoo::provider(), ask, &store))
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
    }
    store.settled().expect("landed");
    let now = taji_types::clock::now().as_second();
    let read: Vec<Value> = asks
        .iter()
        .map(|(_, _, ask)| from_the_store(ask, &store, now))
        .collect();
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"now": now, "read": read}).to_string(),
    )
    .expect("written");
}

/// Delete everything derived, reopen, and read with a vendor that panics and no
/// client seated: every product answers the JSON it answered, byte for byte, its
/// pulls clean.
#[test]
fn a_rebuild_answers_every_product_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::raw_yahoo_products::products_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read)
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&read).expect("the first life's"))
            .expect("json");
    let now = before["now"].as_i64().expect("its instant");
    let store = Store::new(root);
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors: Vec<Option<String>> = errors
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("errors");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    let asks = stored_asks();
    assert_eq!(errors.len(), asks.len(), "{errors:?}");
    let was = before["read"].as_array().expect("its reads");
    assert_eq!(was.len(), asks.len());
    for (i, (_, _, ask)) in asks.iter().enumerate() {
        let again = from_the_store(ask, &store, now);
        assert_ne!(again, Value::Null, "{ask:?}");
        assert_eq!(was[i].to_string(), again.to_string(), "{ask:?}");
    }
    // The market's earnings: a full page and one over on the first day, one on the next.
    let market = asks
        .iter()
        .position(|(f, _, a)| *f == taji_yahoo::EARNINGS_FORMAT && a.asked.is_none())
        .expect("the market's earnings");
    assert_eq!(was[market]["rows"].as_array().map(Vec::len), Some(102));
    let offerings = asks
        .iter()
        .position(|(f, ..)| *f == taji_yahoo::IPOS_FORMAT)
        .expect("the offerings");
    assert_eq!(was[offerings]["rows"].as_array().map(Vec::len), Some(2));
}

/// A symbol Yahoo does not list is refused as `NotListed`, and a statement it
/// states none of for a listed one as `NoSource`, before the pull keeps an answer.
#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_symbol_is_refused_before_it_is_kept() {
    let (_tmp, store) = a_store();
    let hub = seated(&store).await;
    let instrument = unit(
        DataProduct::Instrument,
        InstrumentClass::Equity,
        Some("ZZZZ"),
        None,
        &[],
    );
    let refused = hub
        .serve_product(taji_yahoo::provider(), &instrument, &store)
        .await
        .expect_err("not listed");
    assert!(
        matches!(refused, TradingError::NotListed { .. }),
        "{refused:?}"
    );
    let statement = |symbol| {
        unit(
            DataProduct::Fundamentals,
            InstrumentClass::Equity,
            Some(symbol),
            None,
            &[("kind", "income")],
        )
    };
    let refused = hub
        .serve_product(taji_yahoo::provider(), &statement("ZZZZ"), &store)
        .await
        .expect_err("not listed");
    assert!(
        matches!(refused, TradingError::NotListed { .. }),
        "{refused:?}"
    );
    let refused = hub
        .serve_product(taji_yahoo::provider(), &statement("NOSTMT"), &store)
        .await
        .expect_err("no statement");
    assert!(matches!(refused, TradingError::NoSource(_)), "{refused:?}");
    let rows = store.pull_rows().expect("the log");
    assert!(rows.iter().all(|row| row.body.is_none()), "{rows:?}");
}
