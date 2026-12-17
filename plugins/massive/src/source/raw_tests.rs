//! Massive's stored products keep their raw answer and an open replays it.

use std::future::Ready;
use std::sync::Arc;

use serde_json::{Value, json};
use taji_brokerage::egress::harness::fixed;
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use taji_plugin::vendor::Source;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;
use taji_trading::hub::Hub;
use taji_trading::hub::fake::serve_read;
use taji_trading::hub::fake::{self, store as a_store};
use taji_trading::hub::store::Store;

const KEY: &str = "mk-PRODUCTKEY-0000";
/// 2024-01-02, a Tuesday, at UTC midnight.
const JAN_2: i64 = 1_704_153_600;
const DAY: i64 = 86_400;
/// An offering is read from now on: a span in the future, 2100-01-01.
const JAN_1_2100: i64 = 4_102_444_800;

fn story(n: i64, at: i64) -> Value {
    let published = jiff::Timestamp::from_second(at)
        .expect("a time")
        .to_string();
    json!({"id": n.to_string(), "title": format!("story {n}"), "published_utc": published,
           "tickers": ["AAPL"], "publisher": {"name": "p"}, "article_url": "https://x.test"})
}

/// A vendor on loopback serving every product the store keeps off Massive,
/// every page behind the bearer header. Paged reads hand out a `next_url`, the
/// dividends' naming the key as the vendor's own sometimes does.
async fn vendor(now: i64) -> MockServer {
    let server = MockServer::start().await;
    let get = |at: &str| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
    };
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let ns = |s: i64| s * 1_000_000_000;
    get("/v3/reference/tickers")
        .and(query_param("search", "AAP"))
        .respond_with(ok(
            json!({"results": [{"ticker": "AAPL", "name": "Apple Inc."}]}),
        ))
        .mount(&server)
        .await;
    get("/v3/reference/tickers/AAPL")
        .respond_with(ok(json!({"results": {"ticker": "AAPL", "active": true}})))
        .mount(&server)
        .await;
    get("/v3/reference/options/contracts/O:SPY261218C00300000")
        .respond_with(ok(
            json!({"results": {"ticker": "O:SPY261218C00300000", "shares_per_contract": 100}}),
        ))
        .mount(&server)
        .await;
    get("/futures/v1/contracts")
        .and(query_param("product_code", "ES"))
        .respond_with(ok(json!({"results": []})))
        .mount(&server)
        .await;
    get("/futures/v1/products")
        .respond_with(ok(
            json!({"results": [{"name": "E-mini S&P 500", "product_code": "ES"}]}),
        ))
        .mount(&server)
        .await;
    get("/futures/v1/contracts")
        .and(query_param("ticker", "MNQZ6"))
        .respond_with(ok(json!({"results": [{"ticker": "MNQZ6", "active": true,
            "trade_tick_size": 0.25, "min_order_quantity": 1, "max_order_quantity": 100}]})))
        .mount(&server)
        .await;
    get("/futures/v1/market-status")
        .respond_with(ok(json!({"results": [
            {"timestamp": "2024-01-02T14:00:00Z", "market_event": "open", "product_code": "MNQ"}
        ]})))
        .mount(&server)
        .await;
    get("/v3/snapshot/options/SPY/O:SPY261218C00650000")
        .respond_with(ok(
            json!({"results": {"open_interest": 1234, "last_quote": {"last_updated": ns(JAN_2)}}}),
        ))
        .mount(&server)
        .await;
    get("/futures/v1/aggs/ESZ6")
        .respond_with(ok(json!({"results": [
            {"session_end_date": "2024-01-03", "settlement_price": 4_800.0}
        ]})))
        .mount(&server)
        .await;
    get("/stocks/v1/dividends")
        .and(query_param("cursor", "d2"))
        .respond_with(ok(json!({"results": [
            {"ticker": "AAPL", "ex_dividend_date": "2024-01-04", "cash_amount": 0.25}
        ]})))
        .with_priority(1)
        .mount(&server)
        .await;
    get("/stocks/v1/dividends")
        .respond_with(ok(json!({
            "results": [{"ticker": "AAPL", "ex_dividend_date": "2024-01-03", "cash_amount": 0.24}],
            "next_url": format!("https://api.massive.com/stocks/v1/dividends?cursor=d2&apiKey={KEY}"),
        })))
        .mount(&server)
        .await;
    get("/stocks/v1/splits")
        .respond_with(ok(json!({"results": [
            {"ticker": "AAPL", "execution_date": "2024-01-05", "split_from": 1, "split_to": 4}
        ]})))
        .mount(&server)
        .await;
    get("/vX/reference/tickers/AAPL/events")
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"status": "NOT_FOUND"})))
        .mount(&server)
        .await;
    get("/v2/reference/news")
        .and(query_param("cursor", "n2"))
        .respond_with(ok(
            json!({"results": [story(2, JAN_2 + 7_200), story(3, now - 60)]}),
        ))
        .with_priority(1)
        .mount(&server)
        .await;
    get("/v2/reference/news")
        .respond_with(ok(json!({
            "results": [story(1, JAN_2 + 3_600)],
            "next_url": "https://api.massive.com/v2/reference/news?cursor=n2",
        })))
        .mount(&server)
        .await;
    get("/stocks/financials/v1/income-statements")
        .respond_with(ok(json!({"results": [
            {"tickers": ["AAPL"], "period_end": "2023-12-31", "timeframe": "quarterly",
             "filing_date": "2024-02-01", "revenue": 1}
        ]})))
        .mount(&server)
        .await;
    get("/benzinga/v1/earnings")
        .respond_with(ok(
            json!({"results": [{"ticker": "AAPL", "date": "2024-02-01"}]}),
        ))
        .mount(&server)
        .await;
    get("/v2/snapshot/locale/us/markets/stocks/gainers")
        .respond_with(ok(
            json!({"tickers": [{"ticker": "UP", "updated": ns(JAN_2)}]}),
        ))
        .mount(&server)
        .await;
    get("/vX/reference/ipos")
        .respond_with(ok(json!({"results": [
            {"ticker": "NEW", "listing_date": "2100-01-10", "ipo_status": "history"},
            {"ticker": "LATE", "listing_date": "2100-03-10", "ipo_status": "pending"},
        ]})))
        .mount(&server)
        .await;
    get("/v3/snapshot/indices")
        .respond_with(ok(
            json!({"results": [{"ticker": "I:SPX", "last_updated": ns(JAN_2)}]}),
        ))
        .mount(&server)
        .await;
    server
}

/// The sources, Massive's client dialing `base`.
fn seated(base: &str) -> Vec<Arc<dyn Source>> {
    let massive = super::Massive::default();
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    massive.seat_client(crate::MassiveClient::new(login, base));
    vec![Arc::new(massive)]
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

/// Every Massive product the store keeps through `source_read`, each with the
/// format its pull holds.
fn stored_asks(now: i64) -> Vec<(&'static str, Unit)> {
    use DataProduct as P;
    use InstrumentClass as C;
    let week = Some((JAN_2, JAN_2 + 7 * DAY));
    let aapl = Some("AAPL");
    vec![
        (
            crate::SEARCH_FORMAT,
            unit(P::Search, C::Equity, None, None, &[("search", "AAP")]),
        ),
        (
            crate::SEARCH_FORMAT,
            unit(P::Search, C::Future, None, None, &[("search", "es")]),
        ),
        (
            crate::INSTRUMENT_FORMAT,
            unit(P::Instrument, C::Equity, aapl, None, &[]),
        ),
        (
            crate::INSTRUMENT_FORMAT,
            unit(
                P::Instrument,
                C::Option,
                Some("SPY261218C00300000"),
                None,
                &[],
            ),
        ),
        (
            crate::INSTRUMENT_FORMAT,
            unit(P::Instrument, C::Future, Some("MNQZ26"), None, &[]),
        ),
        (
            crate::STATUS_FORMAT,
            unit(P::Status, C::Future, Some("MNQZ26"), None, &[]),
        ),
        (
            crate::STATISTICS_FORMAT,
            unit(
                P::Statistics,
                C::Option,
                Some("SPY261218C00650000"),
                None,
                &[],
            ),
        ),
        (
            crate::STATISTICS_FORMAT,
            unit(P::Statistics, C::Future, Some("ESZ26"), week, &[]),
        ),
        (
            crate::CORPORATE_ACTIONS_FORMAT,
            unit(
                P::CorporateActions,
                C::Equity,
                aapl,
                Some((JAN_2, now)),
                &[],
            ),
        ),
        (
            crate::NEWS_FORMAT,
            unit(P::News, C::Equity, aapl, Some((JAN_2, now)), &[]),
        ),
        (
            crate::FUNDAMENTALS_FORMAT,
            unit(
                P::Fundamentals,
                C::Equity,
                aapl,
                None,
                &[("kind", "income")],
            ),
        ),
        (
            crate::EARNINGS_FORMAT,
            unit(P::Earnings, C::Equity, aapl, None, &[]),
        ),
        (
            crate::SCREENER_FORMAT,
            unit(P::Screener, C::Equity, None, None, &[("scan", "gainers")]),
        ),
        (
            crate::SCREENER_FORMAT,
            unit(P::Screener, C::Index, None, None, &[]),
        ),
        (
            crate::IPOS_FORMAT,
            unit(
                P::Ipos,
                C::Equity,
                None,
                Some((JAN_1_2100, JAN_1_2100 + 30 * DAY)),
                &[],
            ),
        ),
    ]
}

/// Every pull's `applied.error`, oldest first.
fn applied(store: &Store) -> Vec<Option<String>> {
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors = errors.query_map([], |r| r.get(0)).expect("rows");
    errors.collect::<Result<_, _>>().expect("errors")
}

/// What the store alone answers `ask` at `now`: the vendor would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        crate::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, VendorError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// Each pull: `format`, the vendor's pages in `body`, `request` its calls and
/// never the key.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_massive_product_keeps_its_raw_answer() {
    let now = taji_plugin::clock::now().as_second();
    let server = vendor(now).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        seated(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    for (format, ask) in stored_asks(now) {
        let before = store.pull_rows().expect("the log").len();
        fake::serve_product(&hub, crate::provider(), &ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        let rows = store.pull_rows().expect("the log");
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
        assert!(!body.is_empty(), "{ask:?}");
        assert!(
            !String::from_utf8_lossy(body).contains(KEY),
            "a key in the stored body of {ask:?}"
        );
        let request = pull.request.to_string().to_lowercase();
        for secret in [KEY, "bearer", "authorization", "apikey"] {
            assert!(!request.contains(&secret.to_lowercase()), "{request}");
        }
    }
    let rows = store.pull_rows().expect("the log");
    let pull = |product: &str| rows.iter().find(|row| row.product == product).unwrap();
    let actions = pull("corporate_actions");
    // Dividends over two pages, splits, and the events' 404: one pull, four calls.
    assert_eq!(actions.request.as_array().unwrap().len(), 4);
    assert_eq!(actions.request[1]["params"]["cursor"], "d2");
    let text = String::from_utf8(actions.body.clone().unwrap()).unwrap();
    assert_eq!(
        crate::action_rows(&[text.into()], JAN_2, now)
            .unwrap()
            .len(),
        3,
        "two dividends and a split, pages back to back"
    );
}

/// The first life of [`a_rebuild_answers_every_product_from_the_log`]: what the
/// store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn products_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor(now));
    let store = Store::new(root.into());
    let hub = Hub::sourced(
        Vec::new(),
        seated(&server.uri()),
        rt.handle().clone(),
        store.clone(),
    );
    let asks = stored_asks(now);
    for (_, ask) in &asks {
        rt.block_on(fake::serve_product(&hub, crate::provider(), ask, &store))
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
    }
    store.settled().expect("landed");
    let asked = now;
    let now = taji_plugin::clock::now().as_second();
    let read: Vec<Value> = asks
        .iter()
        .map(|(_, ask)| from_the_store(ask, &store, now))
        .collect();
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"asked": asked, "now": now, "read": read}).to_string(),
    )
    .expect("written");
}

/// Delete everything derived, reopen, and read with a vendor that panics: every
/// product answers the JSON it answered, byte for byte, its pulls clean.
#[test]
fn a_rebuild_answers_every_product_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", "source::raw_tests::products_child", "--ignored"])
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
    fake::admit(&super::FACTS);
    let store = Store::new(root);
    let asks = stored_asks(before["asked"].as_i64().expect("what it asked"));
    let errors = applied(&store);
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert!(!errors.is_empty());
    let again: Vec<Value> = asks
        .iter()
        .map(|(_, ask)| from_the_store(ask, &store, now))
        .collect();
    let was = before["read"].as_array().expect("its reads");
    assert_eq!(was.len(), again.len());
    for (i, (_, ask)) in asks.iter().enumerate() {
        assert_eq!(was[i].to_string(), again[i].to_string(), "{ask:?}");
    }
    let offerings = asks
        .iter()
        .position(|(format, _)| *format == crate::IPOS_FORMAT)
        .expect("the offerings");
    assert_eq!(was[offerings]["rows"].as_array().map(Vec::len), Some(1));
    let errors = applied(&store);
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert!(!errors.is_empty());
}
