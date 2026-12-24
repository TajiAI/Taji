//! Alpaca's source tests that read hub-private items: they stay beside the hub.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use taji_alpaca::source::{action_rows, actions_span, day_ny, found, news_row};
use taji_brokerage::{DataProduct, InstrumentClass};

use crate::hub::products::{self, Unit};

pub(super) mod raw_tests;

const NOW: i64 = 1_800_000_000;

#[test]
fn a_search_ranks_the_exact_symbol_first() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (_tmp, store) = crate::hub::tests::store();
    let hub = crate::hub::Hub::stored(Vec::new(), rt.handle().clone(), store.clone());
    let cx = hub.cx(taji_alpaca::provider());
    let held = |rows: &[Value]| {
        crate::hub::assets::keep(&store, taji_alpaca::provider(), rows, 0).expect("held");
        store.settled().expect("landed");
    };
    let rows = [
        json!({"symbol": "AAPU", "name": "Direxion Daily AAPL Bull 2X Shares"}),
        json!({"symbol": "MSFT", "name": "Microsoft Corporation Common Stock"}),
        json!({"symbol": "AAPL", "name": "Apple Inc. Common Stock"}),
    ];
    held(&rows);
    // The held roster and the rows a read pulled answer alike.
    for pulled in [None, Some(&rows[..])] {
        let symbols = |search: &str, limit: usize| -> Vec<String> {
            found(&cx, pulled, search, limit)
                .expect("found")
                .iter()
                .map(|row| row["symbol"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(symbols("aapl", 25), ["AAPL", "AAPU"], "{pulled:?}");
        assert_eq!(symbols("microsoft", 25), ["MSFT"], "{pulled:?}");
        assert_eq!(symbols("aap", 1), ["AAPU"], "{pulled:?}");
        assert!(symbols("zzzz", 25).is_empty(), "{pulled:?}");
    }
    let flagged = [json!({"symbol": "AAPL", "shortable": true, "fractionable": true})];
    held(&flagged);
    for pulled in [None, Some(&flagged[..])] {
        assert_eq!(
            found(&cx, pulled, "aapl", 25).expect("found"),
            [json!({"symbol": "AAPL"})]
        );
    }
}

/// A span held under the old UTC-midnight stamps is not answered mixed with
/// the New York ones: the overlap shows the vendor restating, the whole
/// span is fetched again and replaces it, and the answer is the new stamps.
#[test]
fn a_span_held_under_utc_stamps_is_refetched_whole() {
    use crate::hub::store::Store;
    use taji_alpaca::corporate_actions::{CashDividend, CorporateActions};
    let dividend = |ex: &str| CashDividend {
        symbol: "SPY".into(),
        ex_date: ex.parse().unwrap(),
        record_date: None,
        payable_date: None,
        rate: 1.0,
        special: false,
        foreign: false,
        process_date: ex.parse().unwrap(),
        cusip: None,
    };
    let actions = CorporateActions {
        dividends: vec![dividend("2026-09-18"), dividend("2026-09-30")],
        ..CorporateActions::default()
    };
    let (from, held_to, to) = (
        day_ny("2026-09-01").unwrap(),
        day_ny("2026-10-01").unwrap(),
        day_ny("2026-10-15").unwrap(),
    );
    let ask = |to| Unit {
        product: DataProduct::CorporateActions,
        class: InstrumentClass::Equity,
        asked: Some("equity:SPY".parse().unwrap()),
        from: Some(from),
        to: Some(to),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    let cache = tempfile::tempdir().unwrap();
    let store = Store::new(cache.path().to_path_buf());
    let utc = |row: &Value| {
        let ex: jiff::civil::Date = row["ex_date"].as_str().unwrap().parse().unwrap();
        ex.to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    };
    let old: Vec<(i64, String)> = action_rows(&actions, "2026-09-01", "2026-09-30")
        .into_iter()
        .map(|mut row| {
            let at = utc(&row);
            row["ts_utc"] = at.into();
            (at, row.to_string())
        })
        .collect();
    let key = products::key(&ask(held_to), taji_alpaca::provider());
    store.write(&key, &old, (from, held_to), NOW).unwrap();
    store.settled().unwrap();

    let log = std::cell::RefCell::new(Vec::new());
    let body = futures_util::FutureExt::now_or_never(products::serve_range(
        &ask(to),
        taji_alpaca::provider(),
        &store,
        NOW,
        |a, b| {
            log.borrow_mut().push((a, b));
            let (first, last, _) = actions_span(a, b).unwrap();
            std::future::ready(Ok((action_rows(&actions, &first, &last), None)))
        },
    ))
    .expect("a sync fake answers at once")
    .expect("the span");
    assert_eq!(*log.borrow(), [(held_to - 86_400, to), (from, to)]);
    let stamps: Vec<i64> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["ts_utc"].as_i64().unwrap())
        .collect();
    assert_eq!(
        stamps,
        [day_ny("2026-09-18").unwrap(), day_ny("2026-09-30").unwrap()],
        "{body}"
    );
}

/// A story updated past `at` is cut; one known by then stays.
#[test]
fn a_story_updated_past_at_is_cut() {
    let story = |id: i64, updated: &str| {
        news_row(&json!({"id": id, "headline": "h", "symbols": ["AAPL"],
            "created_at": "2021-12-31T11:00:00Z", "updated_at": updated}))
        .unwrap()
    };
    let body =
        json!({ "rows": [story(1, "2021-12-31T11:00:00Z"), story(2, "2021-12-31T13:00:00Z")] });
    let rows = crate::hub::reference::typed(
        DataProduct::News,
        InstrumentClass::Equity,
        Some(taji_alpaca::provider()),
        &body,
    )
    .unwrap();
    assert_eq!(rows.num_rows(), 2);
    let cut = crate::hub::reference::cut_known(&rows, 1_640_952_000).expect("a cut column");
    let ids = cut.column_by_name("id").unwrap();
    let ids: Vec<_> = arrow::array::AsArray::as_string::<i32>(ids)
        .iter()
        .flatten()
        .collect();
    assert_eq!(ids, ["1"]);
}
