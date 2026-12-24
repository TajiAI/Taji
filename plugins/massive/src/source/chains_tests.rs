//! Massive's chain read keeps every page of its snapshot and an open replays it.

use std::collections::BTreeMap;
use std::future::Ready;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::data_request::Access;
use taji_brokerage::egress::harness::fixed;
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use taji_plugin::vendor::ClassGrant;
use taji_plugin::vendor::Source;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;
use taji_trading::hub::Hub;
use taji_trading::hub::fake::serve_read;
use taji_trading::hub::fake::{self, FakeStream, store as a_store};
use taji_trading::hub::products;
use taji_trading::hub::store::{self, Store};

const KEY: &str = "mk-CHAINKEY-0000";
const SNAPSHOTS: &str = "/v3/snapshot/options/AAPL";

/// `AAPL<expiry>[CP]<strike>`, an expiry `days` on from `now`.
fn occ(now: i64, days: i64, right: char, strike: u32) -> String {
    let expiry = jiff::Timestamp::from_second(now + days * 86_400)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date();
    format!(
        "AAPL{}{right}{:08}",
        expiry.strftime("%y%m%d"),
        strike * 1000
    )
}

/// A contract snapshot quoted a minute before `now`.
fn snapshot(now: i64, contract: &str, bid: f64, ask: f64, delta: f64) -> Value {
    json!({
        "details": {"ticker": format!("O:{contract}"), "shares_per_contract": 100,
                    "exercise_style": "american"},
        "day": {"volume": 10}, "open_interest": 62, "implied_volatility": 0.3,
        "last_quote": {"bid": bid, "ask": ask, "last_updated": (now - 60) * 1_000_000_000},
        "greeks": {"delta": delta, "gamma": 0.02, "theta": -0.1, "vega": 0.05},
        "underlying_asset": {"price": 270.5},
    })
}

/// A vendor on loopback behind the bearer header: two pages of snapshots, the
/// first naming the key in its `next_url` as the vendor's own sometimes does.
async fn vendor(now: i64) -> MockServer {
    timed(now).await.0
}

/// [`vendor`], and the UTC µs its last page was last asked for.
async fn timed(now: i64) -> (MockServer, Arc<AtomicI64>) {
    let server = MockServer::start().await;
    let last = Arc::new(AtomicI64::new(i64::MAX));
    let asked = Arc::clone(&last);
    let get = || {
        Mock::given(method("GET"))
            .and(path(SNAPSHOTS))
            .and(header("authorization", format!("Bearer {KEY}").as_str()))
    };
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    let (call, put) = (occ(now, 14, 'C', 270), occ(now, 14, 'P', 270));
    get()
        .and(query_param("cursor", "c2"))
        .respond_with(move |_: &wiremock::Request| {
            asked.store(taji_plugin::clock::now().as_microsecond(), SeqCst);
            ok(json!({"results": [snapshot(now, &put, 3.0, 3.2, -0.4)]}))
        })
        .with_priority(1)
        .mount(&server)
        .await;
    get()
        .respond_with(ok(json!({
            "results": [snapshot(now, &call, 2.0, 2.2, 0.5)],
            "next_url": format!("https://api.massive.com{SNAPSHOTS}?cursor=c2&limit=250&apiKey={KEY}"),
        })))
        .mount(&server)
        .await;
    (server, last)
}

/// The sources, Massive's client dialing `base`.
fn seated(base: &str) -> Vec<Arc<dyn Source>> {
    let massive = super::Massive::default();
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    massive.seat_client(crate::MassiveClient::new(login, base));
    vec![Arc::new(massive)]
}

/// Massive's options granted realtime on `hub`.
fn grant(hub: &Hub) {
    let realtime = ClassGrant {
        access: Some(Access::Realtime),
        ..ClassGrant::default()
    };
    fake::seat_grants(
        hub,
        crate::provider(),
        BTreeMap::from([(InstrumentClass::Option, Some(realtime))]),
    );
}

fn aapl() -> Subject {
    "equity:AAPL".parse().expect("an item")
}

fn chain_unit(words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(aapl()),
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

fn stamped_at(body: &Value) -> i64 {
    serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
        .expect("a stamp")
        .as_second()
}

/// `ask` read off a fresh vendor into a fresh store: the live answer and the pull.
async fn read_live(ask: &Unit) -> (Value, store::PullRow, MockServer) {
    let now = taji_plugin::clock::now().as_second();
    let server = vendor(now).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        seated(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    grant(&hub);
    let live = fake::serve_product(&hub, crate::provider(), ask, &store)
        .await
        .expect("a chain");
    store.settled().expect("landed");
    (live, the_pull(&store), server)
}

/// A chain's pull and a listing's (`strikes=0`): `format`, a body as long as
/// `body_len`, one `request` entry per call in order, no key, token or header
/// anywhere in it or the body, and no price on the one pull of a flat-rate key.
/// The replay of that one body is the live answer, pages in order.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_every_call_and_no_key_and_replays_to_its_live_answer() {
    for (words, rows, status) in [(vec![], 2, "ok"), (vec![("strikes", "0")], 0, "empty")] {
        let ask = chain_unit(&words);
        let (live, pull, server) = read_live(&ask).await;
        let body = pull.body.as_deref().expect("a body");
        let text = String::from_utf8(body.to_vec()).expect("text");
        let request = pull.request.to_string();
        for haystack in [text.to_lowercase(), request.to_lowercase()] {
            for secret in [KEY, "apikey", "bearer", "authorization"] {
                assert!(
                    !haystack.contains(&secret.to_lowercase()),
                    "{words:?}: {secret}"
                );
            }
        }
        assert_eq!(
            pull.format.as_deref(),
            Some(crate::CHAINS_FORMAT),
            "{words:?}"
        );
        assert_eq!(pull.status, status, "{words:?}");
        assert_eq!(pull.cost_usd, rust_decimal::Decimal::ZERO, "{words:?}");
        assert!(!products::metered(crate::provider()));
        assert_eq!(
            pull.body_len,
            Some(i64::try_from(body.len()).unwrap()),
            "{words:?}"
        );
        let calls = pull.request.as_array().expect("calls");
        let urls: Vec<&str> = calls.iter().map(|c| c["url"].as_str().unwrap()).collect();
        let url = format!("{}{SNAPSHOTS}", server.uri());
        assert_eq!(urls, [url.as_str(); 2], "{words:?}");
        assert_eq!(calls[1]["params"]["cursor"], "c2", "{words:?}");
        assert!(text.contains("cursor=c2"), "the page link is kept: {text}");
        let body = Bytes::from(text);
        let (_, told) = crate::chain_snapshots(std::slice::from_ref(&body)).expect("the body");
        assert!(told["answered_us"].is_i64(), "{told}");

        let mut replay = fake::parse(
            crate::provider(),
            crate::CHAINS_FORMAT,
            &[body],
            &ask,
            stamped_at(&live),
        )
        .expect("the parse");
        replay["source"] = live["source"].clone();
        replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
        assert_eq!(replay, live, "{words:?}");
        assert_eq!(live["rows"].as_array().map(Vec::len), Some(rows), "{live}");
        assert_eq!(live["spot"].to_string().trim_matches('"'), "270.5");
        if rows == 0 {
            assert_eq!(live["expiries"].as_array().map(Vec::len), Some(1), "{live}");
        }
    }
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), crate::provider()),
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

/// The stamp and every held row's `knowable_us` are past the ask of the read's last page,
/// so past every page's answer but its own, and a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_plugin::clock::now().as_second();
    let (server, last_asked) = timed(now).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(crate::provider(), FakeStream::new())],
        seated(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    grant(&hub);
    let policy = Policy {
        provider: Some(crate::provider()),
        ..Policy::default()
    };
    hub.fetch_cut(&products::chain_ask(&aapl(), ""), &policy)
        .await
        .expect("a read");
    store.settled().expect("landed");
    let answered = last_asked.load(SeqCst);
    let day = jiff::Timestamp::from_microsecond(answered)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), crate::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 2);
    for (ts, knowable, _) in &held {
        assert!(*ts >= answered, "{ts} before {answered}");
        assert!(*knowable >= answered, "{knowable} before {answered}");
    }
    let refused = fake::parse(
        crate::provider(),
        crate::CHAINS_FORMAT,
        &[Bytes::from_static(b"{\"results\":[]}")],
        &chain_unit(&[]),
        now,
    );
    assert!(refused.is_err(), "{refused:?}");
}

/// What the store alone answers: the vendor would panic.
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

/// The first life of the rebuild test: a whole read off the vendor, then what the
/// store answers and holds, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let now = taji_plugin::clock::now().as_second();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor(now));
    let store = Store::new(root.into());
    let hub = Hub::sourced(
        vec![(crate::provider(), FakeStream::new())],
        seated(&server.uri()),
        rt.handle().clone(),
        store.clone(),
    );
    grant(&hub);
    let policy = Policy {
        provider: Some(crate::provider()),
        ..Policy::default()
    };
    rt.block_on(hub.fetch_cut(&products::chain_ask(&aapl(), ""), &policy))
        .expect("a read");
    store.settled().expect("landed");
    let at = the_pull(&store).done_utc.expect("landed");
    let answer = from_the_store(&chain_unit(&[]), &store, at);
    let day = jiff::Timestamp::from_second(stamped_at(&answer))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"at": at, "day": day, "answer": answer, "held": held}).to_string(),
    )
    .expect("written");
}

/// With `catalog.db` and `taji.duckdb` gone a vendor that panics answers the JSON it
/// answered byte for byte, the held rows carry the figures they carried, and every
/// pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", "source::chains_tests::chain_child", "--ignored"])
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
    fake::admit(&super::FACTS);
    let store = Store::new(root);
    let again = from_the_store(&chain_unit(&[]), &store, before["at"].as_i64().unwrap());
    assert_eq!(before["answer"].to_string(), again.to_string());
    assert_eq!(again["rows"].as_array().map(Vec::len), Some(2), "{again}");
    let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(was.len(), 2, "{before}");
    assert!(was.iter().all(|row| row.contains("delta: Some")), "{was:?}");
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

/// Reads, writes and dumps mixed: a chain with its contracts, a range with its
/// tail, a registration, a tail dump refused mid-fetch, then the chain's dump.
/// After each step the store rebuilt from its log alone holds what it holds.
/// The news is read at a pinned instant, open or past the close: a story that
/// day is its range's or its tail's by the clock, never the test's.
#[tokio::test(flavor = "multi_thread")]
async fn a_mixed_day_rebuilds_to_the_live_store_with_the_market_open_and_past_the_close() {
    for (case, clock) in [
        ("open, 2026-12-01 13:00 ET", 1_796_148_000),
        ("past the close, 2026-12-01 17:00 ET", 1_796_162_400),
    ] {
        eprintln!("case: {case}");
        a_mixed_day(clock).await;
    }
}

/// Says so on `arrived` as each request comes, and answers its template once `held`'s sender is gone.
struct Arrives {
    answer: ResponseTemplate,
    arrived: tokio::sync::mpsc::UnboundedSender<()>,
    held: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl wiremock::Respond for Arrives {
    fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
        let _ = self.arrived.send(());
        let _ = self.held.lock().unwrap().recv_timeout(crate::tests::HANG);
        self.answer.clone()
    }
}

async fn a_mixed_day(clock: i64) {
    let now = taji_plugin::clock::now().as_second();
    let server = vendor(now).await;
    let story = |n: i64, at: i64| {
        let published = jiff::Timestamp::from_second(at).expect("a time");
        json!({"id": n.to_string(), "title": format!("story {n}"),
               "published_utc": published.to_string(), "tickers": ["AAPL"],
               "publisher": {"name": "p"}, "article_url": "https://x.test"})
    };
    let jan_2 = 1_704_153_600;
    let (arrived, mut arrival) = tokio::sync::mpsc::unbounded_channel();
    let held = Arc::new(Mutex::new(mpsc::channel().1));
    Mock::given(method("GET"))
        .and(path("/v2/reference/news"))
        .respond_with(Arrives {
            answer: ResponseTemplate::new(200)
                .set_body_json(json!({"results": [story(1, jan_2 + 3_600), story(2, clock - 60)]})),
            arrived,
            held: held.clone(),
        })
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(crate::provider(), FakeStream::new())],
        seated(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    grant(&hub);
    let policy = Policy {
        provider: Some(crate::provider()),
        ..Policy::default()
    };
    hub.fetch_cut(&products::chain_ask(&aapl(), ""), &policy)
        .await
        .expect("a chain");
    let chain = the_pull(&store).dataset;
    let contracts = store.contents()["taji.duckdb contracts"].clone();
    assert!(!contracts.is_empty(), "the chain's contracts are kept");
    store.assert_rebuilds();

    let news = Unit {
        product: DataProduct::News,
        class: InstrumentClass::Equity,
        from: Some(jan_2),
        // Past tomorrow, so the read keeps a tail.
        to: Some(clock + 2 * 86_400),
        ..chain_unit(&[])
    };
    fake::serve_product_at(&hub, crate::provider(), &news, &store, clock)
        .await
        .expect("the news");
    store.settled().expect("landed");
    let tail = store::ProductKey {
        asked: Some("tail=1".into()),
        ..fake::key(&news, crate::provider())
    };
    assert!(store.newest(&tail, i64::MAX).is_some(), "its tail is held");
    store.assert_rebuilds();

    let registration = store::Provenance {
        id: store::custom_id("vix1d", 1),
        origin: store::Origin::Custom(store::Custom {
            name: "vix1d".into(),
            version: 1,
            sha256: "0".repeat(64),
            kind: store::Kind::Series,
            columns: vec!["value".into()],
            source: "CBOE".into(),
            url: None,
            how: None,
            available: Some(store::Available::LocalTime {
                local_time: "20:00".into(),
                zone: "UTC".into(),
            }),
            from_utc: Some(jan_2),
            to_utc: Some(jan_2),
            arrived: Vec::new(),
        }),
        fetched_at_utc: jan_2,
        cost_usd: rust_decimal::Decimal::ZERO,
        rows: 1,
        desk_id: "desk-a".into(),
    };
    let table = store::Table {
        columns: vec!["value".into()],
        rows: vec![(jan_2, vec![1.5])],
    };
    store::write_table(&store.root, &registration, &table).expect("registered");
    store.assert_rebuilds();

    let tail_dataset = store::layout::dataset_id(&store::product_id(&tail));
    while arrival.try_recv().is_ok() {}
    let again = Unit {
        refresh: true,
        ..news.clone()
    };
    let (hold, answer) = mpsc::channel();
    *held.lock().unwrap() = answer;
    let (read, said) = tokio::join!(
        fake::serve_product_at(&hub, crate::provider(), &again, &store, clock),
        async {
            arrival.recv().await.expect("the news asked again");
            let said = store.dump(tail_dataset);
            drop(hold);
            said
        }
    );
    read.expect("the news again");
    assert_eq!(
        said,
        Err(store::Refused::Busy),
        "the tail waits out its range"
    );
    store.assert_rebuilds();

    store.dump(chain).expect("the chain's pull dumped");
    assert_eq!(
        store.contents()["taji.duckdb contracts"],
        contracts,
        "its contracts stand"
    );
    store.assert_rebuilds();
    store.dump(tail_dataset).expect("landed, the tail dumps");
    store.assert_rebuilds();
}
