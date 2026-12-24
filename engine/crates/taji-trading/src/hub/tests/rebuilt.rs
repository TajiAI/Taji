//! What a pull keeps of a vendor's answer, and that a store rebuilt off its log alone answers
//! what the live read answered: one body each for a chain, the stored products and bars, a row a
//! vendor. A vendor's file gives its row: its fake, its asks and what its answers hold.
//!
//! A rebuild row lives twice. Its first life is a `*_child` run as a process of its own, so
//! nothing of it but the store and what it read there outlives it.

use std::any::Any;
use std::future::Ready;

use tokio::runtime::Runtime;

use super::super::products::{self, serve_read};
use super::super::store::PullRow;
use super::*;

/// What a row reads with. `next` makes its fake answer the `n`th ask; the fake is up until the
/// seat is dropped.
pub(crate) struct Seat<T> {
    pub reads: T,
    pub next: Box<dyn Fn(usize)>,
    pub _fake: Box<dyn Any>,
}

impl<T> Seat<T> {
    /// A seat over a fake that answers every ask as it stands.
    pub fn over(reads: T, fake: impl Any) -> Self {
        Self {
            reads,
            next: Box::new(|_| ()),
            _fake: Box::new(fake),
        }
    }
}

/// `run` on every row at once, each on a thread named for its vendor; then the vendors whose row
/// failed.
fn each<T: Send>(rows: Vec<(ProviderId, T)>, run: impl Fn(ProviderId, T) + Sync) {
    let run = &run;
    let failed: Vec<&str> = std::thread::scope(|scope| {
        let running: Vec<_> = (rows.into_iter())
            .map(|(provider, row)| {
                let thread = std::thread::Builder::new()
                    .name(provider.wire().into())
                    .spawn_scoped(scope, move || run(provider, row))
                    .expect("a thread");
                (provider.wire(), thread)
            })
            .collect();
        (running.into_iter())
            .filter_map(|(vendor, thread)| thread.join().is_err().then_some(vendor))
            .collect()
    });
    assert!(failed.is_empty(), "the rows that failed: {failed:?}");
}

fn runtime() -> Runtime {
    Runtime::new().expect("a runtime")
}

/// A child's whole run: the row of `TAJI_STORE_CRASH_VENDOR` lived over the store at
/// `TAJI_STORE_CRASH_ROOT`, and what `live` read of it written to `TAJI_STORE_CRASH_READ`.
fn first_life<T>(
    rows: Vec<(ProviderId, T)>,
    live: impl FnOnce(ProviderId, T, &Runtime, &Store) -> Value,
) {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let vendor = std::env::var("TAJI_STORE_CRASH_VENDOR").expect("whose");
    let (provider, row) = (rows.into_iter())
        .find(|(provider, _)| provider.wire() == vendor)
        .expect("its row");
    let read = live(provider, row, &runtime(), &Store::new(root.into()));
    let to = std::env::var("TAJI_STORE_CRASH_READ").expect("where");
    std::fs::write(to, read.to_string()).expect("written");
}

/// `provider`'s row lived in `child`, then everything derived deleted: what the child read, and
/// the store reopened on its log.
fn second_life(
    child: &str,
    provider: ProviderId,
    env: &[(&str, &str)],
) -> (tempfile::TempDir, Value, Store) {
    let tmp = tempfile::tempdir().expect("a root");
    let (root, read) = (tmp.path().join("store"), tmp.path().join("read"));
    // The child's clock runs a minute behind this one's: an ask off the clock is another key.
    let clock = std::env::var("TAJI_CLOCK").expect("a pinned clock");
    let (instant, anchor) = clock.split_once('@').expect("a flowing clock");
    let instant: jiff::Timestamp = instant.parse().expect("its instant");
    let behind = instant - jiff::SignedDuration::from_mins(1);
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", &format!("hub::tests::rebuilt::{child}")])
        .arg("--ignored")
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read)
        .env("TAJI_STORE_CRASH_VENDOR", provider.wire())
        .env("TAJI_CLOCK", format!("{behind}@{anchor}"))
        .envs(env.iter().copied())
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    // A child that ran no test exits clean too.
    let read = std::fs::read_to_string(&read)
        .unwrap_or_else(|e| panic!("{child} wrote no answer, {e}: {first:?}"));
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let read = serde_json::from_str(&read).expect("json");
    (tmp, read, Store::new(root))
}

/// What the store alone answers `ask` at `now`: the vendor would panic.
fn from_the_store(
    rt: &Runtime,
    provider: ProviderId,
    ask: &Unit,
    store: &Store,
    now: i64,
) -> Value {
    rt.block_on(serve_read(
        ask,
        provider,
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// Every pull's `applied.error`, oldest first.
pub(crate) fn applied(store: &Store) -> Vec<Option<String>> {
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors = errors.query_map([], |r| r.get(0)).expect("rows");
    errors.collect::<Result<_, _>>().expect("errors")
}

/// `pull` keeps an `ok` or an `empty` answer in `format`, its body as long as it says, and none of
/// `secrets` in any case.
fn assert_kept(pull: &PullRow, format: &str, status: &str, secrets: &[&str]) {
    assert_eq!(pull.format.as_deref(), Some(format), "{:?}", pull.ask);
    assert_eq!(pull.status, status, "{:?}", pull.ask);
    let body = pull.body.as_deref().unwrap_or_default();
    assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
    let body = std::str::from_utf8(body).expect("text");
    let told = format!("{} {body}", pull.request).to_lowercase();
    for secret in secrets {
        assert!(!told.contains(&secret.to_lowercase()), "{secret} in {told}");
    }
}

fn len(rows: &Value) -> Option<usize> {
    rows.as_array().map(Vec::len)
}

/// A vendor's chain of one item.
pub(crate) struct Chain {
    pub seat: fn(&Runtime, &Store) -> Seat<Arc<Hub>>,
    /// Each read, the whole chain first, and the rows and expiries its answer holds.
    pub reads: Vec<(Unit, usize, usize)>,
    /// Whether [`a_rebuild_does_not_resurrect_a_dumped_chain`] is asked of it: a dump is the
    /// store's own, so not of every vendor.
    pub dumped: bool,
}

fn chains() -> Vec<(ProviderId, Chain)> {
    vec![
        (taji_alpaca::provider(), alpaca::raw_tests::chain()),
        (taji_ibkr::provider(), ibkr::chain_tests::chain()),
        (
            taji_robinhood::provider(),
            crate::hub::agentic_tests::chain::chain(),
        ),
        (taji_schwab::provider(), schwab::chain_tests::chain()),
        (taji_yahoo::provider(), raw_yahoo_chains::chain()),
    ]
}

/// The rows held of the chain `ask` reads on `day`.
fn held_rows(store: &Store, provider: ProviderId, ask: &Unit, day: &Value) -> Vec<String> {
    let id = store::chain_id(ask.asked.as_ref().expect("an item"), provider);
    let day = day.as_str().expect("a day");
    store::read_chain(&store.root, &id, day, i64::MIN, i64::MAX, i64::MAX)
        .expect("the day")
        .iter()
        .map(|row| format!("{row:?}"))
        .collect()
}

/// Every read off the vendor, then what the store answers and holds of them;
/// `TAJI_CHAIN_DUMP` set, the held chain is then dumped.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    first_life(chains(), |provider, row, rt, store| {
        let seat = (row.seat)(rt, store);
        let policy = Policy {
            provider: Some(provider),
            ..Policy::default()
        };
        for (i, (ask, ..)) in row.reads.iter().enumerate() {
            (seat.next)(i);
            let words: Vec<String> = (ask.words.iter())
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            let get = products::chain_ask(ask.asked.as_ref().expect("an item"), &words.join("&"));
            rt.block_on(seat.reads.fetch_cut(&get, &policy))
                .expect("a read");
            store.settled().expect("landed");
        }
        let ats: Vec<i64> = (store.pull_rows().expect("the log").iter())
            .filter(|pull| pull.product == "chains" && pull.ask["local"] != true)
            .map(|pull| pull.done_utc.expect("landed"))
            .collect();
        assert_eq!(ats.len(), row.reads.len(), "a vendor's pull a read");
        let answers: Vec<Value> = (row.reads.iter().zip(&ats))
            .map(|((ask, ..), at)| from_the_store(rt, provider, ask, store, *at))
            .collect();
        let stamp: jiff::Timestamp =
            serde_json::from_value(answers[0]["ts"].clone()).expect("a stamp");
        let day = json!(
            stamp
                .in_tz("America/New_York")
                .expect("New York")
                .date()
                .to_string()
        );
        let whole = &row.reads[0].0;
        let held = held_rows(store, provider, whole, &day);
        if std::env::var("TAJI_CHAIN_DUMP").is_ok() {
            let id = store::chain_id(whole.asked.as_ref().expect("an item"), provider);
            store
                .dump(store::layout::dataset_id(&id))
                .expect("the dump");
        }
        json!({"ats": ats, "day": day, "answers": answers, "held": held})
    });
}

/// With everything derived gone a vendor that panics answers the JSON it answered byte for byte,
/// the held rows carry the figures they carried, and every pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    each(chains(), |provider, row| {
        let (_tmp, before, store) = second_life("chain_child", provider, &[]);
        let rt = runtime();
        for (i, (ask, rows, expiries)) in row.reads.iter().enumerate() {
            let at = before["ats"][i].as_i64().expect("its instant");
            let again = from_the_store(&rt, provider, ask, &store, at);
            assert_eq!(
                before["answers"][i].to_string(),
                again.to_string(),
                "{ask:?}"
            );
            assert_eq!(len(&again["rows"]), Some(*rows), "{again}");
            assert_eq!(len(&again["expiries"]), Some(*expiries), "{again}");
        }
        let (whole, rows, _) = &row.reads[0];
        let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
        assert_eq!(was.len(), *rows, "{before}");
        assert!(was.iter().all(|row| row.contains("delta: Some")), "{was:?}");
        assert_eq!(held_rows(&store, provider, whole, &before["day"]), was);
        let errors = applied(&store);
        assert_eq!(
            errors.len(),
            row.reads.len() + 1,
            "each read's pull and the held chain's"
        );
        assert!(errors.iter().all(Option::is_none), "{errors:?}");
    });
}

/// A dumped held chain stays dumped through a rebuild of the pull that answered it.
#[test]
fn a_rebuild_does_not_resurrect_a_dumped_chain() {
    let mut rows = chains();
    rows.retain(|(_, row)| row.dumped);
    each(rows, |provider, row| {
        let (_tmp, before, store) =
            second_life("chain_child", provider, &[("TAJI_CHAIN_DUMP", "1")]);
        assert_ne!(before["held"], json!([]), "held until its dump");
        store.settled().expect("open");
        let held = held_rows(&store, provider, &row.reads[0].0, &before["day"]);
        assert!(held.is_empty(), "{held:?}");
    });
}

/// The format a product's pull holds, the vendor calls it names, and its ask. With no call it is an
/// `empty` pull with nothing to replay.
pub(crate) type Stored = (&'static str, usize, Unit);

/// A vendor's every stored product.
pub(crate) struct Products {
    /// Seated at the instant its asks are of.
    pub seat: fn(&Runtime, &Store, i64) -> Seat<Arc<Hub>>,
    pub asks: fn(i64) -> Vec<Stored>,
    pub secrets: &'static [&'static str],
    /// Whether an entry of a pull's `request` is a call of the vendor's.
    pub call: fn(&Value) -> bool,
    /// How many JSON documents the body of so many calls holds, none of no call.
    pub documents: fn(usize) -> usize,
    /// What else its pulls and the live answers hold, in the asks' order.
    pub kept: fn(&[PullRow], &[Value]),
    /// What else its answers and the rebuilt store hold, the answers in the asks' order.
    pub answers: fn(&[Value], &Store),
}

fn stored_products() -> Vec<(ProviderId, Products)> {
    vec![
        (
            taji_alpaca::provider(),
            crate::hub::raw::tests::stored_products(),
        ),
        (taji_ibkr::provider(), ibkr::raw_tests::stored_products()),
        (
            taji_schwab::provider(),
            schwab::raw_tests::stored_products(),
        ),
        (taji_tradovate::provider(), raw_tradovate::stored_products()),
        (
            taji_yahoo::provider(),
            raw_yahoo_products::stored_products(),
        ),
    ]
}

/// Every ask of `row` at `now` read off the vendor into `store`, and what each answered.
fn read_products(
    provider: ProviderId,
    row: &Products,
    rt: &Runtime,
    store: &Store,
    now: i64,
) -> (Vec<Stored>, Vec<Value>) {
    let seat = (row.seat)(rt, store, now);
    ((row.asks)(now).into_iter().enumerate())
        .map(|(i, stored)| {
            (seat.next)(i);
            let answer = rt
                .block_on(seat.reads.serve_product(provider, &stored.2, store))
                .unwrap_or_else(|e| panic!("{:?}: {e}", stored.2));
            // The roster an ask queued is held before the next ask reads it.
            store.settled().expect("landed");
            (stored, answer)
        })
        .unzip()
}

/// Each pull: `format`, the vendor's documents in `body`, `request` its calls and no secret.
#[test]
fn a_stored_product_keeps_its_raw_answer() {
    each(stored_products(), |provider, row| {
        let (_tmp, store) = store();
        let now = taji_types::clock::now().as_second();
        let (asks, answers) = read_products(provider, &row, &runtime(), &store, now);
        let pulls = store.pull_rows().expect("the log");
        assert_eq!(pulls.len(), asks.len(), "one pull an ask: {pulls:?}");
        for ((pull, (format, calls, ask)), answer) in pulls.iter().zip(&asks).zip(&answers) {
            let calls = *calls;
            let status = if calls == 0 { "empty" } else { "ok" };
            assert_kept(pull, format, status, row.secrets);
            assert_eq!(len(&pull.request), Some(calls), "{ask:?}: {}", pull.request);
            let entries = pull.request.as_array().expect("calls");
            assert!(entries.iter().all(row.call), "{ask:?}: {entries:?}");
            let body = pull.body.as_deref().unwrap_or_default();
            let documents = serde_json::Deserializer::from_slice(body)
                .into_iter::<Value>()
                .collect::<Result<Vec<_>, _>>()
                .expect("json");
            assert_eq!(documents.len(), (row.documents)(calls), "{ask:?}");
            assert!(
                calls > 0 || answer["rows"] == json!([]),
                "{ask:?}: {answer}"
            );
        }
        (row.kept)(&pulls, &answers);
    });
}

/// Every ask read off the vendor, then what the store answers each and at what instant.
#[test]
#[ignore = "a rebuild test's first life"]
fn products_child() {
    first_life(stored_products(), |provider, row, rt, store| {
        let asked = taji_types::clock::now().as_second();
        let (asks, _) = read_products(provider, &row, rt, store, asked);
        let now = taji_types::clock::now().as_second();
        let read: Vec<Value> = (asks.iter())
            .map(|(_, _, ask)| from_the_store(rt, provider, ask, store, now))
            .collect();
        json!({"asked": asked, "now": now, "read": read})
    });
}

/// With everything derived gone a vendor that panics answers every product the JSON it answered,
/// byte for byte, every pull clean.
#[test]
fn a_rebuild_answers_every_product_from_the_log() {
    each(stored_products(), |provider, row| {
        let (_tmp, before, store) = second_life("products_child", provider, &[]);
        let rt = runtime();
        let now = before["now"].as_i64().expect("its instant");
        let asks = (row.asks)(before["asked"].as_i64().expect("what it asked"));
        let was = before["read"].as_array().expect("its reads");
        assert_eq!(was.len(), asks.len());
        for (was, (_, _, ask)) in was.iter().zip(&asks) {
            let again = from_the_store(&rt, provider, ask, &store, now);
            assert_ne!(again, Value::Null, "{ask:?}");
            assert_eq!(was.to_string(), again.to_string(), "{ask:?}");
        }
        (row.answers)(was, &store);
        let errors = applied(&store);
        assert_eq!(errors.len(), asks.len(), "{errors:?}");
        assert!(errors.iter().all(Option::is_none), "{errors:?}");
    });
}

type BarsSeat = Seat<Arc<dyn HistoricalData>>;

/// A vendor's bars.
pub(super) struct Bars {
    pub seat: fn(&Runtime) -> BarsSeat,
    pub asks: Vec<HistoryAsk>,
    /// What the rebuilt store also shows, given what it holds of each ask.
    pub rebuilt: fn(&Store, ProviderId, &[HistoryAsk], &[String]),
}

fn bars() -> Vec<(ProviderId, Bars)> {
    vec![
        (taji_alpaca::provider(), raw::alpaca_bars()),
        (taji_ibkr::provider(), raw_ibkr::bars()),
        (taji_massive::provider(), raw_massive::bars()),
        (taji_robinhood::provider(), raw_robinhood::bars()),
        (taji_schwab::provider(), raw::schwab_bars()),
        (taji_tradestation::provider(), raw::tradestation_bars()),
    ]
}

/// A restated series is `a`'s window at the new price, nothing before it.
pub(super) fn restated_alone(a: &HistoryAsk, held: &str) {
    let window = format!("[({}, {})]", a.from, a.to);
    assert!(held.starts_with(&window), "only the window is held: {held}");
    assert!(held.contains("20.5") && !held.contains("10.5"), "{held}");
}

/// `a`'s bars off the store alone: the vendor would panic.
pub(super) fn from_cache(store: &Store, provider: ProviderId, a: &HistoryAsk) -> Vec<OHLCV> {
    let answer = serve(
        a,
        provider,
        store,
        &Paid::default(),
        taji_types::clock::now().as_second(),
        (None, None),
        false,
        &|_, _, _| panic!("a vendor call"),
    )
    .expect("held");
    assert_eq!(answer.source, "cache", "{a:?}");
    answer.rows
}

/// Each ask holds rows and is served with no pull of its own.
pub(super) fn every_ask_held(
    store: &Store,
    provider: ProviderId,
    asks: &[HistoryAsk],
    again: &[String],
) {
    assert!(
        again.iter().all(|read| !read.contains("[]")),
        "something was held: {again:?}"
    );
    for a in asks {
        assert!(!from_cache(store, provider, a).is_empty(), "{a:?}");
    }
    assert_eq!(store.pull_rows().expect("the log").len(), asks.len());
}

/// What the store holds of each ask, read off nothing but the store.
fn held_bars(store: &Store, provider: ProviderId, asks: &[HistoryAsk]) -> Vec<String> {
    (asks.iter())
        .map(|a| {
            let interval = Interval::of_item(a.timeframe, &a.item);
            let held = store
                .find(
                    &a.item.key().to_uppercase(),
                    interval,
                    a.adjustment,
                    Some(provider),
                    a.session,
                )
                .expect("held");
            let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
            format!("{:?} {:?} {:?}", held.held(), held.sessions(), rows)
        })
        .collect()
}

/// Every ask read off the vendor, then what the store holds of each.
#[test]
#[ignore = "a rebuild test's first life"]
fn bars_child() {
    first_life(bars(), |provider, row, rt, store| {
        let seat = (row.seat)(rt);
        let hub = stored_hub(rt, store);
        for (i, a) in row.asks.iter().enumerate() {
            (seat.next)(i);
            let served = hub
                .many_on(
                    std::slice::from_ref(a),
                    provider,
                    &seat.reads,
                    &Paid::default(),
                    false,
                )
                .block();
            assert!(served[0].is_ok(), "{a:?}: {served:?}");
            store.settled().expect("landed");
        }
        json!(held_bars(store, provider, &row.asks))
    });
}

/// With everything derived gone an open rebuilds each series from the log alone: the same bars,
/// the vendor gone with the first life and no client in this one.
#[test]
fn a_rebuild_answers_the_same_bars_from_the_log() {
    each(bars(), |provider, row| {
        let (_tmp, before, store) = second_life("bars_child", provider, &[]);
        let again = held_bars(&store, provider, &row.asks);
        assert_eq!(before, json!(again));
        (row.rebuilt)(&store, provider, &row.asks, &again);
    });
}

/// One bars ask, the body its pull keeps, the rows in it and the rows answered.
pub(super) type KeptPull = (HistoryAsk, String, i64, usize);

/// Bars off a vendor whose every answer is fixed, and what each pull keeps of it.
pub(super) struct KeptBars {
    pub seat: Box<dyn FnOnce(&Runtime) -> BarsSeat + Send>,
    pub format: &'static str,
    /// Each read's asks, a pull each.
    pub reads: Vec<Vec<KeptPull>>,
    /// What the pulls' `request`s hold, in the asks' order.
    pub requests: fn(&[Value]),
    pub secrets: &'static [&'static str],
}

fn kept_bars() -> Vec<(ProviderId, KeptBars)> {
    vec![
        (taji_alpaca::provider(), raw::alpaca_kept()),
        (taji_ibkr::provider(), raw_ibkr::kept()),
        (taji_massive::provider(), raw_massive::kept()),
        (taji_robinhood::provider(), raw_robinhood::kept()),
        (taji_schwab::provider(), raw::schwab_kept()),
        (taji_tradestation::provider(), raw::tradestation_kept()),
    ]
}

/// A bars pull keeps the vendor's bytes and its calls' words, and no secret.
#[test]
fn a_bars_pull_keeps_its_raw_answer() {
    each(kept_bars(), |provider, row| {
        let rt = runtime();
        let seat = (row.seat)(&rt);
        let (_tmp, store) = store();
        let hub = stored_hub(&rt, &store);
        for read in &row.reads {
            let asks: Vec<HistoryAsk> = read.iter().map(|(a, ..)| a.clone()).collect();
            let served = hub
                .many_on(&asks, provider, &seat.reads, &Paid::default(), false)
                .block();
            for (served, (a, _, _, rows)) in served.iter().zip(read) {
                let served = served.as_ref().unwrap_or_else(|e| panic!("{a:?}: {e}"));
                assert_eq!(served.rows.len(), *rows, "{a:?}");
            }
        }
        let pulls = store.pull_rows().expect("the log");
        let wants: Vec<_> = row.reads.iter().flatten().collect();
        assert_eq!(pulls.len(), wants.len(), "one pull an ask: {pulls:?}");
        for (pull, (a, body, rows, _)) in pulls.iter().zip(wants) {
            assert_kept(pull, row.format, "ok", row.secrets);
            let kept = String::from_utf8(pull.body.clone().expect("a body")).expect("text");
            assert_eq!(&kept, body, "{a:?}: the vendor's bytes");
            assert_eq!(pull.rows, Some(*rows), "{a:?}");
        }
        let requests: Vec<Value> = pulls.into_iter().map(|pull| pull.request).collect();
        (row.requests)(&requests);
    });
}
