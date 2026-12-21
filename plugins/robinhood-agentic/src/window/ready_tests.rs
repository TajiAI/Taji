//! The ready tick over Taji's lists ([`Rows`]): a fake MCP host answers the list tools, the window stream is the
//! seated one's, and the page's subscriptions are given; the live set's clock is moved by aging `t0`.

use std::sync::Mutex;
use std::time::Duration;

use taji_plugin::BoxFuture;
use taji_plugin::vendor::brokerage::data_request::Interval;

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::{DataProduct, Get, Subject};
use tokio::sync::broadcast::error::TryRecvError;
use tokio::time::Instant;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::dxlink::Kind;
use super::refusals::{REFUSALS, Refusals};
use super::stream::WindowStream;
use super::tap::Subscribed;
use super::{
    Facing, Health, LEVEL_TWO_CONFIRM, Layout, LegendMcp, Reloads, Rows, level_two, level_two_id,
    lists_level_two, with_level_two,
};
use crate::mcp::McpSession;
use crate::mcp::calls::McpError;
use crate::mcp::session::Lane;
use crate::mcp::session::tests::session_primed;

/// `tool` answers `structured` as its structured content.
async fn answer(server: &MockServer, tool: &str, structured: Value) {
    answer_n(server, tool, structured, u64::MAX).await;
}

/// `tool` answers `structured` the next `times` times it is called.
async fn answer_n(server: &MockServer, tool: &str, structured: Value, times: u64) {
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(
            json!({"method": "tools/call", "params": {"name": tool}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"jsonrpc": "2.0", "id": 1, "result": {"structuredContent": structured}}),
        ))
        .up_to_n_times(times)
        .mount(server)
        .await;
}

/// Each `tools/call` sent: its tool and arguments.
async fn calls(server: &MockServer) -> Vec<(String, Value)> {
    (server.received_requests().await.expect("recorded").iter())
        .filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok())
        .filter(|b| b["method"] == "tools/call")
        .map(|b| {
            (
                b["params"]["name"].as_str().unwrap_or_default().to_string(),
                b["params"]["arguments"].clone(),
            )
        })
        .collect()
}

async fn sent(server: &MockServer, tool: &str) -> Vec<Value> {
    (calls(server).await.into_iter())
        .filter(|(t, _)| t == tool)
        .map(|(_, args)| args)
        .collect()
}

fn session(server: &MockServer) -> McpSession {
    session_primed(server.uri(), Duration::from_secs(5))
}

fn stream() -> WindowStream {
    WindowStream::window(super::stream::tests::end())
}

fn equity(symbol: &str) -> Subject {
    format!("equity:{symbol}").parse().unwrap()
}

/// Lists kept as `kept` in a new dir, each widget drawing `rows`, slot 0's widget showing its list.
fn rows(kept: &str, rows: usize) -> (Rows, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lists"), kept).unwrap();
    let mut r = Rows::drawing(dir.path(), rows);
    r.loaded([true, false], Instant::now());
    // An unmade slot stays unmade here; `an_unmade_list_is_made_again_at_most_once_a_minute` turns this on.
    r.make_after = [u64::MAX; 2];
    (r, dir)
}

/// The live set's clock moved on by `secs`.
fn age(r: &mut Rows, secs: u64) {
    r.t0 -= Duration::from_secs(secs);
}

/// The page subscribing each symbol's `Quote` row, a row arriving as the page loaded.
fn quoted(symbols: &[&str]) -> Subscribed {
    let keys = || symbols.iter().map(|s| ((Kind::Quote, (*s).to_string()), 0));
    Subscribed {
        since: keys().collect(),
        last_row: keys().collect(),
    }
}

fn own() -> &'static Refusals {
    Box::leak(Box::default())
}

#[tokio::test]
async fn a_restart_keeps_tajis_members_off_the_persons_count() {
    let server = MockServer::start().await;
    let items = json!({"data": {"items": [
        {"object_type": "instrument", "symbol": "OLD"},
        {"object_type": "instrument", "symbol": "MINE"},
    ]}});
    answer(&server, "get_watchlist_items", items).await;
    answer(&server, "add_to_watchlist", json!({"data": {}})).await;
    let s = session(&server);
    let stream = stream();
    let _quote = stream
        .hold_ticks(&equity("AAPL"), DataProduct::Quotes)
        .unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };

    // Kept without its members, OLD reads back as the person's row and the full list takes nothing.
    let (mut forgot, _d) = rows("list-1\n-\n", 2);
    age(&mut forgot, 120);
    forgot.read_back(&s, 0, forgot.now_ms()).await;
    let drawn = quoted(&["OLD", "MINE"]);
    forgot.tick(&at, &drawn, true, [true, false]).await;
    assert!(sent(&server, "add_to_watchlist").await.is_empty());

    let (mut r, _d) = rows("list-1\tE:OLD\n-\n", 2);
    age(&mut r, 120);
    r.read_back(&s, 0, r.now_ms()).await;
    r.tick(&at, &drawn, true, [true, false]).await;
    let adds = sent(&server, "add_to_watchlist").await;
    assert_eq!(adds.len(), 1, "OLD is Taji's, so AAPL takes its row");
    assert!(adds[0].to_string().contains("AAPL"), "{}", adds[0]);
}

#[tokio::test]
async fn a_held_trades_symbol_is_written_observed_and_served() {
    let server = MockServer::start().await;
    answer(&server, "add_to_watchlist", json!({"data": {}})).await;
    let s = session(&server);
    let stream = stream();
    let aapl = equity("AAPL");
    let _trades = stream.hold_ticks(&aapl, DataProduct::Trades).unwrap();
    let _quotes = stream.hold_ticks(&aapl, DataProduct::Quotes).unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, dir) = rows("list-1\n-\n", 2);

    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    let adds = sent(&server, "add_to_watchlist").await;
    assert_eq!(adds.len(), 1);
    assert!(adds[0].to_string().contains("AAPL"), "{}", adds[0]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("lists")).unwrap(),
        "list-1\tE:AAPL\n-\n",
        "kept as Taji's"
    );
    assert!(!stream.serves(&aapl), "not yet subscribed by the page");

    r.tick(&at, &quoted(&["AAPL"]), true, [true, false]).await;
    assert!(stream.serves(&aapl), "the page's row serves its quotes");
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert!(!stream.serves(&aapl), "the poll's again once unsubscribed");
}

#[tokio::test]
async fn a_served_quote_whose_row_is_quiet_30s_returns_to_the_poll() {
    let server = MockServer::start().await;
    let s = session(&server);
    let stream = stream();
    let aapl = equity("AAPL");
    let _quotes = stream.hold_ticks(&aapl, DataProduct::Quotes).unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, _d) = rows("list-1\tE:AAPL\n-\n", 2);

    r.tick(&at, &quoted(&["AAPL"]), true, [true, false]).await;
    assert!(stream.serves(&aapl));
    r.page -= Duration::from_secs(30);
    r.tick(&at, &quoted(&["AAPL"]), true, [true, false]).await;
    assert!(!stream.serves(&aapl), "subscribed, but no row for 30 s");
    assert!(calls(&server).await.is_empty(), "its row stays listed");
}

#[tokio::test]
async fn an_add_the_venue_refuses_is_not_sent_again() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(
            json!({"params": {"name": "add_to_watchlist"}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"jsonrpc": "2.0", "id": 1,
            "result": {"isError": true, "content": [{"type": "text", "text": "Instrument not listable"}]}})))
        .mount(&server)
        .await;
    let s = session(&server);
    let stream = stream();
    let _quotes = stream
        .hold_ticks(&equity("AAPL"), DataProduct::Quotes)
        .unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, _d) = rows("list-1\n-\n", 2);

    for _ in 0..3 {
        r.tick(&at, &quoted(&[]), true, [true, false]).await;
        age(&mut r, 10);
    }
    assert_eq!(sent(&server, "add_to_watchlist").await.len(), 1);
}

#[tokio::test]
async fn a_quote_only_index_is_never_written() {
    let server = MockServer::start().await;
    let s = session(&server);
    let stream = stream();
    let spx: Subject = "index:$SPX".parse().unwrap();
    let _quotes = stream.hold_ticks(&spx, DataProduct::Quotes).unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, _d) = rows("list-1\n-\n", 2);

    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert!(calls(&server).await.is_empty(), "no index id read, no add");
}

#[tokio::test(start_paused = true)]
async fn a_busy_lane_leaves_the_write_to_a_later_tick_with_no_sleep() {
    let server = MockServer::start().await;
    answer(&server, "add_to_watchlist", json!({"data": {}})).await;
    let s = session(&server);
    let stream = stream();
    let _quotes = stream
        .hold_ticks(&equity("AAPL"), DataProduct::Quotes)
        .unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, dir) = rows("list-1\n-\n", 2);

    let order = s.ordering();
    let started = tokio::time::Instant::now();
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(started.elapsed(), Duration::ZERO, "no sleep");
    drop(order);
    assert!(sent(&server, "add_to_watchlist").await.is_empty());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("lists")).unwrap(),
        "list-1\n-\n"
    );

    // Past the order's 2 s quiet and the live set's 10 s coalescing.
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(sent(&server, "add_to_watchlist").await.len(), 1);
}

#[tokio::test]
async fn a_gone_list_is_recreated_once_and_a_second_loss_that_day_is_noted() {
    let server = MockServer::start().await;
    answer(
        &server,
        "get_watchlist_items",
        json!({"error": "list not found"}),
    )
    .await;
    // Listed without Taji's list while it is read back gone and made, with it once made, then gone again.
    let mine = json!({"id": "mine", "display_name": "foo", "owner_type": "custom"});
    let made = json!({"id": "list-9", "display_name": "Taji", "owner_type": "custom"});
    answer_n(
        &server,
        "get_watchlists",
        json!({"data": {"watchlists": [mine]}}),
        2,
    )
    .await;
    answer_n(
        &server,
        "get_watchlists",
        json!({"data": {"watchlists": [mine, made]}}),
        1,
    )
    .await;
    answer(
        &server,
        "get_watchlists",
        json!({"data": {"watchlists": [mine]}}),
    )
    .await;
    answer(
        &server,
        "create_watchlist",
        json!({"data": {"operation": "created"}}),
    )
    .await;
    let s = session(&server);
    let stream = stream();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, dir) = rows("list-1\n-\n", 2);
    let kept = || std::fs::read_to_string(dir.path().join("lists")).unwrap();

    age(&mut r, 300);
    r.tick(&at, &quoted(&[]), true, [false; 2]).await;
    assert_eq!(kept(), "-\n-\n", "read back gone");
    r.tick(&at, &quoted(&[]), true, [false; 2]).await;
    assert_eq!(kept(), "list-9\n-\n", "recreated");
    age(&mut r, 10);
    r.tick(&at, &quoted(&[]), true, [false; 2]).await;
    assert_eq!(sent(&server, "create_watchlist").await.len(), 1);

    // Its widget shows it again by name, then it is deleted again the same day.
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    age(&mut r, 300);
    let note = r.tick(&at, &quoted(&[]), true, [false; 2]).await;
    assert_eq!(
        note.as_deref(),
        Some(
            "Robinhood Legend's watchlist Taji was deleted twice in a day, so its symbols poll; \
             Robinhood has not made Taji's watchlist Taji 2 yet, so its symbols poll until it is"
        )
    );
    age(&mut r, 10);
    r.tick(&at, &quoted(&[]), true, [false; 2]).await;
    assert_eq!(
        sent(&server, "create_watchlist").await.len(),
        1,
        "once a day"
    );
}

#[tokio::test]
async fn a_trades_hold_the_page_does_not_draw_is_lapsed_and_its_re_ask_routed_elsewhere_with_no_flap()
 {
    let server = MockServer::start().await;
    answer(&server, "add_to_watchlist", json!({"data": {}})).await;
    answer(&server, "remove_from_watchlist", json!({"data": {}})).await;
    let s = session(&server);
    let stream = stream();
    // Symbols no other test holds: the refusals are the process's.
    let (x, y) = (equity("ZQXA"), equity("ZQXB"));
    let mut tape_x = stream.hold_ticks(&x, DataProduct::Trades).unwrap();
    let mut tape_y = stream.hold_ticks(&y, DataProduct::Trades).unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: &REFUSALS,
    };
    let refuses = |item: &Subject| {
        (crate::source::FACTS.refuses)(
            DataProduct::Trades,
            &Get::new(DataProduct::Trades, vec![item.clone()], 0),
        )
    };
    let (mut r, _d) = rows("list-1\n-\n", 2);

    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(sent(&server, "add_to_watchlist").await.len(), 1);
    assert_eq!(refuses(&y), None);

    // A sort leaves ZQXB's row undrawn 30 s on.
    age(&mut r, 30);
    r.tick(&at, &quoted(&["ZQXA"]), true, [true, false]).await;
    assert_eq!(tape_y.try_recv(), Err(TryRecvError::Closed), "lapsed");
    assert_eq!(tape_x.try_recv(), Err(TryRecvError::Empty), "held on");
    let unrendered =
        Some("Robinhood Legend's watchlist is not drawing this symbol's row".to_string());
    assert_eq!(refuses(&y), unrendered, "the re-ask passes Robinhood over");
    assert_eq!(refuses(&x), None);

    // The re-ask went to others, so only ZQXA is held: ZQXB stays refused, never re-added, never lapsed again.
    for _ in 0..3 {
        age(&mut r, 10);
        r.tick(&at, &quoted(&["ZQXA"]), true, [true, false]).await;
        assert_eq!(refuses(&y), unrendered);
    }
    assert_eq!(sent(&server, "add_to_watchlist").await.len(), 1);
}

#[tokio::test]
async fn a_widget_drawing_none_of_its_rows_is_noted() {
    let server = MockServer::start().await;
    answer(&server, "add_to_watchlist", json!({"data": {}})).await;
    let s = session(&server);
    let stream = stream();
    let _quotes = stream
        .hold_ticks(&equity("AAPL"), DataProduct::Quotes)
        .unwrap();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, _d) = rows("list-1\n-\n", 2);

    let unmade =
        "Robinhood has not made Taji's watchlist Taji 2 yet, so its symbols poll until it is";
    assert_eq!(
        r.tick(&at, &quoted(&[]), true, [true, false])
            .await
            .as_deref(),
        Some(unmade)
    );
    age(&mut r, 30);
    assert_eq!(
        r.tick(&at, &quoted(&[]), true, [true, false])
            .await
            .as_deref(),
        Some(
            format!(
                "Robinhood Legend's watchlist Taji shows none of its rows, so its symbols poll; {unmade}"
            )
            .as_str()
        )
    );
}

#[tokio::test]
async fn an_unmade_list_is_made_again_at_most_once_a_minute() {
    let server = MockServer::start().await;
    let s = session(&server);
    let stream = stream();
    let at = Facing {
        session: Some(&s),
        stream: &stream,
        refusals: own(),
    };
    let (mut r, _d) = rows("list-1\n-\n", 2);
    r.make_after = [0; 2];
    let tries = || async { sent(&server, "get_watchlists").await.len() };

    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(tries().await, 1, "tried on the first tick");
    age(&mut r, 10);
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(tries().await, 1, "not again within the minute");
    age(&mut r, 60);
    r.tick(&at, &quoted(&[]), true, [true, false]).await;
    assert_eq!(tries().await, 2, "again after it");
}

/// Legend's MCP for Level 2, faked: Taji's layout listing `chart-1`, whether Level 2 is listed, the lane's answers to
/// each add (then `Ok`), and each add sent.
struct Indicators {
    listed: Mutex<bool>,
    /// An add lists Level 2.
    takes: bool,
    lane: Mutex<Vec<Lane>>,
    adds: Mutex<Vec<String>>,
    /// Each read of the indicators fails.
    unread: bool,
}

const TAJI: &str = "1a2b3c4d-0000-4000-8000-000000000002";

fn indicators(listed: bool, takes: bool, lane: Vec<Lane>) -> Indicators {
    Indicators {
        listed: Mutex::new(listed),
        takes,
        lane: Mutex::new(lane),
        adds: Mutex::default(),
        unread: false,
    }
}

impl LegendMcp for Indicators {
    fn layouts(&self) -> BoxFuture<'_, Result<Vec<Layout>, McpError>> {
        Box::pin(async {
            Ok(vec![Layout {
                id: TAJI.into(),
                name: "Taji".into(),
                widgets: vec![("chart-1".into(), "CHART".into())],
            }])
        })
    }

    fn interval<'a>(&'a self, _: &'a str, _: Interval) -> BoxFuture<'a, Result<(), Lane>> {
        Box::pin(async { Ok(()) })
    }

    fn chart_interval<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<Interval>, McpError>> {
        Box::pin(async { Ok(Some(Interval::OneMinute)) })
    }

    fn level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<bool, McpError>> {
        let listed = chart == "chart-1" && *self.listed.lock().unwrap();
        let unread = self.unread;
        Box::pin(async move {
            match unread {
                true => Err(McpError::Shape("get_legend_indicators: no charts".into())),
                false => Ok(listed),
            }
        })
    }

    fn add_level_two<'a>(&'a self, chart: &'a str) -> BoxFuture<'a, Result<(), Lane>> {
        let lane = self.lane.lock().unwrap().pop();
        if lane.is_none() {
            self.adds.lock().unwrap().push(chart.to_string());
            *self.listed.lock().unwrap() |= self.takes;
        }
        Box::pin(async move { lane.map_or(Ok(()), Err) })
    }
}

/// The page, faked: each reload counted, an `Order` subscribed after one when `streams` and Level 2 is listed.
struct Shown<'a> {
    legend: &'a Indicators,
    streams: bool,
    reloads: Mutex<usize>,
    orders: Mutex<bool>,
}

fn shown(legend: &Indicators, streams: bool) -> Shown<'_> {
    Shown {
        legend,
        streams,
        reloads: Mutex::default(),
        orders: Mutex::default(),
    }
}

impl Reloads for Shown<'_> {
    async fn reload(&self) -> Result<(), Health> {
        *self.reloads.lock().unwrap() += 1;
        *self.orders.lock().unwrap() = self.streams && *self.legend.listed.lock().unwrap();
        Ok(())
    }

    fn orders(&self) -> bool {
        *self.orders.lock().unwrap()
    }

    fn candles(&self, _: &str, _: Interval) -> bool {
        false
    }
}

#[tokio::test(start_paused = true)]
async fn level_two_is_added_then_the_page_reloaded_once_and_confirmed() {
    let legend = indicators(false, true, vec![]);
    let page = shown(&legend, true);
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(true));
    assert_eq!(*legend.adds.lock().unwrap(), ["chart-1"]);
    assert_eq!(*page.reloads.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn level_two_listed_is_neither_added_nor_reloaded() {
    let legend = indicators(true, true, vec![]);
    let page = shown(&legend, true);
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(true));
    assert!(legend.adds.lock().unwrap().is_empty());
    assert_eq!(*page.reloads.lock().unwrap(), 0);
}

/// An unread list may hold Level 2 already: no add, which would put a second on the chart.
#[tokio::test(start_paused = true)]
async fn level_two_unread_is_not_added() {
    let legend = Indicators {
        unread: true,
        ..indicators(true, true, vec![])
    };
    let page = shown(&legend, true);
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(false));
    assert!(legend.adds.lock().unwrap().is_empty());
    assert_eq!(*page.reloads.lock().unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_busy_or_paused_lane_is_waited_out_before_the_add() {
    let until = Instant::now() + Duration::from_secs(20);
    let legend = indicators(false, true, vec![Lane::Paused(until), Lane::Busy]);
    let page = shown(&legend, true);
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(true));
    assert!(Instant::now() >= until, "not ready meanwhile");
    assert_eq!(legend.adds.lock().unwrap().len(), 1);
    assert_eq!(*page.reloads.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn level_two_unconfirmed_is_tried_once_more_then_noted() {
    // Listed, but no `Order` within 30 s of either reload: one add, two reloads.
    let legend = indicators(false, true, vec![]);
    let page = shown(&legend, false);
    let started = Instant::now();
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(false));
    assert_eq!(legend.adds.lock().unwrap().len(), 1);
    assert_eq!(*page.reloads.lock().unwrap(), 2);
    assert!(started.elapsed() >= 2 * LEVEL_TWO_CONFIRM);

    // Never listed: added again on the retry.
    let legend = indicators(false, false, vec![]);
    let page = shown(&legend, true);
    assert_eq!(level_two(&legend, &page, TAJI).await, Ok(false));
    assert_eq!(legend.adds.lock().unwrap().len(), 2);
    assert_eq!(*page.reloads.lock().unwrap(), 2);

    assert_eq!(
        with_level_two(true, Some("a list note".into())).as_deref(),
        Some("Legend's chart has no Level 2; a list note")
    );
    assert_eq!(with_level_two(false, None), None);
}

/// `add_legend_indicator` takes a catalog id, never a display name (refused live 2026-12-21: "invalid UUID length: 7").
#[test]
fn level_two_is_added_by_its_catalog_id() {
    let frame = |data: Value| json!({"result": {"structuredContent": {"data": data}}});
    let id = "00000000-0000-4000-8000-000000000002";
    let catalog = frame(json!({"built_in": [
        {"id": "00000000-0000-4000-8000-000000000001", "name": "RSI"},
        {"id": id, "name": "Level 2", "parameters": []},
    ]}));
    assert_eq!(level_two_id(&catalog).ok().as_deref(), Some(id));
    assert!(level_two_id(&frame(json!({"built_in": [{"id": "x", "name": "RSI"}]}))).is_err());
}

#[test]
fn level_two_is_read_under_its_chart_alone() {
    let frame = |data: Value| json!({"result": {"structuredContent": {"data": data}}});
    let of = |chart: &str, names: &[&str]| json!({"chart_id": chart, "indicators": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    let both = frame(json!({"charts": [of("chart-1", &["Level 2"]), of("chart-2", &["RSI"])]}));
    assert_eq!(lists_level_two(&both, "chart-1").ok(), Some(true));
    assert_eq!(lists_level_two(&both, "chart-2").ok(), Some(false));
    assert!(lists_level_two(&frame(json!({"layouts": []})), "chart-1").is_err());
    assert_eq!(
        lists_level_two(&frame(json!({"charts": []})), "chart-1").ok(),
        Some(false)
    );
}
