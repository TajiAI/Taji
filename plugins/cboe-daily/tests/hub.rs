//! Cboe's daily index history on the hub: over a local vendor, one GET a
//! released day, the held rows when the vendor refuses, a top-up of the
//! released day alone, a redirect refused unfollowed, each row knowable 28
//! hours after its stamp, a stored page parsed again with no request, and a
//! read past the source's permits waiting for one; over a faked fetch, a lagged
//! span held to the newest released day.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use arrow::array::{AsArray, RecordBatch};
use arrow::datatypes::Int64Type;
use cboe_daily::source::Cboe;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::{
    DataProduct, Get, InstrumentClass, Policy, ProviderId, Source, Subject,
};
use taji_plugin::vendor::{Source as _, Unit, VendorError};
use taji_trading::hub::fake::{self, key, store as a_store};
use taji_trading::hub::store::{Store, layout, product_id};
use taji_trading::hub::{Hub, Vendors};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DAY: i64 = 86_400;
const VIX: &str = "/api/global/us_indices/daily_prices/VIX_History.csv";

fn vix() -> Subject {
    "index:$VIX".parse().expect("an index")
}

fn now() -> i64 {
    taji_plugin::clock::now().as_second()
}

/// `2026-09-01` as its UTC midnight.
fn day(date: &str) -> i64 {
    let date: jiff::civil::Date = date.parse().expect("a date");
    date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("in range")
        .timestamp()
        .as_second()
}

/// The weekdays' midnights in `[from, to)`.
fn weekdays(from: i64, to: i64) -> Vec<i64> {
    (from..to)
        .step_by(usize::try_from(DAY).expect("a day"))
        .filter(|ts| !matches!((ts / DAY + 4) % 7, 0 | 6))
        .collect()
}

/// Cboe's CSV of a row a day of `days`, each closing at `close(day)`.
fn csv(days: &[i64], close: impl Fn(i64) -> f64) -> String {
    let mut text = String::from("DATE,OPEN,HIGH,LOW,CLOSE\n");
    for ts in days {
        let date = jiff::Timestamp::from_second(*ts)
            .expect("a stamp")
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date();
        let c = close(*ts);
        text += &format!("{},15,17,14,{c}\n", date.strftime("%m/%d/%Y"));
    }
    text
}

/// A vendor answering `body` for `$VIX`'s file.
async fn vendor(body: String) -> MockServer {
    let server = MockServer::start().await;
    mount(&server, 200, body).await;
    server
}

async fn mount(server: &MockServer, status: u16, body: String) {
    Mock::given(method("GET"))
        .and(path(VIX))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(server)
        .await;
}

async fn asked(server: &MockServer) -> usize {
    server.received_requests().await.expect("recorded").len()
}

/// The hub over `store` with cboe-daily alone, on `server`, linked.
fn hub(server: &MockServer, store: &Store) -> Arc<Hub> {
    let hub = Hub::sourced(
        Vec::new(),
        vec![Arc::new(Cboe::at(server.uri()))],
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    fake::reseat(&hub, cboe_daily::provider());
    hub
}

/// Cboe's facts in the process's table, as a boot registers its source: a
/// test with no hub in hand reads the release lag off them.
fn registered() {
    let make = Arc::new(|| Arc::new(Cboe::new()) as _);
    (Vendors::default().add(vec![make], Vec::new(), Vec::new())).expect("registered");
}

/// `$VIX` from `from` to `to`, as the hub makes its unit at now.
fn unit(from: i64, to: i64) -> Unit {
    let g = Get {
        from: Some(from),
        ..Get::new(DataProduct::IndexDaily, vec![vix()], to)
    };
    fake::unit(&g, Some(&vix()), &Policy::default()).expect("a unit")
}

/// `$VIX`'s `index_daily` rows from `from` to `to` known at `at`, as `get`
/// answers them: their stamps and the part's source.
async fn read(hub: &Hub, (from, to): (i64, i64), at: Option<i64>) -> (Vec<i64>, Source) {
    let g = Get {
        from: Some(from),
        at,
        ..Get::new(DataProduct::IndexDaily, vec![vix()], to)
    };
    let answer = fake::reference_answer(hub, &g, &Policy::default(), now())
        .await
        .expect("answered");
    let [part] = answer.parts.as_slice() else {
        panic!("one part: {answer:?}")
    };
    assert_eq!(part.provider, Some(cboe_daily::provider()));
    let batch: &RecordBatch = part.rows.batch().expect("rows");
    let stamps = batch
        .column_by_name("ts_utc")
        .expect("ts_utc")
        .as_primitive::<Int64Type>()
        .values()
        .to_vec();
    (stamps, part.source)
}

fn stamps(body: &Value) -> Vec<i64> {
    body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["ts_utc"].as_i64().expect("a stamp"))
        .collect()
}

/// A read to now asks once, held to the newest released day; a second read
/// that day is the store's.
#[tokio::test(flavor = "multi_thread")]
async fn a_released_day_costs_one_get_and_a_second_read_none() {
    registered();
    let at = now();
    let released = fake::released(
        cboe_daily::provider(),
        DataProduct::IndexDaily,
        InstrumentClass::Index,
        "$VIX",
        at,
    )
    .expect("a lagged product");
    let days = weekdays(released - 21 * DAY, released + 2 * DAY);
    let server = vendor(csv(&days, |_| 16.0)).await;
    let (_tmp, store) = a_store();
    let hub = hub(&server, &store);
    let span = (released - 14 * DAY, at);
    let held: Vec<i64> = days
        .iter()
        .copied()
        .filter(|ts| (span.0..released).contains(ts))
        .collect();
    let (first, source) = read(&hub, span, None).await;
    assert_eq!((first, source), (held.clone(), Source::Vendor));
    store.settled().expect("landed");
    let (again, source) = read(&hub, span, None).await;
    assert_eq!((again, source), (held, Source::Store));
    assert_eq!(asked(&server).await, 1);
}

/// A vendor's 500 on a top-up answers the held rows with its status and
/// words, and the held span stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_500_answers_the_held_rows_with_the_vendors_words() {
    let (from, to) = (day("2026-09-08"), day("2026-09-15"));
    let days = weekdays(day("2026-08-24"), day("2026-09-30"));
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(VIX))
        .respond_with(ResponseTemplate::new(200).set_body_string(csv(&days, |_| 16.0)))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount(&server, 500, "upstream down".into()).await;
    let (_tmp, store) = a_store();
    let hub = hub(&server, &store);
    let held = fake::serve_product(&hub, cboe_daily::provider(), &unit(from, to), &store)
        .await
        .expect("held");
    store.settled().expect("landed");
    let wider = unit(from - 7 * DAY, to);
    let body = fake::serve_product(&hub, cboe_daily::provider(), &wider, &store)
        .await
        .expect("the held rows");
    let error = body["error"].as_str().expect("the vendor's words");
    assert!(
        error.contains("500") && error.contains("upstream down"),
        "{error}"
    );
    assert_eq!(stamps(&body), stamps(&held), "{body}");
    let span = store
        .range(&key(&wider, cboe_daily::provider()))
        .expect("held");
    assert_eq!((span.from_utc, span.to_utc), (from, to));
    assert_eq!(asked(&server).await, 2);
}

/// A day on asks the overlap day and the new one alone; a row the vendor
/// restated inside the overlap costs one GET more and replaces the span.
#[tokio::test(flavor = "multi_thread")]
async fn a_top_up_adds_only_the_released_day_and_a_restated_row_replaces_the_span() {
    let from = day("2026-09-01");
    let (tue, wed, thu) = (day("2026-09-15"), day("2026-09-16"), day("2026-09-17"));
    let days = weekdays(day("2026-08-24"), day("2026-09-30"));
    let server = vendor(csv(&days, |_| 16.0)).await;
    let (_tmp, store) = a_store();
    let hub = hub(&server, &store);
    let serve = |to: i64| {
        let (hub, store) = (hub.clone(), store.clone());
        async move {
            let body = (fake::serve_product(&hub, cboe_daily::provider(), &unit(from, to), &store))
                .await
                .expect("served");
            store.settled().expect("landed");
            body
        }
    };
    serve(tue).await;
    let body = serve(wed).await;
    assert_eq!(stamps(&body).last(), Some(&tue));
    let pulls = store.pull_rows().expect("the log");
    let ask = &pulls.last().expect("the top-up").ask;
    assert_eq!(
        (ask["from"].as_i64(), ask["to"].as_i64()),
        (Some(tue - DAY), Some(wed))
    );
    assert_eq!(asked(&server).await, 2);

    server.reset().await;
    mount(
        &server,
        200,
        csv(&days, |ts| if ts == tue { 21.5 } else { 16.0 }),
    )
    .await;
    let body = serve(thu).await;
    assert_eq!(asked(&server).await, 2, "the piece, then the whole span");
    let key = key(&unit(from, thu), cboe_daily::provider());
    let span = store.range(&key).expect("held");
    assert_eq!((span.from_utc, span.to_utc), (from, thu));
    let rows = store.load(&key, from, thu).expect("rows");
    let close = |ts: i64| -> Option<String> {
        let (_, row) = rows.iter().find(|(at, _)| *at == ts)?;
        serde_json::from_str::<Value>(row).ok()?["close"]
            .as_str()
            .map(String::from)
    };
    assert_eq!(
        (close(tue).as_deref(), close(wed).as_deref()),
        (Some("21.5"), Some("16")),
        "{body}"
    );
}

/// A redirect is Cboe's refusal in its status, and where it points is never
/// asked: a 302 on the same host, and a 307 to another, as `cdn.cboe.com`
/// answers (measured 2026-11-11).
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_is_the_vendors_refusal_and_is_never_followed() {
    for (status, elsewhere) in [(302_u16, false), (307, true)] {
        let moved = vendor(csv(&[day("2026-09-08")], |_| 1.0)).await;
        let server = MockServer::start().await;
        let location = if elsewhere {
            format!("{}{VIX}", moved.uri())
        } else {
            format!("{}/elsewhere", server.uri())
        };
        Mock::given(method("GET"))
            .and(path(VIX))
            .respond_with(
                ResponseTemplate::new(status).insert_header("Location", location.as_str()),
            )
            .mount(&server)
            .await;
        Mock::given(path("/elsewhere"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(csv(&[day("2026-09-08")], |_| 1.0)),
            )
            .mount(&server)
            .await;
        let (_tmp, store) = a_store();
        let hub = hub(&server, &store);
        let refused = fake::serve_product(
            &hub,
            cboe_daily::provider(),
            &unit(day("2026-09-01"), day("2026-09-15")),
            &store,
        )
        .await;
        let heard = server.received_requests().await.expect("recorded");
        let paths: Vec<&str> = heard.iter().map(|r| r.url.path()).collect();
        assert_eq!(paths, [VIX], "{status}");
        assert_eq!(asked(&moved).await, 0, "{status}");
        let Err(VendorError::Vendor(why)) = &refused else {
            panic!("{status}: the vendor's refusal: {refused:?}")
        };
        assert!(why.contains(&status.to_string()), "{status}: {why}");
    }
}

/// A row is knowable 28 hours after its stamp: 00:00 in New York while it
/// keeps daylight time, 23:00 once it does not; a read one second earlier
/// omits it.
#[tokio::test(flavor = "multi_thread")]
async fn a_row_is_knowable_28_hours_after_its_stamp_on_either_side_of_a_dst_change() {
    let span = (day("2026-10-26"), day("2026-11-07"));
    let server = vendor(csv(&weekdays(span.0, span.1), |_| 18.0)).await;
    let (_tmp, store) = a_store();
    let hub = hub(&server, &store);
    let york = jiff::tz::TimeZone::get("America/New_York").expect("the zone");
    for (stamp, hour) in [(day("2026-10-30"), 0), (day("2026-11-02"), 23)] {
        let known = stamp + cboe_daily::LAG_S;
        let local = jiff::Timestamp::from_second(known)
            .expect("a stamp")
            .to_zoned_datetime(york.clone());
        assert_eq!((local.hour(), local.minute()), (hour, 0), "{local}");
        let (at_known, _) = read(&hub, span, Some(known)).await;
        assert!(at_known.contains(&stamp), "{local}: {at_known:?}");
        let (before, _) = read(&hub, span, Some(known - 1)).await;
        assert!(!before.contains(&stamp), "{local}: {before:?}");
    }
}

/// The pull keeps Cboe's page and the one GET; replayed, it writes the span
/// and rows the read stored, with no request.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_page_parses_again_with_no_request() {
    let (from, to) = (day("2026-09-08"), day("2026-09-15"));
    let page = csv(&weekdays(day("2026-08-24"), day("2026-09-30")), |_| 16.0);
    let server = vendor(page.clone()).await;
    let (_tmp, store) = a_store();
    let hub = hub(&server, &store);
    let ask = unit(from, to);
    fake::serve_product(&hub, cboe_daily::provider(), &ask, &store)
        .await
        .expect("served");
    store.settled().expect("landed");
    let pulls = store.pull_rows().expect("the log");
    let [pull] = pulls.as_slice() else {
        panic!("one pull: {pulls:?}")
    };
    assert_eq!(pull.format.as_deref(), Some(cboe_daily::FORMAT));
    assert_eq!(pull.body.as_deref(), Some(page.as_bytes()));
    let url = format!("{}{VIX}", server.uri());
    assert_eq!(
        pull.request,
        serde_json::json!([{ "method": "GET", "url": url }])
    );
    let key = key(&ask, cboe_daily::provider());
    assert_eq!(pull.dataset, layout::dataset_id(&product_id(&key)));
    let done = pull.done_utc.expect("landed");
    let (span, rows) = fake::replayed_range(
        cboe_daily::provider(),
        &pull.ask,
        DataProduct::IndexDaily.wire(),
        pull.dataset,
        cboe_daily::FORMAT,
        &[bytes::Bytes::from(page)],
        (done, done),
    )
    .expect("replayed as a range");
    assert_eq!(span, Some((from, to)));
    assert_eq!(rows, store.load(&key, from, to).expect("rows"));
    assert_eq!(asked(&server).await, 1);
}

/// Saturday 2026-09-19 12:00 UTC: no session runs, so every row stores.
const SATURDAY: i64 = 1_789_819_200;
/// Tuesday 2026-09-15 14:00 UTC, 10:00 ET: that session is still running.
const TUESDAY_RTH: i64 = 1_789_480_800;

/// `ask`'s span served over `store` at `now` off a sync `fetch`, run to its
/// end and landed.
fn serve_range(
    ask: &Unit,
    provider: ProviderId,
    store: &Store,
    now: i64,
    fetch: &dyn Fn(i64, i64) -> Result<Vec<Value>, VendorError>,
) -> Result<Value, VendorError> {
    let served = fake::serve_range(ask, provider, store, now, |from, to| {
        std::future::ready(fetch(from, to).map(|rows| (rows, None)))
    });
    let served =
        futures_util::FutureExt::now_or_never(served).expect("a sync fake answers at once");
    store.settled().expect("landed");
    served
}

/// A vendor of one row a day at midnight, logging every window it is asked for.
fn daily_rows(
    log: &std::cell::RefCell<Vec<(i64, i64)>>,
) -> impl Fn(i64, i64) -> Result<Vec<Value>, VendorError> + '_ {
    move |from, to| {
        log.borrow_mut().push((from, to));
        let first = from + (DAY - from.rem_euclid(DAY)) % DAY;
        let rows = (first..to)
            .step_by(86_400)
            .map(|ts| json!({ "ts_utc": ts, "headline": format!("news {ts}") }))
            .collect();
        Ok(rows)
    }
}

/// 2026-09-19 00:00 UTC: at [`SATURDAY`] Friday's row is the newest released.
const RELEASED: i64 = SATURDAY - SATURDAY.rem_euclid(DAY);

/// An `index_daily` read of `$VIX` from `from` to `now`, its unit as the hub
/// cuts it for Cboe at `now`, Cboe's facts [`registered`].
fn cboe(from: i64, now: i64) -> Unit {
    registered();
    let g = Get {
        from: Some(from),
        ..Get::new(DataProduct::IndexDaily, vec![vix()], now)
    };
    let unit = fake::unit(&g, Some(&vix()), &Policy::default()).expect("a unit");
    fake::released_ask(&unit, cboe_daily::provider(), now)
}

/// A span asked to now is held to the newest released day, so one GET a
/// released day answers it: none again that day, over a weekend, or before
/// Monday's row is released, then one from the overlap day.
#[test]
fn a_lagged_range_asked_to_now_costs_one_fetch_a_released_day() {
    let (_tmp, store) = a_store();
    let log = std::cell::RefCell::new(Vec::new());
    let from = RELEASED - 18 * DAY;
    let read = |now: i64| {
        serve_range(
            &cboe(from, now),
            cboe_daily::provider(),
            &store,
            now,
            &daily_rows(&log),
        )
        .expect("served")
    };
    let body = read(SATURDAY);
    assert_eq!(*log.borrow(), [(from, RELEASED)], "the first read");
    assert_eq!(stamps(&body).last(), Some(&(RELEASED - DAY)), "{body}");
    // Asked a minute on, past the release, the store holds the whole of it.
    let now = SATURDAY + 60;
    let again = cboe(from, now);
    assert_eq!(
        fake::uncovered(&again, cboe_daily::provider(), &store, now),
        None
    );
    let held = fake::held_range(&again, Some(cboe_daily::provider()), &store).expect("held");
    assert_eq!(held["source"], "cache", "{held}");
    assert_eq!(stamps(&held).last(), Some(&(RELEASED - DAY)), "{held}");
    read(now);
    read(SATURDAY + DAY);
    read(SATURDAY + 2 * DAY);
    assert_eq!(
        log.borrow().len(),
        1,
        "again, a Sunday, a Monday: the store"
    );
    // Tuesday 2026-09-22 05:00 UTC: Monday's row is released.
    let next = RELEASED + 3 * DAY;
    let body = read(next + 5 * 3_600);
    assert_eq!(
        log.borrow()[1],
        (RELEASED - DAY, next),
        "the overlap day on"
    );
    assert_eq!(log.borrow().len(), 2);
    assert_eq!(stamps(&body).last(), Some(&(next - DAY)), "{body}");
}

/// An ask from past the newest released day holds no row any vendor may
/// answer yet: none, and nothing asked.
#[test]
fn a_lagged_ask_wholly_past_the_release_is_no_rows_and_no_fetch() {
    let (_tmp, store) = a_store();
    let log = std::cell::RefCell::new(Vec::new());
    let body = serve_range(
        &cboe(RELEASED, SATURDAY),
        cboe_daily::provider(),
        &store,
        SATURDAY,
        &daily_rows(&log),
    )
    .expect("served");
    assert_eq!(stamps(&body), Vec::<i64>::new(), "{body}");
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
}

/// A pull read on Tuesday evening, its session closed but its row not yet
/// released, replays to the span the live read wrote: through Monday.
#[test]
fn a_lagged_pull_replays_to_the_span_it_wrote() {
    let (_tmp, store) = a_store();
    // Tuesday 2026-09-15 23:00 UTC: the session closed at 20:00; its row
    // is released Wednesday 04:00.
    let at = TUESDAY_RTH + 9 * 3_600;
    let tuesday = at - at.rem_euclid(DAY);
    let from = tuesday - 7 * DAY;
    let csv = "DATE,OPEN,HIGH,LOW,CLOSE\n09/08/2026,15,16,14,15.5\n09/09/2026,15.5,16,15,15.75\n\
               09/10/2026,15.75,16,15,15.25\n09/11/2026,15.25,16,15,15.5\n\
               09/14/2026,15.5,16,15,15.5\n09/15/2026,15.5,16,15,16\n";
    let page = bytes::Bytes::from(csv);
    let unit = cboe(from, at);
    let log = std::cell::RefCell::new(Vec::new());
    let parse = cboe_daily::source::FACTS.parse;
    let fetch = |a: i64, b: i64| {
        log.borrow_mut().push((a, b));
        let piece = Unit {
            from: Some(a),
            to: Some(b),
            ..unit.clone()
        };
        let body = parse(cboe_daily::FORMAT, std::slice::from_ref(&page), &piece, at)
            .map_err(VendorError::Vendor)?;
        Ok(body["rows"].as_array().cloned().unwrap_or_default())
    };
    serve_range(&unit, cboe_daily::provider(), &store, at, &fetch).expect("served");
    let key = key(&unit, cboe_daily::provider());
    let held = store.range(&key).expect("held");
    assert_eq!(
        (held.from_utc, held.to_utc),
        (from, tuesday),
        "the live span"
    );
    let (a, b) = log.borrow()[0];
    let pull = json!({
        "symbol": unit.symbol(), "class": "index", "from": a, "to": b,
        "limit": null, "words": unit.words,
    });
    let dataset = layout::dataset_id(&product_id(&key));
    let (span, rows) = fake::replayed_range(
        cboe_daily::provider(),
        &pull,
        DataProduct::IndexDaily.wire(),
        dataset,
        cboe_daily::FORMAT,
        std::slice::from_ref(&page),
        (at, at),
    )
    .expect("replayed as a range");
    assert_eq!(span, Some((from, tuesday)), "the replayed span");
    assert_eq!(rows.last().map(|(ts, _)| *ts), Some(tuesday - DAY));
}

/// `$SPX`'s `iv` read the evening before Cboe posts the day is held to the
/// day before, and the day is asked for once released.
#[test]
fn an_iv_read_before_cboe_posts_the_day_is_held_to_the_day_before() {
    registered();
    // Tuesday 2026-09-15 22:00 UTC, 18:00 ET: the session closed, the row not yet posted.
    let evening = TUESDAY_RTH + 8 * 3_600;
    let tuesday = evening - evening.rem_euclid(DAY);
    let from = tuesday - 7 * DAY;
    let spx: Subject = "index:$SPX".parse().expect("an index");
    let iv = |now: i64| {
        let g = Get {
            from: Some(from),
            ..Get::new(DataProduct::Statistics, vec![spx.clone()], now)
        };
        fake::unit(&g, Some(&spx), &Policy::default()).expect("a unit")
    };
    let posted = std::cell::Cell::new(tuesday);
    let log = std::cell::RefCell::new(Vec::new());
    let fetch = |a: i64, b: i64| {
        log.borrow_mut().push((a, b));
        let first = a + (DAY - a.rem_euclid(DAY)) % DAY;
        Ok(weekdays(first, b.min(posted.get()))
            .into_iter()
            .map(|ts| json!({ "ts_utc": ts, "stat": "iv", "value": 16.0 }))
            .collect())
    };
    let (_tmp, store) = a_store();
    serve_range(
        &iv(evening),
        cboe_daily::provider(),
        &store,
        evening,
        &fetch,
    )
    .expect("served");
    let held = store
        .range(&key(&iv(evening), cboe_daily::provider()))
        .expect("held");
    assert_eq!((held.from_utc, held.to_utc), (from, tuesday));

    posted.set(tuesday + DAY);
    // Wednesday 05:00 UTC: Tuesday's row is released.
    let next = tuesday + DAY + 5 * 3_600;
    let body =
        serve_range(&iv(next), cboe_daily::provider(), &store, next, &fetch).expect("served");
    assert_eq!(stamps(&body).last(), Some(&tuesday), "{body}");
    assert_eq!(log.borrow().len(), 2, "{:?}", log.borrow());
}

/// `n` signals off `heard`; a hang ends at 60 s.
async fn heard(what: &str, heard: &mut tokio::sync::mpsc::UnboundedReceiver<()>, n: usize) {
    tokio::time::timeout(Duration::from_secs(60), async {
        for _ in 0..n {
            heard.recv().await.expect("a sender");
        }
    })
    .await
    .expect(what);
}

/// A vendor at the base it answers, which says as each GET arrives and answers
/// `body` to none until released.
async fn held_vendor(
    body: String,
) -> (
    String,
    tokio::sync::mpsc::UnboundedReceiver<()>,
    tokio::sync::watch::Sender<bool>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("its address"));
    let (arrived, arrival) = tokio::sync::mpsc::unbounded_channel();
    let (release, held) = tokio::sync::watch::channel(false);
    let page = format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (arrived, mut held, page) = (arrived.clone(), held.clone(), page.clone());
            tokio::spawn(async move {
                let (mut head, mut buf) = (Vec::new(), [0u8; 1024]);
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(n) if n > 0 => head.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let _ = arrived.send(());
                if held.wait_for(|go| *go).await.is_ok() {
                    let _ = socket.write_all(page.as_bytes()).await;
                }
            });
        }
    });
    (base, arrival, release)
}

/// A hub over Cboe's source gates it with the 4 permits its facts name: four
/// interactive calls start and a fifth waits for one to end.
#[tokio::test(flavor = "multi_thread")]
async fn a_hub_over_cboe_gates_it_with_its_four_permits() {
    let server = MockServer::start().await;
    let (_tmp, store) = a_store();
    let gate = fake::gate(&hub(&server, &store), cboe_daily::provider()).expect("a gate");
    let (release, held) = tokio::sync::watch::channel(false);
    let started = Arc::new(AtomicUsize::new(0));
    let (began, mut beginning) = tokio::sync::mpsc::unbounded_channel();
    let calls: Vec<_> = (0..5)
        .map(|_| {
            let (gate, started, mut held) = (gate.clone(), started.clone(), held.clone());
            let began = began.clone();
            tokio::spawn(async move {
                gate.call(async move {
                    started.fetch_add(1, Ordering::AcqRel);
                    began.send(()).expect("the test");
                    held.wait_for(|go| *go).await.expect("the sender");
                    Ok::<_, VendorError>(())
                })
                .await
            })
        })
        .collect();
    heard("four calls started", &mut beginning, 4).await;
    assert_eq!(started.load(Ordering::Acquire), 4);
    release.send(true).expect("held calls");
    for call in calls {
        call.await.expect("joined").expect("answered");
    }
    assert_eq!(started.load(Ordering::Acquire), 5);
}

/// A read past Cboe's 4 permits waits through the source itself: four GETs
/// reach the vendor before it answers any, and the fifth only once it has.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_past_the_sources_permits_waits_for_one() {
    let (base, mut arrival, release) = held_vendor(csv(&[day("2026-09-08")], |_| 1.0)).await;
    let (_tmp, store) = a_store();
    let source = Arc::new(Cboe::at(base));
    let hub = Hub::sourced(
        Vec::new(),
        vec![source.clone()],
        tokio::runtime::Handle::current(),
        store,
    );
    let cx = fake::cx(&hub, cboe_daily::provider());
    let ask = unit(day("2026-09-01"), day("2026-09-15"));
    let reads: Vec<_> = (0..5)
        .map(|_| {
            let (source, cx, ask) = (source.clone(), cx.clone(), ask.clone());
            tokio::spawn(async move { source.read(&cx, &ask).await })
        })
        .collect();
    heard("four GETs reached the vendor", &mut arrival, 4).await;
    assert!(arrival.try_recv().is_err(), "a fifth GET is out");
    release.send(true).expect("held GETs");
    for read in reads {
        read.await.expect("joined").expect("answered");
    }
    heard("the fifth GET", &mut arrival, 1).await;
    assert!(arrival.try_recv().is_err(), "one GET a read");
}
