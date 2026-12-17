//! Robinhood Agentic's chain read keeps every call's answer and an open replays it.

use std::future::Ready;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};
use taji_robinhood::source::RobinhoodAgentic;
use taji_robinhood_reads::market::{self, CHAINS_FORMAT};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::raw::{SECRETS, held, session_at};
use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::products::{self, Unit, serve_read};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::{FakeStream, robinhood_agentic_over, store as a_store};

pub(super) fn robinhood() -> Policy {
    Policy {
        provider: Some(taji_robinhood::provider()),
        ..Policy::default()
    }
}

/// The New York date `days` on from `now`.
fn expiry(now: i64, days: i64) -> String {
    jiff::Timestamp::from_second(now + days * 86_400)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string()
}

/// The tool's frame around `data`, as the endpoint sends it.
pub(super) fn frame(data: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "result": {
        "content": [{"type": "text", "text": json!({"data": data}).to_string()}],
        "structuredContent": {"data": data},
    }})
}

fn refusal(why: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "result": {
        "isError": true, "content": [{"type": "text", "text": why}],
    }})
}

/// An Agentic MCP endpoint on loopback that signs in and opens a session.
pub(super) async fn base() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "access-after-refresh-2",
            "refresh_token": "refresh-2",
            "expires_in": 502_819,
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(json!({"method": "initialize"})))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": {}}))
                .insert_header("mcp-session-id", "session-1"),
        )
        .mount(&server)
        .await;
    server
}

/// `name` called with (at least) `arguments` answers `reply`.
async fn tool(
    server: &MockServer,
    name: &str,
    arguments: Value,
    priority: u8,
    reply: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(json!({
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        })))
        .respond_with(reply)
        .with_priority(priority)
        .mount(server)
        .await;
}

fn ok(data: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(frame(data))
}

fn contract(date: &str, kind: &str, strike: u32) -> Value {
    json!({
        "id": format!("{date}-{kind}-{strike}"), "chain_id": "chain-aapl", "chain_symbol": "AAPL",
        "expiration_date": date, "strike_price": format!("{strike}.0000"), "type": kind,
        "state": "active", "tradability": "tradable", "trade_value_multiplier": "100.0000",
    })
}

fn quote(date: &str, kind: &str, strike: u32, bid: &str) -> Value {
    json!({"quote": {
        "instrument_id": format!("{date}-{kind}-{strike}"), "bid_price": bid, "ask_price": "9.9000",
        "implied_volatility": "0.3100", "open_interest": 62, "volume": 3,
        "updated_at": "2026-10-26T14:00:00Z",
    }, "close": {"symbol": "AAPL"}})
}

/// Each expiry's contracts, the calls over two pages.
async fn lists_contracts(server: &MockServer, dates: &[&str]) {
    for date in dates {
        let walk = |kind: &str, cursor: Option<&str>| {
            let mut arguments = json!({
                "chain_symbol": "AAPL", "expiration_dates": date, "type": kind,
            });
            if let Some(cursor) = cursor {
                arguments["cursor"] = cursor.into();
            }
            arguments
        };
        let page =
            |rows: Vec<Value>, next: Option<&str>| ok(&json!({"instruments": rows, "next": next}));
        tool(
            server,
            "get_option_instruments",
            walk("call", None),
            5,
            page(vec![contract(date, "call", 270)], Some("c2")),
        )
        .await;
        tool(
            server,
            "get_option_instruments",
            walk("call", Some("c2")),
            1,
            page(vec![contract(date, "call", 275)], None),
        )
        .await;
        tool(
            server,
            "get_option_instruments",
            walk("put", None),
            5,
            page(vec![contract(date, "put", 270)], None),
        )
        .await;
    }
}

/// A vendor on loopback behind the grant: a spot, the listing of `dates`, each
/// expiry's contracts (calls over two pages) and one call for the quotes.
async fn vendor(dates: &[&str], delay: Option<std::time::Duration>) -> MockServer {
    let server = base().await;
    tool(
        &server,
        "get_equity_quotes",
        json!({}),
        5,
        ok(&json!({"results": [{"quote": {
            "symbol": "AAPL", "last_trade_price": "270.5000", "bid_price": "270.4000",
            "ask_price": "270.6000", "venue_last_trade_time": "2026-10-26T14:00:00Z",
        }}]})),
    )
    .await;
    tool(
        &server,
        "get_option_chains",
        json!({}),
        5,
        ok(&json!({"chains": [{
            "id": "chain-aapl", "symbol": "AAPL", "can_open_position": true,
            "expiration_dates": dates, "trade_value_multiplier": "100.0000",
            "settle_on_open": false,
        }]})),
    )
    .await;
    let mut quoted = Vec::new();
    for date in dates {
        quoted.extend([
            quote(date, "call", 270, "2.0000"),
            quote(date, "call", 275, "1.0000"),
            quote(date, "put", 270, "3.0000"),
        ]);
    }
    let quotes = ok(&json!({"results": quoted}));
    let quotes = match delay {
        Some(delay) => quotes.set_delay(delay),
        None => quotes,
    };
    tool(&server, "get_option_quotes", json!({}), 5, quotes).await;
    lists_contracts(&server, dates).await;
    server
}

fn aapl() -> Subject {
    "equity:AAPL".parse().expect("an item")
}

fn chain_unit(asked: &str, words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(asked.parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// The chain's vendor pull: its only non-local one.
fn the_pull(store: &Store) -> store::PullRow {
    let mut pulls: Vec<_> = store
        .pull_rows()
        .expect("the log")
        .into_iter()
        .filter(|row| row.product == "chains" && row.ask["local"] != true)
        .collect();
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    pulls.remove(0)
}

fn tools(pull: &store::PullRow) -> Vec<&str> {
    pull.request
        .as_array()
        .expect("calls")
        .iter()
        .map(|call| call["params"]["tool"].as_str().expect("a tool"))
        .collect()
}

fn stamped_at(body: &Value) -> i64 {
    serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
        .expect("a stamp")
        .as_second()
}

/// `body`, parsed again from the pull's stored answer as a rebuild does.
fn replayed(store: &Store, ask: &Unit, live: &Value) -> Value {
    let body = the_pull(store).body.expect("a body");
    let mut replay = raw::parse(
        taji_robinhood::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(body)],
        ask,
        stamped_at(live),
    )
    .expect("the parse");
    replay["source"] = live["source"].clone();
    replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
    replay
}

/// The pull: `format`, a body of one frame per call and the instant, as long as
/// `body_len`, one `request` entry per call in order, no grant anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_every_call_and_no_grant() {
    let now = taji_types::clock::now().as_second();
    let (near, far) = (expiry(now, 14), expiry(now, 21));
    let server = vendor(&[&far, &near], None).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit("equity:AAPL", &[]);
    let live = hub
        .serve_product(taji_robinhood::provider(), &ask, &store)
        .await
        .expect("a chain");
    let pull = the_pull(&store);
    assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
    assert_eq!(pull.status, "ok");
    let body = pull.body.as_deref().expect("a body");
    assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
    assert_eq!(
        tools(&pull),
        [
            "get_equity_quotes",
            "get_option_chains",
            "get_option_instruments",
            "get_option_instruments",
            "get_option_instruments",
            "get_option_quotes",
            "get_option_instruments",
            "get_option_instruments",
            "get_option_instruments",
            "get_option_quotes",
        ]
    );
    assert_eq!(pull.request[3]["params"]["arguments"]["cursor"], "c2");
    let (text, request) = (
        String::from_utf8(body.to_vec()).expect("text"),
        pull.request.to_string(),
    );
    for secret in SECRETS {
        assert!(
            !text.contains(secret) && !request.contains(secret),
            "{secret}"
        );
    }
    let frames = market::frames(&[Bytes::from(text)]).expect("json");
    assert_eq!(frames.len(), 11, "a frame per call and the instant");
    assert!(frames[10]["chain_read"]["answered_us"].is_i64());
    let rows = live["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 6, "both expiries, three contracts each: {live}");
    assert_eq!(
        live["spot"].to_string().trim_matches('"'),
        "270.5",
        "{live}"
    );
}

/// An expiry the venue refuses is its warning, and the replay of the one stored
/// body is the live answer, warning and stamp included.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_expiry_replays_as_the_live_answer() {
    let now = taji_types::clock::now().as_second();
    let (near, far) = (expiry(now, 14), expiry(now, 21));
    let server = vendor(&[&near], None).await;
    tool(
        &server,
        "get_option_instruments",
        json!({"expiration_dates": far}),
        1,
        ResponseTemplate::new(200).set_body_json(refusal("no such expiry")),
    )
    .await;
    // The listing says both; the far one's contracts are refused.
    tool(
        &server,
        "get_option_chains",
        json!({}),
        1,
        ok(&json!({"chains": [{
            "id": "chain-aapl", "symbol": "AAPL", "can_open_position": true,
            "expiration_dates": [near, far], "trade_value_multiplier": "100.0000",
            "settle_on_open": false,
        }]})),
    )
    .await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit("equity:AAPL", &[]);
    let live = hub
        .serve_product(taji_robinhood::provider(), &ask, &store)
        .await
        .expect("a chain");
    assert_eq!(live["warnings"].as_array().map(Vec::len), Some(1), "{live}");
    assert_eq!(live["rows"].as_array().map(Vec::len), Some(3), "{live}");
    assert_eq!(replayed(&store, &ask, &live), live);
}

/// A throttled listing stays a rate limit, which the gate learns; any other
/// refusal is the vendor's words.
#[tokio::test(flavor = "multi_thread")]
async fn a_throttled_listing_is_a_rate_limit_not_a_vendor_refusal() {
    let now = taji_types::clock::now().as_second();
    let near = expiry(now, 14);
    let server = vendor(&[&near], None).await;
    tool(
        &server,
        "get_option_chains",
        json!({}),
        1,
        ResponseTemplate::new(200).set_body_json(refusal("RATE_LIMITED: too many requests")),
    )
    .await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let err = hub
        .serve_product(
            taji_robinhood::provider(),
            &chain_unit("equity:AAPL", &[]),
            &store,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            TradingError::RateLimited {
                retry_after_ms: 5_000
            }
        ),
        "{err:?}"
    );
}

/// The session's own spent budget refuses before anything is sent: a rate limit
/// that frees when the budget does (9 s here), not the throttle's flat 5 s.
#[tokio::test(flavor = "multi_thread")]
async fn a_spent_budget_is_a_rate_limit_with_its_own_wait() {
    let server = base().await;
    let (_tmp, store) = a_store();
    let spent = || taji_brokerage::queue::Budget::new("test", 0, std::time::Duration::from_secs(9));
    let session = session_at(&server.uri()).with_budget(spent(), spent());
    let hub = Hub::sourced(
        Vec::new(),
        robinhood_agentic_over(std::sync::Arc::new(RobinhoodAgentic::on(session))),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let err = hub
        .serve_product(
            taji_robinhood::provider(),
            &chain_unit("equity:AAPL", &[]),
            &store,
        )
        .await
        .unwrap_err();
    let TradingError::RateLimited { retry_after_ms } = err else {
        panic!("{err:?}");
    };
    assert!(
        (8_000..=9_000).contains(&retry_after_ms),
        "{retry_after_ms} ms"
    );
}

/// A strikes cut keeps the nearest strikes and quotes only those; the replay
/// cuts the stored contracts the same way.
#[tokio::test(flavor = "multi_thread")]
async fn a_strikes_cut_replays_as_the_live_answer() {
    let now = taji_types::clock::now().as_second();
    let near = expiry(now, 14);
    let server = vendor(&[&near], None).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit("equity:AAPL", &[("strikes", "1")]);
    let live = hub
        .serve_product(taji_robinhood::provider(), &ask, &store)
        .await
        .expect("a chain");
    let strikes: Vec<&str> = live["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["contract"].as_str().expect("a contract"))
        .collect();
    assert_eq!(strikes.len(), 2, "the 270 call and put: {live}");
    assert!(
        strikes.iter().all(|c| c.ends_with("00270000")),
        "{strikes:?}"
    );
    assert_eq!(replayed(&store, &ask, &live), live);
}

/// The listing shape (`strikes=0`) of an index: its id, quote and the listing
/// are the calls, and the replay is the live listing.
#[tokio::test(flavor = "multi_thread")]
async fn a_listing_replays_as_the_live_answer() {
    let now = taji_types::clock::now().as_second();
    let (near, far) = (expiry(now, 14), expiry(now, 21));
    let server = base().await;
    tool(
        &server,
        "get_indexes",
        json!({"symbols": "SPX"}),
        5,
        ok(&json!({"indexes": [{"id": "idx-1", "symbol": "SPX"}], "restricted": []})),
    )
    .await;
    tool(
        &server,
        "get_index_quotes",
        json!({}),
        5,
        ok(&json!({"quotes": [{
            "instrument_id": "idx-1", "symbol": "SPX", "value": "5000.25", "state": "active",
            "venue_timestamp": "2026-10-26T14:00:00Z",
        }], "restricted": []})),
    )
    .await;
    tool(
        &server,
        "get_option_chains",
        json!({}),
        5,
        ok(&json!({"chains": [
            {"id": "chain-spx", "symbol": "SPX", "expiration_dates": [far],
             "trade_value_multiplier": "100.0000"},
            {"id": "chain-spxw", "symbol": "SPXW", "expiration_dates": [near, far],
             "trade_value_multiplier": "100.0000"},
        ]})),
    )
    .await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit("index:SPX", &[("strikes", "0")]);
    let live = hub
        .serve_product(taji_robinhood::provider(), &ask, &store)
        .await
        .expect("a listing");
    assert_eq!(
        tools(&the_pull(&store)),
        ["get_indexes", "get_index_quotes", "get_option_chains"]
    );
    assert_eq!(live["rows"].as_array().map(Vec::len), Some(0), "{live}");
    assert_eq!(live["expiries"].as_array().map(Vec::len), Some(3), "{live}");
    assert_eq!(live["spot"].to_string().trim_matches('"'), "5000.25");
    assert_eq!(replayed(&store, &ask, &live), live);
}

/// A slow vendor: the stamp and every held row's `knowable_us` are past the
/// answer's arrival, and a body that does not state the instant is refused,
/// never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_types::clock::now().as_second();
    let near = expiry(now, 14);
    let delay = std::time::Duration::from_millis(1_200);
    let server = vendor(&[&near], Some(delay)).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(taji_robinhood::provider(), FakeStream::new())],
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let asked = taji_types::clock::now().as_microsecond();
    hub.fetch_cut(&products::chain_ask(&aapl(), ""), &robinhood())
        .await
        .expect("a read");
    store.settled().expect("landed");
    let answered = asked + i64::try_from(delay.as_micros()).unwrap();
    let day = jiff::Timestamp::from_microsecond(answered)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_robinhood::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 3);
    for row in &held {
        assert!(row.0 >= answered, "{} before {answered}", row.0);
        assert!(row.1 >= answered, "{} before {answered}", row.1);
    }
    let refused = raw::parse(
        taji_robinhood::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(frame(&json!({"chains": []})).to_string())],
        &chain_unit("equity:AAPL", &[]),
        now,
    );
    assert!(refused.is_err(), "{refused:?}");
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_robinhood::provider()),
        day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day")
    .iter()
    .map(|row| format!("{row:?}"))
    .collect()
}

/// What the store alone answers: the vendor would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_robinhood::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// The first life of the rebuild tests: a whole read off the vendor, then what the
/// store answers and holds, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let now = taji_types::clock::now().as_second();
    let (near, far) = (expiry(now, 14), expiry(now, 21));
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor(&[&far, &near], None));
    let store = Store::new(root.into());
    let hub = {
        let _inside = rt.enter();
        Hub::sourced(
            vec![(taji_robinhood::provider(), FakeStream::new())],
            held(&server.uri()),
            rt.handle().clone(),
            store.clone(),
        )
    };
    let get = products::chain_ask(&aapl(), "");
    rt.block_on(hub.fetch_cut(&get, &robinhood()))
        .expect("a read");
    store.settled().expect("landed");
    let at = the_pull(&store).done_utc.expect("landed");
    let answer = from_the_store(&chain_unit("equity:AAPL", &[]), &store, at);
    let day = jiff::Timestamp::from_second(stamped_at(&answer))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    if std::env::var("TAJI_CHAIN_DUMP").is_ok() {
        let id = store::chain_id(&aapl(), taji_robinhood::provider());
        store
            .dump(store::layout::dataset_id(&id))
            .expect("the dump");
    }
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"at": at, "day": day, "answer": answer, "held": held}).to_string(),
    )
    .expect("written");
}

/// A first life, its derived files gone, and the store reopened on what is left.
fn rebuilt(dump: bool) -> (tempfile::TempDir, Value, Store) {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let mut child = std::process::Command::new(std::env::current_exe().expect("this test"));
    child
        .args([
            "--exact",
            "hub::agentic_tests::chain::chain_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read);
    if dump {
        child.env("TAJI_CHAIN_DUMP", "1");
    }
    let first = child.output().expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&read).expect("the first life's"))
            .expect("json");
    (tmp, before, Store::new(root))
}

/// With `catalog.db` and `taji.duckdb` gone a vendor that panics answers the JSON it
/// answered byte for byte, the held rows carry the figures they carried, and every
/// pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    let (_tmp, before, store) = rebuilt(false);
    let again = from_the_store(
        &chain_unit("equity:AAPL", &[]),
        &store,
        before["at"].as_i64().unwrap(),
    );
    assert_eq!(before["answer"].to_string(), again.to_string());
    assert_eq!(again["rows"].as_array().map(Vec::len), Some(6), "{again}");
    let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(was.len(), 6, "{before}");
    assert_eq!(read_held(&store, before["day"].as_str().unwrap()), was);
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
    assert_eq!(errors.len(), 2, "the vendor's pull and the held chain's");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}

/// A dumped held chain stays dumped through a rebuild of the pull that answered it.
#[test]
fn a_rebuild_does_not_resurrect_a_dumped_chain() {
    let (_tmp, before, store) = rebuilt(true);
    store.settled().expect("open");
    assert!(read_held(&store, before["day"].as_str().unwrap()).is_empty());
}
