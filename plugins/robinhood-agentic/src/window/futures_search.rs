//! The futures search, over the fake page on a paused clock: a query typed into a chart's search by the ready
//! loop, never a pick, the `bonfire` body the page loads read off the tap, entered through [`Shared::futures_search`]
//! and the source's read.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{Rows, Unit, VendorError};
use tokio::time::{Instant, sleep};

use super::legend::tests::{Look, node, popped, search_box, snapshotted};
use super::stream::locked;
use super::tests::{
    Chrome, LAYOUT, clicks, keep_layout, md_add, md_open, poll, start, to_ready, window,
};
use super::{NOT_READY, Shared, tap};
use crate::source::{RobinhoodAgentic, read};

/// The chart's symbol button on [`snapshotted`], and the search's `Futures` class (`All`, `Equities`, `Futures`, ...
/// from 92).
const SYMBOL: i64 = 11;
const FUTURES: i64 = 94;
const ROW: i64 = 100;
const UNLINKED: &str = "Secondary Foreground";
const MES: &str = "/MES:XCME{=m,tho=false,a=m,cfmc=category}";

/// A synthetic `bonfire /search/` body under the Futures class, the measured shape: each category a result whose
/// `content` lists `data[].item`s.
pub(super) fn listing() -> Value {
    let result = |kind: &str, items: Vec<Value>| {
        json!({"id": kind, "display_title": kind, "content": {"content_type": kind,
            "data": items.into_iter().map(|item| json!({"id": "x", "item": item})).collect::<Vec<_>>()}})
    };
    json!({"results": [
        result("futures_products", vec![
            json!({"display_symbol": "/MES", "simple_name": "Micro E-mini S&P 500", "rhd_product_group": "equity_index"}),
            json!({"display_symbol": "/MET", "simple_name": "Micro Ether"}),
        ]),
        result("active_futures", vec![
            json!({"display_symbol": "/MESH27", "simple_name": "Micro E-mini S&P 500 Mar 2027",
                "product_description": "Micro E-mini S&P 500", "expiration_mmy": "202703"}),
            json!({"display_symbol": "/METZ26", "product_description": "Micro Ether",
                "expiration_mmy": "20261225"}),
        ]),
        result("non_active_futures", vec![
            json!({"display_symbol": "/MESH27", "simple_name": "listed twice"}),
            json!({"display_symbol": "", "simple_name": "no symbol"}),
        ]),
        result("instruments", vec![json!({"display_symbol": "MES", "simple_name": "not a future"})]),
        result("market_indexes", vec![json!({"symbol": "SPX"})]),
        result("currency_pairs", vec![json!({"display_symbol": "BTC-USD"})]),
    ]})
}

/// [`listing`] of what starts with `query`, as the page's search answers it.
pub(super) fn answer(query: &str) -> String {
    let query = query.trim_start_matches('/');
    let mut body = listing();
    for result in body["results"].as_array_mut().unwrap() {
        let data = result["content"]["data"].as_array_mut().unwrap();
        data.retain(|entry| {
            let shown = entry["item"]["display_symbol"].as_str().unwrap_or_default();
            shown
                .trim_start_matches('/')
                .to_ascii_lowercase()
                .starts_with(query)
        });
    }
    body.to_string()
}

/// Taji's page: pressing the chart's symbol button opens the search, its classes and, once a character is typed, a
/// row; Enter or Escape closes it.
fn page() -> Look {
    Look::of(|sent| {
        let (mut open, mut typed) = (false, false);
        for m in sent {
            let p = &m["params"];
            match (m["method"].as_str(), p["type"].as_str(), p["key"].as_str()) {
                (Some("DOM.getBoxModel"), ..) if p["backendNodeId"] == SYMBOL => {
                    (open, typed) = (true, false);
                }
                (_, Some("keyDown"), Some("Enter")) | (_, Some("rawKeyDown"), Some("Escape")) => {
                    open = false;
                }
                (_, Some("keyDown"), Some(_)) => typed = true,
                _ => {}
            }
        }
        let mut ns = snapshotted(Some(UNLINKED));
        if open {
            ns.push(search_box(90));
            let classes = ["All", "Equities", "Futures", "Crypto", "Indexes"];
            ns.extend(popped(
                (classes.iter().zip(92..))
                    .map(|(c, b)| node("button", c, b))
                    .collect(),
            ));
            if typed {
                ns.push(node("menuitem", "/MES Micro E-mini S&P 500", ROW));
            }
        }
        ns
    })
}

/// How many typings the page has taken (each select-all), and what the last typed.
fn typing(chrome: &Chrome) -> (usize, String) {
    let (mut n, mut typed) = (0, String::new());
    for (p, _) in chrome.of("Input.dispatchKeyEvent") {
        match (p["type"].as_str(), p["key"].as_str()) {
            (Some("rawKeyDown"), Some("a")) => (n, typed) = (n + 1, String::new()),
            (Some("keyDown"), Some(key)) if key.len() == 1 => typed.push_str(key),
            _ => {}
        }
    }
    (n, typed)
}

/// Each character typed answered, as the page's search calls `bonfire` per keystroke.
pub(super) fn loads(chrome: &Arc<Chrome>, shared: &Arc<Shared>) {
    let (chrome, shared) = (chrome.clone(), shared.clone());
    tokio::spawn(async move {
        let mut done = (0, 0);
        loop {
            sleep(Duration::from_millis(100)).await;
            let (n, typed) = typing(&chrome);
            let from = if n == done.0 { done.1 } else { 0 };
            let life = locked(&shared.snapshots)
                .as_ref()
                .and_then(|(_, life)| life.upgrade());
            if let Some(life) = life.filter(|_| typed.len() > from) {
                for k in from + 1..=typed.len() {
                    let now = life.now_ms();
                    let query = typed[..k].to_string();
                    locked(&life.tap).body(tap::SEARCH, query.clone(), 0, answer(&query), now);
                }
                done = (n, typed.len());
            }
        }
    });
}

struct Rig {
    chrome: Arc<Chrome>,
    shared: Arc<Shared>,
    _dir: tempfile::TempDir,
}

/// A ready window on [`page`] whose md socket subscribes `/MES`, Legend polled every `gap`; the search answered
/// when `answers`.
async fn rig(gap: Duration, answers: bool) -> Rig {
    let chrome = Chrome::at(LAYOUT);
    *chrome.look.lock().unwrap() = Some(page());
    let (shared, dir) = window(&chrome);
    keep_layout(&dir);
    start(&shared, &Arc::default());
    to_ready(&chrome).await;
    assert!(shared.ready(), "{:?}", shared.down());
    md_open(&chrome);
    md_add(&chrome, MES);
    tokio::spawn({
        let chrome = chrome.clone();
        async move {
            let mut n = 100;
            loop {
                poll(&chrome, n).await;
                sleep(gap.saturating_sub(Duration::from_millis(5_100))).await;
                n += 1;
            }
        }
    });
    if answers {
        loads(&chrome, &shared);
    }
    Rig {
        chrome,
        shared,
        _dir: dir,
    }
}

async fn visible_rig() -> Rig {
    rig(Duration::from_millis(5_100), true).await
}

/// The backend nodes pressed, in order.
fn pressed(chrome: &Chrome) -> Vec<i64> {
    (chrome.of("DOM.getBoxModel").iter())
        .filter_map(|(p, _)| p["backendNodeId"].as_i64())
        .collect()
}

/// The `(type, key)` of each key event sent.
fn keys(chrome: &Chrome) -> Vec<(String, String)> {
    (chrome.of("Input.dispatchKeyEvent").iter())
        .map(|(p, _)| {
            (
                p["type"].as_str().unwrap().into(),
                p["key"].as_str().unwrap().into(),
            )
        })
        .collect()
}

/// What `rows` state: each symbol with its exchange and expiry.
fn stated(rows: &[Value]) -> Vec<(String, Option<String>, Option<String>)> {
    (rows.iter())
        .map(|r| {
            (
                r["symbol"].as_str().unwrap().into(),
                r["exchange"].as_str().map(str::to_string),
                r["expiry_date"].as_str().map(str::to_string),
            )
        })
        .collect()
}

fn ask(shared: &Arc<Shared>, word: &str) -> tokio::task::JoinHandle<Result<Vec<Value>, String>> {
    let (shared, word) = (shared.clone(), word.to_string());
    tokio::spawn(async move { shared.futures_search(&word).await })
}

#[tokio::test(start_paused = true)]
async fn futures_search_types_once_never_picks_and_closes_the_search() {
    let r = visible_rig().await;
    let rows = r.shared.futures_search("mes").await.unwrap();
    assert_eq!(
        stated(&rows),
        [
            ("@MES".into(), Some("XCME".into()), None),
            ("MESH27".into(), Some("XCME".into()), None),
        ],
        "the listing as the page's `/MES:XCME` spells it"
    );
    assert_eq!(pressed(&r.chrome), [SYMBOL, FUTURES], "no row");
    let all = keys(&r.chrome);
    let downs: String = (all.iter())
        .filter(|(t, _)| t == "keyDown")
        .map(|(_, k)| k.as_str())
        .collect();
    assert_eq!(downs, "mes");
    assert!(all.iter().all(|(_, k)| k != "Enter"));
    assert_eq!(
        all.last().unwrap(),
        &("keyUp".to_string(), "Escape".to_string())
    );
    assert_eq!(clicks(&r.chrome), 2);
    assert_eq!(locked(&r.shared.budget).spent(), 1);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

#[tokio::test(start_paused = true)]
async fn futures_search_asks_within_10_s_share_one_typing() {
    let r = visible_rig().await;
    let (first, second) = (ask(&r.shared, "mes"), ask(&r.shared, " MES "));
    let (first, second) = (
        first.await.unwrap().unwrap(),
        second.await.unwrap().unwrap(),
    );
    assert_eq!(first, second);
    assert_eq!(typing(&r.chrome), (1, "mes".into()));
    sleep(Duration::from_secs(5)).await;
    ask(&r.shared, "mes").await.unwrap().unwrap();
    assert_eq!(typing(&r.chrome).0, 1, "within 10 s of the body");
    sleep(Duration::from_secs(6)).await;
    ask(&r.shared, "mes").await.unwrap().unwrap();
    assert_eq!(typing(&r.chrome).0, 2, "past 10 s");
    let rows = ask(&r.shared, "me").await.unwrap().unwrap();
    assert_eq!(typing(&r.chrome).0, 2, "a keystroke's own body answers");
    assert_eq!(rows.len(), 4, "MES, MET, MESH27, METZ26");
    let rows = ask(&r.shared, "met").await.unwrap().unwrap();
    assert_eq!(typing(&r.chrome), (3, "met".into()), "another query");
    assert_eq!(rows.len(), 2, "MET, METZ26");
    assert_eq!(
        locked(&r.shared.budget).spent(),
        3,
        "each typing spends one"
    );
}

#[tokio::test(start_paused = true)]
async fn futures_search_at_the_steer_cap_is_refused_naming_it_and_types_nothing() {
    let r = visible_rig().await;
    for _ in 0..20 {
        locked(&r.shared.budget).spend(Instant::now()).unwrap();
    }
    let refused = r.shared.futures_search("mes").await.unwrap_err();
    assert!(
        refused.starts_with(
            "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; its futures search can switch again in "
        ),
        "{refused}"
    );
    assert!(pressed(&r.chrome).is_empty() && keys(&r.chrome).is_empty());
}

#[tokio::test(start_paused = true)]
async fn futures_search_on_a_hidden_window_is_refused_and_types_nothing() {
    let r = rig(Duration::from_secs(6), true).await;
    sleep(Duration::from_secs(36)).await;
    assert_eq!(
        r.shared.futures_search("mes").await,
        Err("Robinhood Legend is hidden and cannot switch symbols".into())
    );
    assert!(pressed(&r.chrome).is_empty());
}

#[tokio::test(start_paused = true)]
async fn futures_search_not_ready_or_off_the_keys_is_refused_at_once() {
    let chrome = Chrome::at(LAYOUT);
    let (shared, _dir) = window(&chrome);
    let at = Instant::now();
    assert_eq!(shared.futures_search("mes").await, Err(NOT_READY.into()));
    let r = visible_rig().await;
    for word in ["", "mes$", "A_B", "abcdefghijklmnopq"] {
        let refused = r.shared.futures_search(word).await.unwrap_err();
        assert!(
            refused.starts_with("Robinhood Legend's futures search takes 1 to 16 letters"),
            "{word:?}: {refused}"
        );
    }
    assert!(pressed(&r.chrome).is_empty());
    assert!(at.elapsed() < Duration::from_secs(30), "not waited on");
}

#[tokio::test(start_paused = true)]
async fn futures_search_with_no_body_is_refused_after_10_s_and_the_search_closed() {
    let r = rig(Duration::from_millis(5_100), false).await;
    assert_eq!(
        r.shared.futures_search("mes").await,
        Err("Robinhood Legend's search loaded nothing for mes within 10 s".into())
    );
    assert_eq!(pressed(&r.chrome), [SYMBOL, FUTURES]);
    assert_eq!(keys(&r.chrome).last().unwrap().1, "Escape");
}

fn unit(words: &[(&str, &str)], limit: Option<usize>) -> Unit {
    Unit {
        product: DataProduct::Search,
        class: InstrumentClass::Future,
        asked: None,
        from: None,
        to: None,
        limit,
        words: (words.iter())
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        refresh: false,
    }
}

/// `body`'s typed `search` rows, as the hub maps them.
fn typed(body: &Value) -> Vec<taji_plugin::vendor::brokerage::reference::search::Row> {
    let facts = &crate::source::FACTS;
    ((facts.inputs)(DataProduct::Search, body).iter())
        .flat_map(|raw| match (facts.rows)(DataProduct::Search, raw, 7) {
            Rows::Search(rows) => rows,
            _ => Vec::new(),
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn futures_search_is_the_sources_search_rows_of_a_future() {
    let r = visible_rig().await;
    let rh = Arc::new(RobinhoodAgentic::with_window(r.shared.clone()));
    let hub = taji_trading::hub::Hub::sourced(
        Vec::new(),
        vec![rh.clone()],
        tokio::runtime::Handle::current(),
        taji_trading::hub::store::Store::temp(),
    );
    let cx = taji_trading::hub::fake::cx(&hub, crate::provider());

    let body = read(&rh, &cx, &unit(&[("search", "me")], None))
        .await
        .unwrap();
    let rows = typed(&body);
    assert_eq!(
        (rows.iter())
            .map(|r| {
                (
                    r.symbol.as_str(),
                    r.class.as_deref(),
                    r.kind.as_deref(),
                    r.name.as_deref(),
                    r.exchange.as_deref(),
                    r.expiry_date.map(|d| d.to_string()),
                )
            })
            .collect::<Vec<_>>(),
        [
            (
                "@MES",
                Some("future"),
                Some("future"),
                Some("Micro E-mini S&P 500"),
                Some("XCME"),
                None
            ),
            (
                "@MET",
                Some("future"),
                Some("future"),
                Some("Micro Ether"),
                None,
                None
            ),
            (
                "MESH27",
                Some("future"),
                Some("future"),
                Some("Micro E-mini S&P 500 Mar 2027"),
                Some("XCME"),
                None
            ),
            (
                "METZ26",
                Some("future"),
                Some("future"),
                Some("Micro Ether"),
                None,
                Some("2026-12-25".into())
            ),
        ]
    );
    assert!(
        rows.iter()
            .all(|r| r.provider.as_deref() == Some("robinhood-agentic"))
    );
    crate::source::tests::holds(InstrumentClass::Future, DataProduct::Search, &rows);

    let limited = read(&rh, &cx, &unit(&[("search", "me")], Some(1)))
        .await
        .unwrap();
    assert_eq!(typed(&limited).len(), 1);

    // Passed over for this ask alone, naming why.
    match read(&rh, &cx, &unit(&[("search", "mes$")], None)).await {
        Err(VendorError::NoSource(why)) => {
            assert!(
                why.starts_with("Robinhood Legend's futures search takes"),
                "{why}"
            )
        }
        other => panic!("not passed over: {other:?}"),
    }
    match read(&rh, &cx, &unit(&[], None)).await {
        Err(VendorError::NoSource(_)) => {}
        other => panic!("no word: {other:?}"),
    }
    let off = RobinhoodAgentic::default();
    match read(&off, &cx, &unit(&[("search", "me")], None)).await {
        Err(VendorError::NoSource(why)) => assert_eq!(why, "Robinhood Legend is off"),
        other => panic!("{other:?}"),
    }
}
