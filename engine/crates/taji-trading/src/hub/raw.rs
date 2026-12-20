//! A stored product's raw answer: what `products::source_read` keeps on its pull
//! and an open replays with no vendor. A provider opts in per product; anything
//! else keeps `read` and an `ok` pull that opens `no parser`. A next vendor adds,
//! for each product whose answer the store keeps: a client call answering
//! [`Raw`], `format` `<provider>.<product>.v1`, `request` one entry per vendor call
//! and never a key; an arm in its source's `raw_read` calling it; an arm in its
//! source's `parse`, a free function of the pages, the ask and the pull's `at_utc`
//! making the `Value` its `read` would, needing no client; the format in its
//! `parses`. The read and the replay both run that `parse`; [`super::products::replayed`] writes it as the serve does, so a
//! product's shape in the store is not the vendor's concern. An answer read off
//! the vendor and stored nowhere (`Kept::Through`) has no arm: its pull's ask says
//! `through`, and it opens clean.

use bytes::Bytes;
use serde_json::Value;
use taji_brokerage::ProviderId;
use taji_brokerage::traits::Raw;

use super::Hub;
use super::products::Unit;
use crate::error::TradingError;

/// `ask`'s answer as `provider` sent it, `None` where it keeps no raw answer of
/// this product.
pub(super) async fn read(
    hub: &Hub,
    provider: ProviderId,
    ask: &Unit,
) -> Option<Result<Raw, TradingError>> {
    match provider {
        ProviderId::SYNTHETIC => None,
        _ => match hub.plugin(provider) {
            Ok(source) => (source.raw_read(&hub.cx(provider), ask).await)
                .map(|raw| raw.map_err(TradingError::from)),
            Err(e) => Some(Err(e)),
        },
    }
}

/// Whether [`parse`] reads `format`.
pub(super) fn parses(provider: ProviderId, format: &str) -> bool {
    super::plugin::facts(provider).is_some_and(|facts| facts.formats.contains(&format))
}

/// The `Value` `provider`'s read of `ask` answers off `pages`, pulled at `at_utc`:
/// a live read's and a replay's one parse.
///
/// # Errors
/// A format no parser reads, or a parser's words.
pub(super) fn parse(
    provider: ProviderId,
    format: &str,
    pages: &[Bytes],
    ask: &Unit,
    at_utc: i64,
) -> Result<Value, String> {
    match super::plugin::facts(provider) {
        Some(facts) => (facts.parse)(format, pages, ask, at_utc),
        None => Err(format!("no parser for {format}")),
    }
}

#[cfg(test)]
mod tests {
    use std::future::Ready;

    use serde_json::json;
    use taji_brokerage::{DataProduct, InstrumentClass, Subject};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::super::products::{Kept, kept, serve_read};
    use super::super::store::{self, Store};
    use super::super::{Arc, tests::store as a_store};
    use super::*;

    const KEY: &str = "PKPRODUCTKEY";
    const SECRET: &str = "PRODUCTSECRET";
    /// 2024-01-02, a Tuesday, at UTC midnight.
    const JAN_2: i64 = 1_704_153_600;
    const DAY: i64 = 86_400;

    /// A story an hour into `at`'s day, `n` naming it; `at` a story's stamp.
    fn story(n: i64, at: i64) -> Value {
        let created = jiff::Timestamp::from_second(at)
            .expect("a time")
            .to_string();
        json!({
            "id": n, "headline": format!("story {n}"), "summary": "", "content": "<p>x</p>",
            "author": "a", "source": "benzinga", "url": "https://x.test", "symbols": ["AAPL"],
            "created_at": created, "updated_at": created, "images": [],
        })
    }

    /// A vendor on loopback serving every product this file reads: two pages of
    /// news, two of auctions, a page of corporate actions, the movers, the most
    /// actives, a roster, a pair's asset row and a contract row.
    async fn vendor(now: i64) -> MockServer {
        let server = MockServer::start().await;
        let at = |path_is: &str, body: Value| {
            Mock::given(method("GET"))
                .and(path(path_is.to_string()))
                .and(wiremock::matchers::header("APCA-API-KEY-ID", KEY))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
        };
        Mock::given(method("GET"))
            .and(path("/v1beta1/news"))
            .and(wiremock::matchers::query_param("page_token", "a+b="))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "news": [story(2, JAN_2 + 7_200), story(3, now - 60)],
                "next_page_token": null,
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        at(
            "/v1beta1/news",
            json!({"news": [story(1, JAN_2 + 3_600)], "next_page_token": "a+b="}),
        )
        .mount(&server)
        .await;
        Mock::given(method("GET"))
            .and(path("/v2/stocks/auctions"))
            .and(wiremock::matchers::query_param("page_token", "p2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "auctions": {"AAPL": [{"d": "2024-01-03", "o": [
                    {"t": "2024-01-03T14:30:00.5Z", "x": "Q", "p": 11, "s": 10, "c": "Q"}
                ], "c": []}]},
                "next_page_token": null,
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        at(
            "/v2/stocks/auctions",
            json!({
                "auctions": {"AAPL": [{"d": "2024-01-02", "o": [
                    {"t": "2024-01-02T14:30:00.5Z", "x": "Q", "p": 10, "s": 10, "c": "Q"}
                ], "c": [
                    {"t": "2024-01-02T21:00:00.5Z", "x": "Q", "p": 12, "s": 10, "c": "M"}
                ]}]},
                "next_page_token": "p2",
            }),
        )
        .mount(&server)
        .await;
        // The statistics read's option volume: one contract (listed `active` and
        // `inactive` alike), one daily bar.
        at(
            "/v2/options/contracts",
            json!({"option_contracts": [
                {"symbol": "AAPL240105C00180000", "type": "call", "expiration_date": "2024-01-05",
                 "underlying_symbol": "AAPL", "status": "active"}
            ], "next_page_token": null}),
        )
        .mount(&server)
        .await;
        at(
            "/v1beta1/options/bars",
            json!({"bars": {"AAPL240105C00180000": [
                {"t": "2024-01-02T05:00:00Z", "o": 1, "h": 2, "l": 1, "c": 2, "v": 42, "n": 3, "vw": 1.5}
            ]}, "next_page_token": null}),
        )
        .mount(&server)
        .await;
        at(
            "/v1/corporate-actions",
            json!({"corporate_actions": {"cash_dividends": [
                {"symbol": "AAPL", "ex_date": "2024-01-03", "process_date": "2024-01-05",
                 "rate": 0.24, "special": false, "foreign": false, "cusip": "000000AA0"}
            ]}, "next_page_token": null}),
        )
        .mount(&server)
        .await;
        at(
            "/v1beta1/screener/stocks/movers",
            json!({"gainers": [{"symbol": "UP", "price": 2, "change": 1, "percent_change": 100}],
                   "losers": [{"symbol": "DN", "price": 1, "change": -1, "percent_change": -50}],
                   "market_type": "stocks", "last_updated": "2026-10-26T14:00:00Z"}),
        )
        .mount(&server)
        .await;
        at(
            "/v1beta1/screener/stocks/most-actives",
            json!({"most_actives": [{"symbol": "SPY", "volume": 10, "trade_count": 9}],
                   "last_updated": "2026-10-26T14:00:00Z"}),
        )
        .mount(&server)
        .await;
        at(
            "/v2/assets",
            json!([
                {"id": "1", "symbol": "AAPL", "name": "Apple Inc", "exchange": "NASDAQ",
                 "class": "us_equity", "status": "active", "tradable": true, "shortable": true,
                 "easy_to_borrow": true, "fractionable": true, "marginable": true,
                 "cusip": "000000AA0"},
                {"id": "2", "symbol": "AAPB", "name": "Leveraged Apple", "exchange": "NASDAQ",
                 "class": "us_equity", "status": "active", "tradable": true, "shortable": false,
                 "easy_to_borrow": false, "fractionable": false, "marginable": true}
            ]),
        )
        .mount(&server)
        .await;
        at(
            "/v2/assets/BTC%2FUSD",
            json!({"symbol": "BTC/USD", "class": "crypto", "exchange": "CRYPTO",
                   "tradable": true, "price_increment": "0.5", "min_trade_increment": "0.0001",
                   "min_order_size": "0.0001"}),
        )
        .mount(&server)
        .await;
        at(
            "/v1beta3/crypto/us-1/latest/orderbooks",
            json!({"orderbooks": {"BTC/USD": {"t": "2026-10-26T14:00:00Z", "b": [], "a": []}}}),
        )
        .mount(&server)
        .await;
        server
    }

    /// A keyless hub over `store` on `runtime`, Alpaca's client on `base`.
    fn seated(base: &str, runtime: tokio::runtime::Handle, store: Store) -> Arc<Hub> {
        let client = {
            let _inside = runtime.enter();
            taji_alpaca::AlpacaClient::new(
                taji_brokerage::egress::harness::fixed(
                    "alpaca",
                    &["key"],
                    &[("key", KEY), ("secret", SECRET)],
                )
                .1,
                base,
                Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
            )
            .with_data_url(base)
        };
        Hub::sourced(
            Vec::new(),
            super::super::tests::alpaca_over(client),
            runtime,
            store,
        )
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

    /// Every Alpaca product the store keeps through `source_read`, each with the
    /// format its pull holds, reaching the tail of a news and an actions span.
    fn stored_asks(now: i64) -> Vec<(&'static str, Unit)> {
        use DataProduct as P;
        use InstrumentClass as C;
        let week = Some((JAN_2, JAN_2 + 7 * DAY));
        let aapl = Some("AAPL");
        vec![
            (
                taji_alpaca::reads::NEWS_FORMAT,
                unit(P::News, C::Equity, aapl, Some((JAN_2, now)), &[]),
            ),
            (
                taji_alpaca::reads::NEWS_FORMAT,
                unit(P::News, C::Equity, None, week, &[]),
            ),
            (
                taji_alpaca::corporate_actions::FORMAT,
                unit(
                    P::CorporateActions,
                    C::Equity,
                    aapl,
                    Some((JAN_2, now)),
                    &[],
                ),
            ),
            (
                taji_alpaca::reads::STATISTICS_FORMAT,
                unit(P::Statistics, C::Equity, aapl, week, &[]),
            ),
            (
                taji_alpaca::reads::SCREENER_FORMAT,
                unit(P::Screener, C::Equity, None, None, &[]),
            ),
            (
                taji_alpaca::reads::SCREENER_FORMAT,
                unit(P::Screener, C::Equity, None, None, &[("scan", "gainers")]),
            ),
            (
                taji_alpaca::source::SEARCH_FORMAT,
                taji_alpaca::source::roster(),
            ),
            (
                taji_alpaca::reads::INSTRUMENT_FORMAT,
                unit(P::Instrument, C::Equity, aapl, None, &[]),
            ),
            (
                taji_alpaca::reads::INSTRUMENT_FORMAT,
                unit(P::Instrument, C::Crypto, Some("BTC/USD"), None, &[]),
            ),
            (
                taji_alpaca::source::SEARCH_FORMAT,
                unit(P::Search, C::Equity, None, None, &[("search", "AAP")]),
            ),
            (
                taji_alpaca::source::SEARCH_FORMAT,
                unit(P::Search, C::Equity, None, None, &[("exchanges", "NASDAQ")]),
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
            taji_alpaca::provider(),
            store,
            now,
            |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
        ))
        .expect("held")
    }

    /// A store rebuilt off `store`'s log alone.
    fn rebuilt(store: &Store) -> (tempfile::TempDir, Store) {
        store.settled().expect("landed");
        store.checkpoint().expect("folded");
        let tmp = tempfile::tempdir().expect("a root");
        std::fs::copy(store.root.join("pulls.db"), tmp.path().join("pulls.db")).expect("the log");
        let again = Store::new(tmp.path().to_path_buf());
        (tmp, again)
    }

    /// The same log rebuilt lands on the same stamp, so a saved run stays found; a
    /// dataset a metered restatement forgot, and no one bought again, stays forgotten.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_rebuild_keeps_the_stamp_and_what_was_forgotten() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        let ask = unit(
            DataProduct::News,
            InstrumentClass::Equity,
            None,
            Some((JAN_2, JAN_2 + 7 * DAY)),
            &[],
        );
        hub.serve_product(taji_alpaca::provider(), &ask, &store)
            .await
            .expect("answered");
        let key = super::super::products::key(&ask, taji_alpaca::provider());
        let id = store::product_id(&key);
        store.settled().expect("landed");
        let stamp = store::version(&store.root, &id).expect("held");
        let (_held, again) = rebuilt(&store);
        assert_eq!(store::version(&again.root, &id), Ok(stamp));
        assert!(
            !again
                .load(&key, i64::MIN, i64::MAX)
                .expect("rows")
                .is_empty()
        );

        store.forget_restated(&key).expect("forgotten");
        let (_gone, again) = rebuilt(&store);
        assert!(
            again
                .load(&key, i64::MIN, i64::MAX)
                .expect("rows")
                .is_empty()
        );
        assert!(
            again
                .range(&key)
                .is_none_or(|held| held.from_utc >= held.to_utc),
            "held over nothing"
        );
    }

    /// The ask each abort test's child reads: a range's, a range's reaching a
    /// tail, or a now history's.
    fn abort_ask(shape: &str) -> Unit {
        match shape {
            "range" => unit(
                DataProduct::News,
                InstrumentClass::Equity,
                Some("AAPL"),
                Some((JAN_2, JAN_2 + 7 * DAY)),
                &[],
            ),
            "tail" => unit(
                DataProduct::News,
                InstrumentClass::Equity,
                Some("AAPL"),
                Some((JAN_2, taji_types::clock::now().as_second() + 2 * DAY)),
                &[],
            ),
            _ => unit(
                DataProduct::Screener,
                InstrumentClass::Equity,
                None,
                None,
                &[],
            ),
        }
    }

    /// A tail dumped while its range is fetched is refused, as a dataset whose own
    /// fetch is in flight is: the fetch would write the tail back past the dump,
    /// where a rebuild of the log drops it. Once the fetch lands the dump goes
    /// through, and the live store drops the tail as the rebuild does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_tail_dump_waits_out_its_ranges_fetch_so_live_and_rebuild_drop_it() {
        let now = taji_types::clock::now().as_second();
        let server = MockServer::start().await;
        // Once `held`, a request says it arrived and is answered once released.
        let held = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (arrived, mut arrival) = tokio::sync::mpsc::unbounded_channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = std::sync::Mutex::new(released);
        let body = json!({
            "news": [story(1, JAN_2 + 3_600), story(3, now - 60)],
            "next_page_token": null,
        });
        Mock::given(method("GET"))
            .and(path("/v1beta1/news"))
            .respond_with({
                let held = held.clone();
                move |_: &wiremock::Request| {
                    if held.load(std::sync::atomic::Ordering::SeqCst) {
                        arrived.send(()).expect("the test listens");
                        (released
                            .lock()
                            .unwrap()
                            .recv_timeout(super::super::fake::HANG))
                        .expect("released");
                    }
                    ResponseTemplate::new(200).set_body_json(body.clone())
                }
            })
            .mount(&server)
            .await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        let ask = unit(
            DataProduct::News,
            InstrumentClass::Equity,
            Some("AAPL"),
            Some((JAN_2, now + 2 * DAY)),
            &[],
        );
        hub.serve_product(taji_alpaca::provider(), &ask, &store)
            .await
            .expect("answered");
        store.settled().expect("landed");
        let tail = store::ProductKey {
            asked: Some("tail=1".into()),
            ..super::super::products::key(&ask, taji_alpaca::provider())
        };
        let dataset = store::layout::dataset_id(&store::product_id(&tail));
        assert!(store.newest(&tail, i64::MAX).is_some(), "its tail is held");
        let again = Unit {
            refresh: true,
            ..ask.clone()
        };
        held.store(true, std::sync::atomic::Ordering::SeqCst);
        let (read, said) = tokio::join!(
            hub.serve_product(taji_alpaca::provider(), &again, &store),
            async {
                arrival.recv().await.expect("the refresh asked");
                let said = store.dump(dataset);
                release.send(()).expect("the request waits");
                said
            }
        );
        read.expect("answered");
        store.assert_rebuilds();
        assert_eq!(said, Err(store::Refused::Busy));
        store.dump(dataset).expect("landed, it dumps");
        assert!(store.newest(&tail, i64::MAX).is_none());
        store.assert_rebuilds();
    }

    /// A range's tail is its own dataset: dumped, a rebuild of the range's pull
    /// leaves it gone and brings the range back.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_rebuild_does_not_resurrect_a_dumped_tail() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        // Past tomorrow: after a close, today is complete through UTC midnight,
        // and an ask ending before that keeps no tail.
        let ask = unit(
            DataProduct::News,
            InstrumentClass::Equity,
            Some("AAPL"),
            Some((JAN_2, now + 2 * 86_400)),
            &[],
        );
        hub.serve_product(taji_alpaca::provider(), &ask, &store)
            .await
            .expect("answered");
        store.settled().expect("landed");
        let key = super::super::products::key(&ask, taji_alpaca::provider());
        let tail = store::ProductKey {
            asked: Some("tail=1".into()),
            ..key.clone()
        };
        assert!(store.newest(&tail, i64::MAX).is_some(), "its tail is held");
        store
            .dump(store::layout::dataset_id(&store::product_id(&tail)))
            .expect("dumped");
        let (_held, again) = rebuilt(&store);
        assert!(
            again.newest(&tail, i64::MAX).is_none(),
            "the tail stays gone"
        );
        assert!(
            store::version(&again.root, &store::product_id(&tail)).is_err(),
            "no catalog row"
        );
        assert!(
            !again
                .load(&key, i64::MIN, i64::MAX)
                .expect("rows")
                .is_empty(),
            "the range is not what was dumped"
        );
    }

    /// A dump hides only its own dataset's rows from a rebuild: what its pulls
    /// wrote of another, a range's tail and the roster's assets, stands as it
    /// stands live.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dump_leaves_what_its_pulls_wrote_of_other_datasets_on_rebuild() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        let news = unit(
            DataProduct::News,
            InstrumentClass::Equity,
            Some("AAPL"),
            Some((JAN_2, now + 2 * DAY)),
            &[],
        );
        let roster = taji_alpaca::source::roster();
        for ask in [&news, &roster] {
            hub.serve_product(taji_alpaca::provider(), ask, &store)
                .await
                .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        }
        store.settled().expect("landed");
        for ask in [&news, &roster] {
            let key = super::super::products::key(ask, taji_alpaca::provider());
            store
                .dump(store::layout::dataset_id(&store::product_id(&key)))
                .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        }
        let contents = store.contents();
        assert_eq!(contents["taji.duckdb assets"].len(), 2, "the roster stays");
        assert_eq!(contents["taji.duckdb products"].len(), 1, "the tail stays");
        store.assert_rebuilds();
    }

    /// An open reads the dumps once, however many pulls it replays: a range's
    /// pulls over several replay chunks and 50 dumps make one read.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_open_reads_the_dumps_once() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        hub.serve_product(taji_alpaca::provider(), &abort_ask("range"), &store)
            .await
            .expect("answered");
        store.settled().expect("landed");
        store.checkpoint().expect("folded");
        let tmp = tempfile::tempdir().expect("a root");
        let log = tmp.path().join("pulls.db");
        std::fs::copy(store.root.join("pulls.db"), &log).expect("the log");
        let mut c = rusqlite::Connection::open(&log).expect("the log");
        let tx = c.transaction().expect("a transaction");
        let pulls = 3 * store::REPLAY_CHUNK + 1;
        for _ in 1..pulls {
            tx.execute(
                "INSERT INTO pulls(at_utc, done_utc, status, provider, product, dataset, ask, \
                 request, rows, cost_usd, format, body, body_len) \
                 SELECT at_utc, done_utc, status, provider, product, dataset, ask, request, \
                 rows, cost_usd, format, body, body_len FROM pulls WHERE id = 1",
                [],
            )
            .expect("a pull");
        }
        for dataset in 1..=50 {
            tx.execute(
                "INSERT INTO dumps(at_utc, dataset, through_pull_id) VALUES (0, ?, ?)",
                [dataset, i64::try_from(pulls).expect("a pull id")],
            )
            .expect("a dump");
        }
        tx.commit().expect("committed");
        drop(c);
        let again = Store::new(tmp.path().to_path_buf());
        again.settled().expect("open");
        let rows = again.pull_rows().expect("the log");
        assert_eq!(rows.len(), pulls);
        assert!(rows.iter().all(|pull| pull.product == "news"));
        assert_eq!(again.dumped_reads(), 1);
    }

    /// A dump while a product's answer is on its way to the store is refused, as a
    /// bars series' is: a pull that has ended leaves the write still to come, and
    /// the rows would be back the moment the dump said they were gone.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dump_waits_out_a_products_answer_landing() {
        let (_tmp, store) = a_store();
        let ask = Unit {
            refresh: true,
            ..unit(
                DataProduct::Instrument,
                InstrumentClass::Equity,
                Some("AAPL"),
                None,
                &[],
            )
        };
        let key = super::super::products::key(&ask, taji_alpaca::provider());
        let dataset = store::layout::dataset_id(&store::product_id(&key));
        store.append(&key, 100, &json!({"n": 1})).expect("held");
        store.settled().expect("landed");
        let said = std::sync::Mutex::new(None);
        serve_read(&ask, taji_alpaca::provider(), &store, JAN_2, |_| {
            *said.lock().expect("said") = Some(store.dump(dataset));
            std::future::ready(Ok(json!({"n": 2})))
        })
        .await
        .expect("answered");
        assert_eq!(
            said.into_inner().expect("said"),
            Some(Err(store::Refused::Busy))
        );
        store.dump(dataset).expect("landed, it dumps");
        assert!(store.newest(&key, i64::MAX).is_none());
    }

    /// Each pull: `format`, the vendor's pages in `body` (a held roster's narrowed
    /// row), `request` its calls and never the key.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stored_alpaca_product_keeps_its_raw_answer() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        for (format, ask) in stored_asks(now) {
            // The roster an ask queued is held before the next ask reads it.
            store.settled().expect("landed");
            let before = store.pull_rows().expect("the log").len();
            hub.serve_product(taji_alpaca::provider(), &ask, &store)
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
            let request = pull.request.to_string();
            for secret in [KEY, SECRET, "APCA"] {
                assert!(!request.to_uppercase().contains(secret), "{request}");
            }
            let text = String::from_utf8(body.to_vec()).expect("text");
            assert!(!text.contains(KEY) && !text.contains(SECRET), "{text}");
        }
        // Nothing still writing when the process exits.
        store.settled().expect("landed");
        let rows = store.pull_rows().expect("the log");
        let news = rows.iter().find(|row| row.product == "news").expect("news");
        let text = String::from_utf8(news.body.clone().unwrap()).unwrap();
        assert_eq!(
            taji_alpaca::reads::answers(&[Bytes::from(text)])
                .unwrap()
                .len(),
            2,
            "pagination is one pull, its pages back to back"
        );
        assert_eq!(news.request[0]["method"], "GET");
        assert_eq!(news.request.as_array().unwrap().len(), 2);
        assert_eq!(news.request[1]["params"]["page_token"], "a%2Bb%3D");
    }

    /// The first life of [`a_rebuild_answers_every_product_from_the_log`]: what the
    /// store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
    #[test]
    #[ignore = "a rebuild test's first life"]
    fn products_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let now = taji_types::clock::now().as_second();
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(vendor(now));
        let store = Store::new(root.into());
        let hub = seated(&server.uri(), rt.handle().clone(), store.clone());
        let asks = stored_asks(now);
        for (_, ask) in &asks {
            rt.block_on(hub.serve_product(taji_alpaca::provider(), ask, &store))
                .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        }
        store.settled().expect("landed");
        let asked = now;
        let now = taji_types::clock::now().as_second();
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
            .args(["--exact", "hub::raw::tests::products_child", "--ignored"])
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
        let asks = stored_asks(before["asked"].as_i64().expect("what it asked"));
        let again: Vec<Value> = asks
            .iter()
            .map(|(_, ask)| from_the_store(ask, &store, now))
            .collect();
        let was = before["read"].as_array().expect("its reads");
        assert_eq!(was.len(), again.len());
        for (i, (_, ask)) in asks.iter().enumerate() {
            assert_eq!(was[i].to_string(), again[i].to_string(), "{ask:?}");
        }
        assert!(
            was[0]["rows"]
                .as_array()
                .is_some_and(|rows| rows.len() == 3),
            "the head and the tail of a news span: {}",
            was[0]
        );
        let errors = applied(&store);
        assert!(errors.iter().all(Option::is_none), "{errors:?}");
        assert!(!errors.is_empty());
        let aapl =
            super::super::assets::row(&store, taji_alpaca::provider(), None, "aapl").expect("read");
        assert_eq!(aapl.expect("the roster replayed")["symbol"], "AAPL");
    }

    /// A read through stores no rows and has no body: it opens clean, and a stored
    /// ask of another provider with no parser still reads `no parser`.
    #[test]
    fn a_pass_through_pull_reads_clean_on_open() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let status = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "hub::raw::tests::through_child", "--ignored"])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .output()
            .expect("the child");
        assert!(status.status.success(), "{status:?}");
        let store = Store::new(root);
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows.len(), 4, "{rows:?}");
        assert!(rows.iter().all(|row| row.format.is_none()), "{rows:?}");
        assert!(rows.iter().all(|row| row.body.is_none()), "{rows:?}");
        let errors = applied(&store);
        assert_eq!(errors.len(), 4, "every pull taken in");
        let bare = rows.iter().position(|row| row.product == "statistics");
        for (i, error) in errors.iter().enumerate() {
            let want = (Some(i) == bare).then(|| "no parser".to_string());
            assert_eq!(*error, want, "{:?}", rows[i]);
        }
    }

    /// The first life of [`a_pass_through_pull_reads_clean_on_open`]: a depth and two
    /// spans read through, each `ok`, and a stored read's pull left unparsed.
    #[test]
    #[ignore = "a pass-through test's first life"]
    fn through_child() {
        use DataProduct as P;
        use InstrumentClass as C;
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let now = taji_types::clock::now().as_second();
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let server = rt.block_on(async {
            let server = vendor(now).await;
            for (at, key) in [
                ("/v1beta3/crypto/us-1/quotes", "quotes"),
                ("/v1beta3/crypto/us-1/trades", "trades"),
            ] {
                Mock::given(method("GET"))
                    .and(path(at))
                    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                        key: {"BTC/USD": [{"t": "2024-01-02T14:30:00Z", "bp": 1, "bs": 1,
                                            "ap": 2, "as": 1, "p": 1, "s": 1, "i": 1, "tks": "B"}]},
                    })))
                    .mount(&server)
                    .await;
            }
            server
        });
        let store = Store::new(root.into());
        let hub = seated(&server.uri(), rt.handle().clone(), store.clone());
        let pair = Some("BTC/USD");
        let span = Some((JAN_2, JAN_2 + DAY));
        for ask in [
            unit(P::Depth, C::Crypto, pair, None, &[]),
            unit(P::Quotes, C::Crypto, pair, span, &[]),
            unit(P::Trades, C::Crypto, pair, span, &[]),
        ] {
            assert_eq!(
                kept(&ask, taji_alpaca::provider()),
                Kept::Through,
                "{ask:?}"
            );
            rt.block_on(hub.serve_product(taji_alpaca::provider(), &ask, &store))
                .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        }
        store
            .pull(&store::PullAsk {
                at_utc: now,
                provider: "massive",
                product: "statistics",
                dataset: "statistics:massive:equity:AAPL:regular",
                ask: json!({"class": "equity", "tail": "AAPL:regular"}),
                cost_usd: rust_decimal::Decimal::ZERO,
            })
            .expect("begun")
            .answered(1);
    }

    /// How many `/v2/assets` reads `server` answered.
    async fn roster_reads(server: &MockServer) -> usize {
        let asked = server.received_requests().await.expect("recorded");
        asked
            .iter()
            .filter(|r| r.url.path() == "/v2/assets")
            .count()
    }

    /// A search, another text and `instrument` within the day narrow one stored
    /// `/v2/assets` read, and so do they on a hub rebuilt over the same root.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_roster_answers_from_the_store_within_the_day() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let root = store.root.clone();
        let asks = |hub: Arc<Hub>, store: Store, texts: [&'static str; 2]| async move {
            for text in texts {
                let ask = unit(
                    DataProduct::Search,
                    InstrumentClass::Equity,
                    None,
                    None,
                    &[("search", text)],
                );
                let found = hub
                    .serve_product(taji_alpaca::provider(), &ask, &store)
                    .await
                    .expect("found");
                assert!(
                    !found["rows"].as_array().expect("rows").is_empty(),
                    "{text}"
                );
                // A read before the roster's write commits pulls again.
                store.settled().expect("landed");
            }
            assert!(
                taji_alpaca::source::asset(&hub.cx(taji_alpaca::provider()), "aapl")
                    .await
                    .expect("read")
                    .is_some()
            );
        };
        {
            let hub = seated(
                &server.uri(),
                tokio::runtime::Handle::current(),
                store.clone(),
            );
            asks(hub, store.clone(), ["AAP", "AAPL"]).await;
            store.settled().expect("landed");
        }
        assert_eq!(roster_reads(&server).await, 1);
        drop(store);
        let store = Store::new(root);
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        asks(hub, store, ["AAPB", "APPLE"]).await;
        assert_eq!(
            roster_reads(&server).await,
            1,
            "the rebuilt hub reads the store"
        );
    }

    /// A held roster a day old is read again once on the next ask, and the
    /// read's answer is the one narrowed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_day_old_roster_is_topped_up_once() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let old = [json!({"symbol": "OLD", "tradable": true})];
        super::super::assets::keep(&store, taji_alpaca::provider(), &old, now - DAY - 1)
            .expect("held");
        store.settled().expect("landed");
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        assert!(
            taji_alpaca::source::asset(&hub.cx(taji_alpaca::provider()), "AAPL")
                .await
                .expect("read")
                .is_some()
        );
        store.settled().expect("landed");
        assert!(
            taji_alpaca::source::asset(&hub.cx(taji_alpaca::provider()), "OLD")
                .await
                .expect("read")
                .is_none()
        );
        assert_eq!(roster_reads(&server).await, 1);
    }

    /// A cold roster's `instrument` and search answer off the rows the read
    /// fetched while the store's writer is held, its write still queued.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cold_roster_answers_before_its_write_commits() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let (_tmp, store) = a_store();
        let hub = seated(
            &server.uri(),
            tokio::runtime::Handle::current(),
            store.clone(),
        );
        let release = super::super::fake::hold_writer(&store);
        let (asset, found) = tokio::time::timeout(super::super::fake::HANG, async {
            let asset = taji_alpaca::source::asset(&hub.cx(taji_alpaca::provider()), "aapl")
                .await
                .expect("read");
            let search = unit(
                DataProduct::Search,
                InstrumentClass::Equity,
                None,
                None,
                &[("search", "aap")],
            );
            let found = hub
                .serve_product(taji_alpaca::provider(), &search, &store)
                .await
                .expect("found");
            (asset, found)
        })
        .await
        .expect("a read waited on the writer");
        release.send(()).expect("the writer waits");
        assert_eq!(asset.expect("listed")["symbol"], "AAPL");
        let symbols: Vec<&str> = found["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .filter_map(|row| row["symbol"].as_str())
            .collect();
        assert_eq!(symbols, ["AAPL", "AAPB"], "{found}");
        store.settled().expect("landed");
        assert!(
            super::super::assets::row(&store, taji_alpaca::provider(), None, "AAPL")
                .expect("read")
                .is_some()
        );
    }

    /// A store written before the `assets` table opens and gains it: one roster
    /// read, then `instrument` answers.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_store_without_the_assets_table_opens_and_gains_it() {
        let now = taji_types::clock::now().as_second();
        let server = vendor(now).await;
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        std::fs::create_dir_all(&root).expect("the root");
        {
            let c = duckdb::Connection::open(root.join(store::db::FILE)).expect("the file");
            c.execute_batch(include_str!("store/schema.sql"))
                .expect("the schema");
            c.execute_batch("DROP TABLE assets; INSERT INTO meta VALUES (16)")
                .expect("schema 16, no assets");
        }
        let store = Store::new(root);
        let hub = seated(&server.uri(), tokio::runtime::Handle::current(), store);
        assert!(
            taji_alpaca::source::asset(&hub.cx(taji_alpaca::provider()), "AAPL")
                .await
                .expect("read")
                .is_some()
        );
        assert_eq!(roster_reads(&server).await, 1);
    }
}
