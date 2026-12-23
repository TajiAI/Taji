//! The chart subtree, read headless from a fixture: 78 generated RKLB 5m bars, one
//! pane, two EMAs computed ONCE through their `Def`'s batch compute, and a
//! snapshot of its nodes.
//!

use serde::Deserialize;
use taji_indicators_host::compute::Point;
use taji_pane_layout::persist::{DeskLayoutRecord, LayoutRecord};
use taji_trading::TradingModel;
use taji_trading::hub::store;
use taji_types::Timeframe;

use super::*;
pub(crate) use crate::fake::{
    ACCOUNT, columns, sim_root, sim_root_as, sim_root_on, stack_with_pane,
};
use rust_decimal::Decimal;

fn d(v: f64) -> rust_decimal::Decimal {
    taji_types::px::from_f64(v).unwrap()
}

const DESK_ID: &str = "01994f5c-8f00-7000-8000-00000000cafe";

pub(crate) fn desk_id() -> DeskId {
    DeskId(DESK_ID.parse().expect("a fixed desk id"))
}

fn node(tail: &str) -> String {
    match tail {
        "" => format!("desk/{DESK_ID}"),
        _ => format!("desk/{DESK_ID}/{tail}"),
    }
}

#[derive(Deserialize)]
struct BarRow {
    t: i64,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
    v: f64,
}

fn bars() -> Vec<Bar> {
    let rows: Vec<BarRow> =
        serde_json::from_str(include_str!("../../tests/fixtures/tree/bars.json"))
            .expect("the bar fixture parses");
    rows.into_iter()
        .map(|r| Bar {
            time: r.t,
            open: r.o,
            high: r.h,
            low: r.l,
            close: r.c,
            volume: r.v,
        })
        .collect()
}

/// The series the app streams, computed once here through the `Def`'s batch
/// compute, so the fixture's values are real EMA and its identity is the catalog's.
fn compute(bars: &[Bar], record: &IndicatorRecord) -> Vec<Series> {
    let def = taji_indicators::defs::resolve(&record.snapshot.definition)
        .expect("the fixture's indicator is a built-in");
    let time: Vec<i64> = bars.iter().map(|b| b.time).collect();
    let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect::<Vec<f64>>();
    let (open, high, low) = (col(|b| b.open), col(|b| b.high), col(|b| b.low));
    let (close, volume) = (col(|b| b.close), col(|b| b.volume));
    let none = vec![f64::NAN; bars.len()];
    let source: Vec<f64> = bars
        .iter()
        .map(|b| {
            def.source.of(&taji_indicators::stream::Bar {
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                ..Default::default()
            })
        })
        .collect();
    let columns = (def.compute)(
        &taji_indicators::Bars {
            time: &time,
            open: &open,
            high: &high,
            low: &low,
            close: &close,
            volume: &volume,
            session_date: &none,
            session_phase: &none,
            regular_open: &none,
            opens_session: false,
            events: &[],
        },
        &source,
        &record.snapshot.params,
    )
    .expect("the builtin computes over the fixture's bars");
    def.plots
        .iter()
        .zip(columns)
        .map(|(plot, column)| Series {
            name: plot.name.to_string(),
            points: time
                .iter()
                .zip(column)
                .map(|(&time, value)| Point {
                    time,
                    value,
                    valid: value.is_finite(),
                })
                .collect(),
            style: crate::indicators::style_of(crate::indicators::kind_word(plot.kind)),
        })
        .collect()
}

fn chart(pane: PaneRecord, record: &LayoutRecord) -> ChartNode {
    let bars = bars();
    let indicators = pane
        .indicators
        .iter()
        .map(|indicator| {
            (
                indicator.clone(),
                std::sync::Arc::new(compute(&bars, indicator)),
            )
        })
        .collect();
    let annotations = pane
        .symbol
        .as_ref()
        .and_then(|symbol| record.annotations.get(&symbol.to_string()))
        .cloned()
        .unwrap_or_default();
    ChartNode {
        pane,
        bars: bars.into(),
        history_rev: None,
        indicators,
        annotations,
    }
}

/// A tree assembled by hand ([`Tree::new`] + [`Tree::with_chart`]) rather than
/// captured off a live Desk.
impl Tree {
    pub(crate) fn with_chart(mut self, chart: ChartNode) -> Self {
        for (record, _) in &chart.indicators {
            if let Some(def) = taji_indicators::defs::resolve(&record.snapshot.definition) {
                self.defs.insert(record.id, def);
            }
        }
        self.charts.push(chart);
        self.charts.sort_by_key(|c| c.pane.pane_id);
        self.reseat_record();
        self
    }

    /// Re-derive the persisted record from the charts: one full-height column
    /// per pane, in pane-id order. A [`Self::from_desk`] tree keeps the
    /// capture's own topology instead.
    fn reseat_record(&mut self) {
        self.record.panes = self.charts.iter().map(|c| c.pane.clone()).collect();
        self.record.annotations = self
            .charts
            .iter()
            .filter_map(|c| Some((c.pane.symbol.as_ref()?.to_string(), c.annotations.clone())))
            .collect();
        self.record.chart_pane_id = self.charts.first().map(|c| c.pane.pane_id);
        let ids: Vec<u32> = self.charts.iter().map(|c| c.pane.pane_id).collect();
        let mut line = ids.iter().max().copied().unwrap_or(0);
        self.record.layout = if ids.is_empty() {
            DeskLayoutRecord::Empty
        } else {
            DeskLayoutRecord::Tree(columns(&ids, || {
                line += 1;
                line
            }))
        };
    }
}

fn record() -> LayoutRecord {
    serde_json::from_str(include_str!("../../tests/fixtures/tree/layout.json"))
        .expect("the layout fixture parses")
}

/// The fixture Desk's chart as a tree: 78 bars, two EMAs with the values
/// they computed, and the annotations drawn on the symbol. Every list under
/// `chart` has a row in it, which is what the wire's completeness walk needs.
pub(crate) fn tree() -> Tree {
    let record = record();
    let pane = record
        .panes
        .iter()
        .find(|p| p.kind == PaneKindRecord::Chart)
        .expect("the fixture's chart pane")
        .clone();
    Tree::new(desk_id()).with_chart(chart(pane, &record))
}

/// A fixture Desk's meta, every field fixed so a written snapshot is
/// byte-reproducible.
pub(crate) fn meta(id: DeskId) -> DeskMeta {
    DeskMeta {
        id,
        name: Some("open drive".to_string()),
        created_at: 1_788_465_300,
        last_active: chrono::DateTime::from_timestamp(1_788_465_300, 0).expect("a fixed stamp"),
        capital_allocation: 0.0,
        series: Vec::new(),
        watches: Vec::new(),
        watchlist: Vec::new(),
        watchlists: taji_pane_layout::Watchlists::default(),
        symbol_notes: Vec::new(),
    }
}

/// What an external agent wrote on the Desk reads back off the record,
/// oldest first, and the root body names it.
#[test]
fn the_notes_node_reads_and_describes() {
    let note = |text: &str| taji_pane_layout::Note {
        at_utc: 1_788_465_300,
        author: "claude-code".to_string(),
        text: text.to_string(),
    };
    let tree = tree().with_notes(&[note("AAPL held 200 today"), note("the open drove")]);

    let notes = tree.read(&node("notes")).expect("the notes node");
    let rows = notes.as_array().expect("a list");
    assert_eq!(rows.len(), 2, "{notes}");
    assert_eq!(rows[0]["text"], "AAPL held 200 today", "{notes}");
    assert_eq!(rows[0]["author"], "claude-code", "{notes}");
    assert_eq!(rows[0]["at_utc"], 1_788_465_300, "{notes}");
    assert_eq!(tree.describe(&node("notes")).as_deref(), Some("2 notes"));

    let root = tree.read(&node("")).expect("the root node");
    assert_eq!(root["notes"], notes, "{root}");

    // A Desk nobody wrote on reads as an empty list, never as no node.
    let bare = self::tree();
    assert_eq!(bare.read(&node("notes")), Some(serde_json::json!([])));
    assert_eq!(bare.describe(&node("notes")).as_deref(), Some("0 notes"));
}

/// The watchlist reads each listed symbol in order, with its class, its
/// instrument and the change on the previous close, `null` where a side is
/// missing.
#[test]
fn the_watchlist_reads_its_rows() {
    use crate::watchlist::Quote;
    let mut desk = meta(desk_id());
    desk.watchlist = vec![
        taji_pane_layout::Listed::Item(crate::it("equity:AAPL")),
        taji_pane_layout::Listed::Section("Futures".into()),
        taji_pane_layout::Listed::Item(crate::it("continuous:ES.c.0")),
        taji_pane_layout::Listed::Item(crate::it("crypto:BTC/USD")),
    ];
    desk.watchlists
        .columns
        .push(taji_pane_layout::WatchColumn::Figure(
            taji_pane_layout::WatchFigure::Volume,
        ));
    let tree = tree()
        .with_meta(desk)
        .with_watchlist(|symbol| match symbol.to_string().as_str() {
            "equity:AAPL" => Some(Quote {
                last: Some(d(105.0)),
                prev_close: Some(d(100.0)),
                volume: Some(d(2.5e6)),
                source: Some("alpaca".into()),
                ..Quote::default()
            }),
            "continuous:ES.c.0" => Some(Quote {
                last: Some(d(6_000.0)),
                source: Some("databento".into()),
                ..Quote::default()
            }),
            _ => None,
        });
    assert_eq!(
        tree.describe(&node("watchlist")).as_deref(),
        Some("3 symbols")
    );
    let read = tree.read(&node("watchlist")).expect("the watchlist node");
    assert_eq!(
        (
            &read["name"],
            &read["lists"],
            &read["columns"],
            &read["logo"],
            &read["show"]
        ),
        (
            &serde_json::json!("Watchlist"),
            &serde_json::json!([{"name": "Watchlist", "symbols": 3}]),
            &serde_json::json!(["last", "change", "change_pct", "ext", "volume"]),
            &serde_json::json!(true),
            &serde_json::json!("symbol"),
        )
    );
    let mut rows = read["rows"].as_array().expect("a list").clone();
    assert_eq!(
        rows.remove(1),
        serde_json::json!({"symbol": "###Futures", "section": "Futures"})
    );
    let keys: BTreeSet<&str> = rows[0]
        .as_object()
        .expect("a row")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "symbol",
            "class",
            "instrument",
            "last",
            "prev_close",
            "change",
            "change_pct",
            "volume",
            "session_close",
            "ext_change",
            "ext_change_pct",
            "source",
            "refused",
            "computed",
            "added",
            "added_refused",
        ])
    );
    assert_eq!(rows[0]["symbol"], "equity:AAPL");
    assert_eq!(rows[0]["class"], "equity");
    assert_eq!(
        rows[0]["instrument"],
        json!(instrument_spec(&crate::it("equity:AAPL")))
    );
    assert_eq!(
        (rows[0]["change"].as_str(), rows[0]["change_pct"].as_str()),
        (Some("5"), Some("5"))
    );
    assert_eq!(rows[1]["class"], "future");
    assert_eq!(
        rows[1]["change"],
        Value::Null,
        "no previous close, no change"
    );
    assert_eq!(rows[2]["class"], "crypto");
    assert_eq!(
        rows[2]["last"],
        Value::Null,
        "a symbol the feed has not seen"
    );

    let bare = self::tree();
    assert_eq!(
        bare.read(&node("watchlist")).expect("a node")["rows"],
        serde_json::json!([])
    );
    assert_eq!(
        bare.describe(&node("watchlist")).as_deref(),
        Some("0 symbols")
    );
}

/// Each symbol row carries a cell per added column, in order: a product
/// column's as last landed, a tool column's off its stored table on the
/// row's symbol; `null` where either has no row.
#[test]
fn a_watchlist_row_joins_its_added_columns() {
    use crate::reach::tests::{Hub, landed, ranked, store, wall};
    use taji_pane_layout::{Listed, ToolColumn, WatchColumn};
    let dir = tempfile::tempdir().unwrap();
    let table = taji_types::ids::mint("table").to_string();
    store(dir.path(), &ranked(&table, 1_000, 2));
    let runs = crate::study::runs::Runs::default();
    let hub = Hub::default();
    hub.row("equity:AAPL", 100, 5.0, None);
    let mut cells = crate::reach::Cells::default();
    let listed = ["equity:AAPL", "equity:MSFT"].map(crate::it);
    let wanted = listed.iter().map(|item| (wall("call_wall"), item.clone()));
    cells.ask(
        wanted,
        runs.reach(),
        || hub.reader(),
        200,
        std::time::Instant::now(),
    );
    landed(&mut cells, runs.reach());
    let tool = |column: &str| WatchColumn::Tool {
        tool: ToolColumn {
            table: table.clone(),
            column: column.into(),
            label: None,
        },
    };
    let mut desk = meta(desk_id());
    desk.watchlist = listed.into_iter().map(Listed::Item).collect();
    desk.watchlists.columns.extend([
        tool("rank"),
        WatchColumn::Product {
            product: wall("call_wall"),
        },
        tool("gap"),
    ]);
    let tree = tree()
        .with_meta(desk)
        .with_studies(runs)
        .with_path(Some(dir.path().to_path_buf()));
    let read = tree.read(&node("watchlist")).expect("the watchlist node");
    let cell = |value: f64, provider: Option<&str>, at: i64| json!({"value": value, "provider": provider, "at_utc": at});
    assert_eq!(
        read["rows"][0]["added"],
        json!([
            cell(2.0, None, 1_000),
            cell(5.0, Some("toy"), 100),
            cell(9.0, None, 1_000)
        ])
    );
    assert_eq!(read["rows"][1]["added"], json!([null, null, null]));
}

/// Symbol notes read whole, newest edit first, or narrowed to one symbol.
#[test]
fn symbol_notes_read_whole_or_by_symbol() {
    let mut desk = meta(desk_id());
    let note = |id: &str, symbol: Option<&str>| taji_pane_layout::SymbolNote {
        id: id.into(),
        symbol: symbol.map(str::to_string),
        text: "t".into(),
        created_utc: 1,
        edited_utc: 1,
    };
    desk.symbol_notes = vec![note("b", None), note("a", Some("equity:SPY"))];
    let tree = tree().with_meta(desk);
    let ids = |path: &str| -> Vec<Value> {
        let read = tree.read(&node(path)).expect("a node");
        read.as_array()
            .expect("a list")
            .iter()
            .map(|n| n["id"].clone())
            .collect()
    };
    assert_eq!(ids("symbol_notes"), ["b", "a"]);
    assert_eq!(ids("symbol_notes?symbols=equity:SPY"), ["a"]);
    assert_eq!(ids("symbol_notes?symbols=equity:QQQ,equity:SPY"), ["a"]);
    assert_eq!(
        ids("symbol_notes?symbols=equity:spy"),
        ["a"],
        "spelled as add stores it"
    );
    assert_eq!(
        tree.describe(&node("symbol_notes")).as_deref(),
        Some("2 symbol notes")
    );
}

/// The check-in read: a month of notes bounded to the hours being read and to
/// one seat's telemetry, which is what keeps a raw log readable in one
/// answer. Nothing is summarized — the lines themselves come back.
#[test]
fn the_notes_node_takes_a_range_and_an_author() {
    let note = |at_utc: i64, author: &str, text: &str| taji_pane_layout::Note {
        at_utc,
        author: author.to_string(),
        text: text.to_string(),
    };
    // 2026-09-03, 19:55Z / 20:55Z / 21:55Z.
    let (t0, t1, t2) = (1_788_465_300, 1_788_468_900, 1_788_472_500);
    let tree = tree().with_notes(&[
        note(t0, "claude-code", "the open drove"),
        note(t1, "seat:breakout", "breakout long 100 AMD"),
        note(t2, "claude-code", "flat by the bell"),
    ]);
    let read = |query: &str| {
        tree.read(&node(&format!("notes?{query}")))
            .unwrap_or_else(|| panic!("the notes node for {query}"))
    };
    let rows = |query: &str| read(query).as_array().expect("a list").len();

    assert_eq!(
        tree.read(&node("notes")).expect("the notes node"),
        read("author="),
        "an empty word is an absent one, as the wire's other reads take it",
    );
    assert_eq!(rows(&format!("from={t1}")), 2);
    assert_eq!(rows(&format!("to={t1}")), 2, "both ends are inclusive");
    assert_eq!(rows(&format!("from={t1}&to={t1}")), 1);
    assert_eq!(
        rows("from=2026-09-03T20:55:00Z"),
        2,
        "RFC 3339 spells the same instant as its seconds",
    );
    assert_eq!(rows("author=seat:breakout"), 1);
    let one = read(&format!("from={t0}&to={t2}&author=seat%3Abreakout"));
    assert_eq!(one.as_array().expect("a list").len(), 1, "{one}");
    assert_eq!(one[0]["text"], "breakout long 100 AMD", "{one}");
    assert_eq!(rows(&format!("from={t2}&author=seat:breakout")), 0);
    assert!(
        tree.read(&node("notes?from=yesterday")).is_none(),
        "a bound that is not an instant is no node, never a wider answer",
    );
}

/// `fills` and `orders` bounded the same way, over a recorded journal: three
/// executions and three intents at t0 < t1 < t2, and the undated venue-held row
/// a bound leaves out.
#[test]
fn the_fills_and_orders_nodes_take_a_range() {
    let (t0, t1, t2) = (1_788_465_300, 1_788_468_900, 1_788_472_500);
    let fill = |at: i64, id: &str| serde_json::json!({ "at": at, "execution_id": id });
    let order = |at_utc: i64, id: &str| {
        crate::wire::book::tests::stop_of_ours(id, ACCOUNT, "209.5", "1", at_utc)
    };
    let [i0, i1, i2] = ["0", "1", "2"].map(|n| format!("00000000-0000-0000-0000-00000000000{n}"));
    let trading = TradingNode::pinned(serde_json::json!({ ACCOUNT: {
        "account": { "account": ACCOUNT },
        "fills": [fill(t0, "x-0"), fill(t1, "x-1"), fill(t2, "x-2")],
        "orders": [
            order(t0, &i0),
            order(t1, &i1),
            order(t2, &i2),
            // A row the venue holds and this app did not place: no event of
            // ours dates it.
            taji_trading::Order::Venue(Box::new(taji_trading::VenueOrder {
                order_id: "ord-9".into(),
                venue_held: true,
                symbol: None,
                item: None,
                side: None,
                exec: None,
                price: None,
                limit: None,
                stop: None,
                qty: None,
                tif: None,
                state: "new".into(),
                cancelable: true,
                group: Vec::new(),
            })),
        ],
    }}));
    let read = |tail: &str| {
        trading
            .read(&format!("trading/{ACCOUNT}/{tail}"))
            .unwrap_or_else(|| panic!("the {tail} node"))
    };
    let rows = |tail: &str| {
        let body = read(tail);
        body.get("rows")
            .unwrap_or(&body)
            .as_array()
            .expect("a list")
            .len()
    };

    assert_eq!(rows("fills"), 3, "no query is the whole journal");
    assert_eq!(rows(&format!("fills?from={t1}")), 2);
    assert_eq!(rows(&format!("fills?to={t1}")), 2);
    assert_eq!(rows(&format!("fills?from={t1}&to={t1}")), 1);
    let ids: Vec<Value> = read("orders")["rows"]
        .as_array()
        .expect("the rows")
        .iter()
        .map(|row| row.get("intent_id").unwrap_or(&row["order_id"]).clone())
        .collect();
    assert_eq!(
        ids,
        ["ord-9", &i2, &i1, &i0],
        "newest first, the undated venue-held row ahead",
    );
    assert_eq!(
        rows(&format!("orders?from={t1}")),
        2,
        "the venue-held row is inside no bound",
    );
    assert_eq!(rows(&format!("orders?to={t0}")), 1);
    assert_eq!(rows(&format!("orders?working=1&from={t1}")), 2);
    let working = read(&format!("orders?working=1&from={t1}"));
    assert_eq!(
        (
            working["rows"].as_array().map(Vec::len),
            &working["rows_total"]
        ),
        (Some(2), &serde_json::json!(2)),
        "the working read is the same {{rows, rows_total}}",
    );
    let cut = read(&format!("orders?from={t1}&limit=1"));
    assert_eq!(
        (
            rows(&format!("orders?from={t1}&limit=1")),
            &cut["rows_total"]
        ),
        (1, &serde_json::json!(2))
    );
    assert!(
        trading
            .read(&format!("trading/{ACCOUNT}/fills?to=noon"))
            .is_none(),
        "a bound that is not an instant is no node",
    );
    assert!(
        trading
            .read(&format!("trading/{ACCOUNT}/draft?from={t0}"))
            .is_none(),
        "every other node answers a query as it did before: no node",
    );
}

/// A row whose item no longer parses (`equity:BRK/B`, journaled before
/// `validate` refused it) is served as the model rendered it, and the rows
/// beside it with it: one row never takes the list down.
#[test]
fn the_orders_read_serves_a_row_whose_item_does_not_parse() {
    let order = |at_utc: i64, id: &str| {
        serde_json::to_value(crate::wire::book::tests::stop_of_ours(
            id, ACCOUNT, "209.5", "1", at_utc,
        ))
        .expect("a row")
    };
    let mut bad = order(1_788_465_300, "00000000-0000-0000-0000-000000000001");
    bad["item"] = json!("equity:BRK/B");
    let good = order(1_788_468_900, "00000000-0000-0000-0000-000000000002");
    let trading = TradingNode::pinned(json!({ ACCOUNT: {
        "account": { "account": ACCOUNT },
        "orders": [bad.clone(), good.clone()],
    }}));
    for (query, rows) in [("", json!([good, bad])), ("?working=1", json!([bad, good]))] {
        assert_eq!(
            trading.read(&format!("trading/{ACCOUNT}/orders{query}")),
            Some(json!({ "rows": rows, "rows_total": 2 })),
            "orders{query}",
        );
    }
}

fn round_trip(id: &str, closed_at: i64, pnl: i64) -> Value {
    let amd = taji_brokerage::intent::Instrument::Equity {
        symbol: "AMD".to_string(),
    };
    serde_json::to_value(taji_brokerage::trips::RoundTrip {
        id: id.to_string(),
        symbol: "AMD".to_string(),
        instrument: amd,
        side: "long".to_string(),
        desk_id: None,
        owner: None,
        qty: rust_decimal::Decimal::ONE,
        entry_price: None,
        exit_price: None,
        opened_at: None,
        closed_at: Some(closed_at),
        last_at: closed_at,
        pnl: Some(rust_decimal::Decimal::from(pnl)),
        fees: None,
        return_pct: None,
        fills: vec![id.to_string()],
    })
    .expect("a trade serializes")
}

/// `trades` pages newest first and `analytics` bounds on `closed_at`, over a
/// recording as over a live book: one path.
#[test]
fn the_trades_and_analytics_nodes_take_a_bound() {
    let (t0, t1, t2) = (1_788_465_300, 1_788_468_900, 1_788_472_500);
    let trading = TradingNode::pinned(serde_json::json!({ ACCOUNT: {
        "account": { "account": ACCOUNT },
        "trades": [round_trip("x-2", t2, 30), round_trip("x-1", t1, -10), round_trip("x-0", t0, 500)],
    }}));
    let read = |tail: &str| trading.read(&format!("trading/{ACCOUNT}/{tail}"));

    let page = read("trades?limit=1").expect("the trades node");
    assert_eq!(page["rows_total"], 3, "{page}");
    assert_eq!(page["rows"].as_array().map(Vec::len), Some(1), "{page}");
    assert_eq!(page["rows"][0]["id"], "x-2", "newest first");
    assert_eq!(
        read(&format!("trades?from={t1}")).expect("bounded")["rows_total"],
        2
    );
    assert!(read("trades?limit=0").is_none());
    assert_eq!(
        crate::tree::query_error(&format!("trading/{ACCOUNT}/trades"), "limit=0"),
        Some("limit is 1..10000"),
        "the wire's 400",
    );

    let bounded = read(&format!("analytics?from={t1}&to={t2}")).expect("the analytics node");
    assert_eq!(
        (&bounded["trades"], &bounded["net"], &bounded["win_rate"]),
        (
            &serde_json::json!(2),
            &serde_json::json!("20"),
            &serde_json::json!("50")
        ),
        "{bounded}"
    );
    assert_eq!(read("analytics").expect("unbounded")["trades"], 3);
    assert!(
        crate::tree::query_error(&format!("trading/{ACCOUNT}/analytics"), "limit=5").is_some(),
        "analytics takes no limit",
    );
}

/// A live round trip: the closing fill states the basis it met, and the book
/// reads one trade.
#[tokio::test]
async fn a_live_round_trip_is_one_trade_and_its_close_states_its_basis() {
    let (_dir, model) = sim_model().await;
    model.mark(
        "AMD",
        rust_decimal::Decimal::new(21310, 2),
        taji_types::clock::now(),
    );
    for side in [
        taji_brokerage::intent::Side::Buy,
        taji_brokerage::intent::Side::Sell,
    ] {
        model
            .place_at_market(
                &"equity:AMD".parse().unwrap(),
                side,
                rust_decimal::Decimal::new(100, 0),
                false,
            )
            .await
            .expect("the sim fills at market");
    }
    let trading = TradingNode::live(vec![model], std::collections::BTreeMap::new());
    let read = |tail: &str| {
        trading
            .read(&format!("trading/{ACCOUNT}/{tail}"))
            .unwrap_or_else(|| panic!("the {tail} node"))
    };

    let fills = read("fills");
    assert_eq!(fills[0]["basis_at_close"], Value::Null, "{fills}");
    assert_eq!(fills[1]["basis_at_close"], "213.1", "{fills}");
    let trades = read("trades");
    assert_eq!(trades["rows_total"], 1, "{trades}");
    assert_eq!(trades["rows"][0]["entry_price"], "213.1", "{trades}");
    assert_eq!(trades["rows"][0]["pnl"], "0", "{trades}");
    assert_eq!(read("analytics")["trades"], 1);
}

/// The same bound over a live book: the journal's own stamp dates each fill,
/// and an order is dated by the `IntentReceived` that opened it.
#[tokio::test]
async fn a_live_books_fills_and_orders_carry_the_instant_the_bound_reads() {
    let _vendors = crate::wire::fixture::composed();
    let (_dir, model) = sim_model().await;
    model.mark(
        "AMD",
        rust_decimal::Decimal::new(21310, 2),
        taji_types::clock::now(),
    );
    model.stage(draft(20500)).expect("the draft seats");
    model.place(false).await.expect("the resting limit places");
    model
        .place_at_market(
            &"equity:AMD".parse().unwrap(),
            taji_brokerage::intent::Side::Buy,
            rust_decimal::Decimal::new(100, 0),
            false,
        )
        .await
        .expect("the sim fills at market");
    let trading = TradingNode::live(vec![model], std::collections::BTreeMap::new());
    let rows = |tail: &str| {
        let body = trading
            .read(&format!("trading/{ACCOUNT}/{tail}"))
            .unwrap_or_else(|| panic!("the {tail} node"));
        body.get("rows").cloned().unwrap_or(body)
    };

    for node in ["fills", "orders"] {
        let whole = rows(node);
        let ats: Vec<i64> = whole
            .as_array()
            .expect("a list")
            .iter()
            .map(|row| {
                row[if node == "fills" { "at" } else { "at_utc" }]
                    .as_i64()
                    .unwrap_or_else(|| panic!("every {node} row carries an instant: {whole}"))
            })
            .collect();
        assert!(!ats.is_empty(), "the {node} node has rows: {whole}");
        let (first, last) = (
            *ats.iter().min().expect("a row"),
            *ats.iter().max().expect("a row"),
        );
        assert_eq!(rows(&format!("{node}?from={first}")), whole, "{whole}");
        assert_eq!(
            rows(&format!("{node}?from={}", last + 1)),
            serde_json::json!([]),
            "{whole}",
        );
        assert_eq!(
            rows(&format!("{node}?to={}", first - 1)),
            serde_json::json!([]),
            "{whole}",
        );
    }
}

#[test]
fn the_desk_line_names_the_chart() {
    assert_eq!(
        tree().describe(&node("")).as_deref(),
        Some("RKLB · 5m · 09:30–15:55 ET · 2 indicators"),
    );
}

#[test]
fn the_view_is_the_binding_and_what_is_on_screen() {
    let tree = tree();
    assert_eq!(
        tree.describe(&node("chart/view")).as_deref(),
        Some("RKLB · 5m · 09:30–15:55 ET · 78 bars · 48.64–50.36"),
    );
    let view = tree.read(&node("chart/view")).expect("the view node");
    assert_eq!(view["symbol"], "equity:RKLB");
    assert_eq!(view["timeframe"], "5m");
    assert_eq!(view["bar_count"], 78);
    // No verb set a range: the window opens on its default frame.
    assert_eq!(view["visible_range"], Value::Null);
    let bars = &tree.charts[0].bars;
    let low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let high = bars
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(
        view["price_range"],
        json!({ "low": low.to_string(), "high": high.to_string() }),
        "the bars' own prices as decimal strings, no float tail"
    );
    assert!(super::price_range(&[]).is_none());
}

#[test]
fn a_computed_price_is_its_shortest_text_and_null_when_not_finite() {
    assert_eq!(
        super::price(0.1 + 0.2).as_deref(),
        Some("0.30000000000000004")
    );
    assert_eq!(super::price(63.794).as_deref(), Some("63.794"));
    for gap in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(super::price(gap), None);
    }
}

/// A query no node can answer is 400 `bad_ask` before any read: a bound that
/// is no instant, `from` past `to`, a trading list's bad words. A span of one
/// instant, RFC 3339 and a clean query pass.
#[test]
fn a_query_no_node_can_answer_is_refused_before_the_read() {
    for bad in [
        "desk/d/notes?from=20&to=10",
        "desk/d/notes?from=yesterday",
        "desk/d/chart/drawings/values?from=5&to=3",
        "desk/d/chart/profile?to=soon",
        "trading/taji_sim/orders?working=1&limit=5",
        "trading/taji_sim/orders?limit=0",
        "trading/taji_sim/analytics?limit=5",
        "desk/d/symbol_notes?symbol=SPY",
        "desk/d/symbol_notes?symbols=SPY",
    ] {
        let refused = super::query_refusal(bad).unwrap_or_else(|| panic!("{bad} was served"));
        let body: Value = serde_json::from_slice(&refused.body).expect("json");
        assert_eq!(
            (refused.status, &body["error"]),
            (400, &json!("bad_ask")),
            "{bad}"
        );
        assert!(body["reason"].is_string(), "{bad}: {body}");
    }
    for fine in [
        "desk/d/notes",
        "desk/d/notes?from=10&to=10",
        "desk/d/notes?from=2026-09-03T20:55:00Z&to=1788472500",
        "desk/d/notes?author=seat%3Abreakout",
        "trading/taji_sim/orders?working=1",
    ] {
        assert!(super::query_refusal(fine).is_none(), "{fine}");
    }
}

#[test]
fn a_span_that_crosses_days_reads_as_dates() {
    let record = record();
    let mut pane = record
        .panes
        .iter()
        .find(|p| p.kind == PaneKindRecord::Chart)
        .expect("the fixture's chart pane")
        .clone();
    // 2026-09-03 09:30 ET → 2026-09-09 09:30 ET: the span a daily binding has.
    pane.visible_range = Some(VisibleRangeRecord {
        start_utc: 1_788_442_200,
        end_utc: 1_788_960_600,
    });
    let tree = Tree::new(desk_id()).with_chart(chart(pane, &record));
    assert_eq!(
        tree.describe(&node("chart/view")).as_deref(),
        Some("RKLB · 5m · 2026-09-03–2026-09-09 ET · 78 bars · 48.64–50.36"),
    );
}

#[test]
fn a_one_chart_desk_reads_its_own_pane_named_or_not() {
    let tree = tree();
    let pane = tree.charts[0].pane.pane_id;
    assert_eq!(
        tree.read(&node(&format!("chart/{pane}/indicators"))),
        tree.read(&node("chart/indicators")),
    );
    assert!(
        tree.read(&node(&format!("chart/{}/view", pane + 1)))
            .is_none()
    );
}

#[test]
fn an_indicator_reads_its_definition_series_and_provenance() {
    let tree = tree();
    let id = record().panes[0].indicators[0].id.0.to_string();
    let path = node(&format!("chart/indicators/{id}"));

    assert_eq!(
        tree.describe(&path).as_deref(),
        Some("A  EMA(20) · overlay · 59 pts · last 49.51"),
    );

    let read = tree.read(&path).expect("the indicator node");
    assert_eq!(read["definition"]["source"], "EMA");
    assert_eq!(read["definition"]["pane"], "overlay");
    assert_eq!(read["definition"]["params"]["period"], 20);
    assert_eq!(
        read["series"],
        serde_json::json!(["ema", "ma", "bb_upper", "bb_lower"])
    );
    assert!(
        read.get("values").is_none(),
        "a binding, never its values: {read}"
    );

    assert_eq!(
        read["provenance"]["bars_sha"],
        bars_sha(&tree.charts[0].bars),
        "the values are pinned to the bars they were computed over"
    );
    assert_eq!(read["provenance"]["definition"], read["definition"]["id"]);
}

/// The list node carries each binding's series names and never its values.
#[test]
fn the_list_names_each_bindings_series() {
    let tree = tree();
    let list = tree
        .read(&node("chart/indicators"))
        .expect("the indicators node");
    for row in list.as_array().expect("rows") {
        assert!(
            row.get("values").is_none() && row.get("provenance").is_none(),
            "{row}"
        );
        assert_eq!(
            row["series"],
            serde_json::json!(["ema", "ma", "bb_upper", "bb_lower"]),
            "{row}"
        );
    }
}

/// `record`'s pinned series on `tree`'s one chart.
fn pinned_series(tree: &Tree, record: &IndicatorRecord) -> Value {
    let pane = tree.charts[0].pane.pane_id.to_string();
    tree.snapshot()["values"][pane][record.id.0.to_string()].clone()
}

#[test]
fn every_object_names_the_node_it_projects() {
    let tree = tree();
    let objects = tree.read(&node("chart/objects")).expect("the objects node");
    let object = &objects.as_array().expect("objects")[0];
    assert_eq!(object["kind"], "horizontal");
    assert_eq!(
        tree.describe(&node("chart/objects")).as_deref(),
        Some("1 annotations"),
    );

    let projected = object["node"].as_str().expect("the node it projects");
    assert_eq!(
        tree.read(projected).expect("the projected node")["id"],
        object["id"],
        "what an object names is readable"
    );
    assert_eq!(
        tree.describe(projected).as_deref(),
        Some("horizontal · the 63 shelf"),
    );
}

#[test]
fn several_panes_answer_under_their_own_ids() {
    let record = record();
    let mut second = record.panes[0].clone();
    second.pane_id = 4;
    second.symbol = Some(crate::it("equity:NVDA"));
    let tree = tree().with_chart(chart(second, &record));

    assert_eq!(tree.chart_path(4, "view"), node("chart/4/view"));
    assert!(
        tree.describe(&node("chart/view")).is_none(),
        "the short form is a single chart pane's alone"
    );
    assert_eq!(
        tree.describe(&node("chart/4/view"))
            .as_deref()
            .map(|line| line.starts_with("NVDA")),
        Some(true),
    );
    let root = tree.read(&node("")).expect("the root node");
    assert!(root["chart"].is_null(), "several panes list themselves");
    assert_eq!(root["charts"]["4"]["view"]["symbol"], "equity:NVDA");
}

/// The window as data: `layout` carries one object per pane — the record's own
/// `PaneRecord`s, so a client reads the whole shape without a frame.
#[test]
fn the_layout_node_carries_one_object_per_pane() {
    let record = record();
    let mut second = record.panes[0].clone();
    second.pane_id = 4;
    second.symbol = Some(crate::it("equity:NVDA"));
    second.timeframe = Some(Timeframe::Daily);
    let tree = tree().with_chart(chart(second, &record));

    let layout = tree.read(&node("layout")).expect("the layout node");
    let panes = layout["panes"].as_array().expect("a list of panes").clone();
    assert_eq!(panes.len(), 2, "{layout}");
    for pane in &panes {
        assert!(pane["paneId"].is_u64(), "{pane}");
        assert_eq!(pane["kind"], "chart", "{pane}");
        assert!(pane["symbol"].is_string(), "{pane}");
        assert!(pane["timeframe"].is_string(), "{pane}");
        assert!(pane["indicators"].is_array(), "{pane}");
    }
    assert_eq!(panes[1]["paneId"], 4, "{layout}");
    assert_eq!(panes[1]["symbol"], "equity:NVDA", "{layout}");
    // The wire's one spelling, which `add_pane` and `/ws/market` take.
    assert_eq!(panes[1]["timeframe"], "D", "{layout}");
    assert_eq!(
        panes[0]["indicators"].as_array().map(Vec::len),
        Some(2),
        "{layout}"
    );
}

/// A pane's link group rides its layout object, on every kind: a linked
/// chart and a linked watchlist name theirs, an unlinked pane has none.
#[test]
fn the_layout_names_each_panes_link_group() {
    let mut tree = tree();
    let chart = tree.charts[0].pane.pane_id;
    tree.record
        .panes
        .push(PaneRecord::of_kind(30, PaneKindRecord::Watchlist));
    tree.record
        .panes
        .push(PaneRecord::of_kind(31, PaneKindRecord::Ladder));
    for (pane, link) in [
        (chart, taji_pane_layout::Link::Leaf),
        (30, taji_pane_layout::Link::Rhomb),
    ] {
        tree.record.pane_views.entry(pane).or_default().link = Some(link);
    }

    let layout = tree.read(&node("layout")).expect("the layout node");
    let link = |id: u32| {
        let panes = layout["panes"].as_array().expect("a list of panes");
        let pane = panes.iter().find(|p| p["paneId"] == id).expect("the pane");
        pane.get("link").cloned()
    };
    assert_eq!(link(chart), Some(json!("leaf")), "{layout}");
    assert_eq!(link(30), Some(json!("rhomb")), "{layout}");
    assert_eq!(link(31), None, "{layout}");
}

#[test]
fn an_unknown_path_is_no_node() {
    let tree = tree();
    for path in [
        "chart/heatmap",
        "chart/indicators/01994f5c-8f00-7000-8000-000000000000",
        "chart/objects/nope",
        "trading/taji_sim/draft",
        "chart/4/view",
    ] {
        assert!(tree.describe(&node(path)).is_none(), "describe {path}");
        assert!(tree.read(&node(path)).is_none(), "read {path}");
    }
    assert!(tree.read("desk/nope").is_none());
    assert!(tree.read("chart/view").is_none());
}

/// A frozen pane's `window` is the span its load reads, before the load lands;
/// a live pane has none.
#[test]
fn a_frozen_views_window_is_its_load_span() {
    let mut tree = tree();
    assert_eq!(
        tree.read(&node("chart/view")).expect("the view node")["window"],
        Value::Null
    );
    let window = taji_types::HistoricalWindow {
        start_utc: 0,
        end_utc: 1,
    };
    tree.charts[0].pane.window = Some(window);
    tree.charts[0].bars = Arc::default();
    let tf = tree.charts[0].pane.timeframe.expect("a timeframe");
    let (from, to) = crate::frozen::load_span(window, tf);
    assert_eq!(
        tree.read(&node("chart/view")).expect("the view node")["window"],
        json!({ "from": from, "to": to })
    );
}

#[test]
fn the_view_says_what_the_symbol_is_and_moves_by() {
    let mut tree = tree();
    let bars = tree.read(&node("chart/view")).expect("the view node");
    let aapl = taji_brokerage::Instrument::of_symbol("AAPL").expect("an equity");
    assert_eq!(
        bars["instrument"],
        json!({
            "item": "equity:RKLB", "class": "equity", "price_format": "decimal",
            "trades_as": {"Equity": {"symbol": "RKLB"}},
            "facts": taji_brokerage::facts::Facts::table(&aapl),
        })
    );
    assert_eq!(bars["instrument"]["facts"]["multiplier"], "1");
    assert!(
        bars.get("class").is_none() && bars.get("facts").is_none(),
        "{bars}"
    );
    tree.charts[0].pane.symbol = None;
    assert_eq!(
        tree.read(&node("chart/view")).expect("the view node")["instrument"],
        Value::Null
    );
    let null = Value::Null;
    for (symbol, class, tick, multiplier, format, trades) in [
        (
            "future:NQZ26",
            "future",
            json!("0.25"),
            json!("20"),
            "decimal",
            true,
        ),
        (
            "future:6EZ26",
            "future",
            json!("0.00005"),
            json!("125000"),
            "decimal",
            true,
        ),
        (
            "future:ZNZ26",
            "future",
            json!("0.015625"),
            json!("1000"),
            "32nds",
            true,
        ),
        (
            "continuous:ES.c.0",
            "future",
            json!("0.25"),
            json!("50"),
            "decimal",
            false,
        ),
        (
            "continuous:@ES",
            "future",
            json!("0.25"),
            json!("50"),
            "decimal",
            false,
        ),
        (
            "continuous:ES1!",
            "future",
            json!("0.25"),
            json!("50"),
            "decimal",
            false,
        ),
        (
            "future:XYZZ26",
            "future",
            null.clone(),
            null.clone(),
            "decimal",
            true,
        ),
        (
            "option:AAPL260925C00120000",
            "option",
            null.clone(),
            json!("100"),
            "decimal",
            true,
        ),
        (
            "crypto:DOGE/USD",
            "crypto",
            null.clone(),
            json!("1"),
            "decimal",
            true,
        ),
        (
            "index:$SPX",
            "index",
            null.clone(),
            null.clone(),
            "decimal",
            false,
        ),
        (
            "future_option:NQZ26 C30750",
            "future_option",
            null.clone(),
            null.clone(),
            "decimal",
            false,
        ),
    ] {
        tree.charts[0].pane.symbol = Some(crate::it(symbol));
        let spec = &tree.read(&node("chart/view")).expect("the view node")["instrument"];
        let one = spec["facts"]["ticks"]
            .as_array()
            .filter(|ticks| ticks.len() == 1)
            .map_or(&null, |ticks| &ticks[0]["increment"]);
        assert_eq!(
            (&spec["class"], one, &spec["facts"]["multiplier"]),
            (&json!(class), &tick, &multiplier),
            "{symbol}"
        );
        assert_eq!(spec["price_format"], format, "{symbol}");
        let itself = match crate::it(symbol) {
            Subject::Instrument(instrument) if trades => json!(instrument),
            _ => Value::Null,
        };
        assert_eq!(spec["trades_as"], itself, "{symbol}");
    }
    for (option, underlying) in [
        ("option:AAPL260925C00120000", "equity:AAPL"),
        ("option:SPXW261016C05800000", "index:$SPX"),
    ] {
        tree.charts[0].pane.symbol = Some(crate::it(option));
        let spec = &tree.read(&node("chart/view")).expect("the view node")["instrument"];
        assert_eq!(
            (&spec["item"], &spec["underlying"]),
            (&json!(option), &json!(underlying))
        );
    }
    tree.charts[0].pane.symbol = Some(crate::it("crypto:DOGE/USD"));
    let crypto = &tree.read(&node("chart/view")).expect("the view node")["instrument"];
    assert_eq!(
        (&crypto["facts"]["qty_step"], &crypto["facts"]["min_qty"]),
        (&Value::Null, &Value::Null)
    );
}

/// A continuous future's chart names the instrument its orders trade as:
/// absent while the kernel reads it, the read contract once landed, `null`
/// beside the refusal's words where it trades as none. A dated contract
/// trades as itself, unread.
#[test]
fn a_rolls_view_trades_as_its_read_contract() {
    let nqz26 = taji_brokerage::Instrument::Future {
        root: "NQ".into(),
        year: 2026,
        month: 12,
    };
    let view = |symbol: &str, held: Option<Result<taji_brokerage::Instrument, String>>| {
        let mut tree = tree();
        tree.charts[0].pane.symbol = Some(crate::it(symbol));
        let tree = tree.with_trades_as(|_| held.clone());
        let spec = tree.read(&node("chart/view")).expect("the view node")["instrument"].clone();
        (
            spec.get("trades_as").cloned(),
            spec.get("trades_as_why").cloned(),
        )
    };
    assert_eq!(view("continuous:@NQ", None), (None, None), "being read");
    assert_eq!(
        view("continuous:NQ1!", Some(Ok(nqz26.clone()))),
        (Some(json!(nqz26)), None)
    );
    let why = "only the front contract trades; pick a dated contract";
    assert_eq!(
        view("continuous:NQ2!", Some(Err(why.into()))),
        (Some(Value::Null), Some(json!(why)))
    );
    assert_eq!(view("future:NQZ26", None), (Some(json!(nqz26)), None));
}

/// A future option's chart trades as nothing: it is ordered from its chain.
#[test]
fn a_future_options_chart_trades_as_nothing() {
    let mut tree = tree();
    tree.charts[0].pane.symbol = Some(crate::it("future_option:NQZ26 C30750"));
    let spec = tree.read(&node("chart/view")).expect("the view node")["instrument"].clone();
    assert_eq!(spec["class"], "future_option");
    assert_eq!(spec["trades_as"], Value::Null);
    assert!(spec["trades_as_why"].is_string(), "{spec}");
}

/// The sim arm, booted headless over a temp state dir — the same root
/// a model test walks. The directory is returned because
/// dropping it takes the journal with it.
pub(crate) async fn sim_model() -> (tempfile::TempDir, TradingModel) {
    let (dir, _root, model) = sim_root().await;
    (dir, model)
}

/// A sim model bound under another handle: a second row beside [`sim_model`]'s.
pub(crate) async fn sim_model_as(account: &str) -> (tempfile::TempDir, TradingModel) {
    let (dir, _root, model) = sim_root_as(account).await;
    (dir, model)
}

/// The trading subtree is the model's, seated on the root — the node adds
/// only the ticket, which the App composes.
#[tokio::test]
async fn the_trading_nodes_are_the_models_own() {
    let (_dir, model) = sim_model().await;
    let trading = TradingNode::live(vec![model.clone()], std::collections::BTreeMap::new());

    let account = format!("trading/{ACCOUNT}");
    assert_eq!(trading.describe(&account), model.describe(&account));
    assert_eq!(trading.read(&format!("{account}/draft")), Some(Value::Null));
    assert!(
        trading.read("trading/OTHER/draft").is_none(),
        "another account is not this node"
    );

    // The ticket rides the model's snapshot so a recording carries it,
    // `{"staged": false}` while nothing is staged.
    let mut whole = model.snapshot();
    whole["ticket"] = json!({ "staged": false });
    assert_eq!(trading.value(), json!({ ACCOUNT: whole }));
    assert_eq!(
        trading.read(&format!("{account}/ticket")),
        Some(json!({ "staged": false }))
    );
    assert_eq!(
        trading.describe(&format!("{account}/ticket")).as_deref(),
        Some("no ticket")
    );
    let face = json!({"header": "RKLB · BUY · LIMIT 12.50", "can_send": true, "staged": true});
    let trading = TradingNode::live(
        vec![model],
        std::collections::BTreeMap::from([(ACCOUNT.to_string(), face.clone())]),
    );
    assert_eq!(trading.value()[ACCOUNT]["ticket"], face);
    assert_eq!(trading.read(&format!("{account}/ticket")), Some(face));
    assert_eq!(
        trading.describe(&format!("{account}/ticket")).as_deref(),
        Some("the ticket: RKLB · BUY · LIMIT 12.50")
    );
}

/// `undo` answers what the App seated: `false` both ways on a tree it did not.
#[test]
fn undo_reads_what_the_app_seats() {
    let (stack, _) = stack_with_pane("equity:SPY");
    let desk = stack.active().unwrap();
    let path = format!("desk/{}/undo", desk.id);
    assert_eq!(
        Tree::from_desk(desk).read(&path),
        Some(serde_json::json!({ "undo": false, "redo": false }))
    );
    assert_eq!(
        Tree::from_desk(desk).with_undo((true, false)).read(&path),
        Some(serde_json::json!({ "undo": true, "redo": false }))
    );
}

/// The price axis's picks read off the Desk and come back from its directory
/// on a relaunch.
#[test]
fn axis_picks_survive_a_relaunch() {
    let (mut stack, pane_id) = stack_with_pane("equity:SPY");
    let view = stack
        .active_mut()
        .unwrap()
        .pane_views
        .entry(pane_id)
        .or_default();
    view.scale = taji_pane_layout::Scale::Indexed;
    view.invert = true;
    view.ratio = Some(0.5);
    view.axis = taji_pane_layout::Axis::Left;
    view.adjust_dividends = true;
    let node = Tree::from_desk(stack.active().unwrap()).chart_path(pane_id, "view");
    let read = Tree::from_desk(stack.active().unwrap())
        .read(&node)
        .unwrap();
    assert_eq!(
        (
            &read["scale"],
            &read["invert"],
            &read["ratio"],
            &read["axis"],
            &read["adjust_dividends"]
        ),
        (
            &serde_json::json!("indexed"),
            &serde_json::json!(true),
            &serde_json::json!(0.5),
            &serde_json::json!("left"),
            &serde_json::json!(true)
        )
    );

    let home = tempfile::tempdir().expect("a desks dir");
    crate::desks_dir::create(home.path(), stack.active().unwrap()).expect("its dir");
    let relaunched = crate::desks_dir::load(home.path());
    assert_eq!(
        relaunched[0].2.pane_views[&pane_id],
        stack.active().unwrap().pane_views[&pane_id]
    );
}

/// `view.session` is an intraday stock's hours: its own class's until picked,
/// the pick after, null where the bars take none, and the pane's subscription
/// carries it; the pick comes back from the Desk's directory on a relaunch.
#[test]
fn session_is_an_intraday_stocks_pick_and_the_panes_bars_carry_it() {
    use taji_brokerage::EquitySession::{Extended, Regular};
    let (mut stack, pane_id) = stack_with_pane("equity:SPY");
    let read = |stack: &taji_pane_layout::Desks| {
        let desk = stack.active().unwrap();
        Tree::from_desk(desk)
            .read(&Tree::from_desk(desk).chart_path(pane_id, "view"))
            .unwrap()["session"]
            .clone()
    };
    let key = |stack: &taji_pane_layout::Desks| {
        crate::data::SubscriptionKey::for_pane(
            &crate::it("equity:SPY"),
            taji_types::Timeframe::FiveMinute,
            stack.active().unwrap().pane_views.get(&pane_id),
        )
    };
    assert_eq!(
        (read(&stack), key(&stack).session),
        (serde_json::json!("regular"), Regular)
    );

    stack
        .active_mut()
        .unwrap()
        .pane_views
        .entry(pane_id)
        .or_default()
        .session = Some(Extended);
    assert_eq!(
        (read(&stack), key(&stack).session),
        (serde_json::json!("extended"), Extended)
    );

    let home = tempfile::tempdir().expect("a desks dir");
    crate::desks_dir::create(home.path(), stack.active().unwrap()).expect("its dir");
    assert_eq!(
        crate::desks_dir::load(home.path())[0].2.pane_views[&pane_id].session,
        Some(Extended)
    );

    let (mut crypto, pane_id) = stack_with_pane("crypto:BTC/USD");
    crypto
        .active_mut()
        .unwrap()
        .pane_views
        .entry(pane_id)
        .or_default()
        .session = Some(Extended);
    let desk = crypto.active().unwrap();
    let view = Tree::from_desk(desk)
        .read(&Tree::from_desk(desk).chart_path(pane_id, "view"))
        .unwrap();
    assert_eq!(view["session"], serde_json::Value::Null);
}

/// The chart settings read off the Desk whole, defaults filled, and come back
/// from its directory on a relaunch.
#[test]
fn chart_settings_survive_a_relaunch() {
    let (mut stack, pane_id) = stack_with_pane("equity:SPY");
    let view = stack
        .active_mut()
        .unwrap()
        .pane_views
        .entry(pane_id)
        .or_default();
    let patch = serde_json::json!({ "grid_v": false, "crosshair_color": "#ff0000", "nav_buttons": "always" });
    view.settings = view.settings.patched(patch.as_object().unwrap()).unwrap();
    let node = Tree::from_desk(stack.active().unwrap()).chart_path(pane_id, "view");
    let read = Tree::from_desk(stack.active().unwrap())
        .read(&node)
        .unwrap();
    let settings = &read["settings"];
    assert_eq!(
        (
            &settings["grid_v"],
            &settings["crosshair_color"],
            &settings["nav_buttons"],
            &settings["grid_h"]
        ),
        (
            &serde_json::json!(false),
            &serde_json::json!("#ff0000"),
            &serde_json::json!("always"),
            &serde_json::json!(true)
        )
    );

    let home = tempfile::tempdir().expect("a desks dir");
    crate::desks_dir::create(home.path(), stack.active().unwrap()).expect("its dir");
    let relaunched = crate::desks_dir::load(home.path());
    assert_eq!(
        relaunched[0].2.pane_views[&pane_id].settings,
        stack.active().unwrap().pane_views[&pane_id].settings
    );
}

/// `view.panes` reads back as `set_view` took it, and the stack and the
/// layout's time and date-range sync come back from its directory on a
/// relaunch.
#[test]
fn panes_survive_a_relaunch() {
    let (mut stack, pane_id) = stack_with_pane("equity:SPY");
    let posted = serde_json::json!([
        {"main": true, "indicators": ["vol"], "share": 2.0, "collapsed": false, "maximized": false, "log": false},
        {"main": false, "indicators": ["rsi"], "share": 0.75, "collapsed": true, "maximized": false, "log": true},
    ]);
    let desk = stack.active_mut().unwrap();
    desk.pane_views.entry(pane_id).or_default().panes =
        serde_json::from_value(posted.clone()).expect("the posted stack");
    desk.sync.time = true;
    desk.sync.date_range = true;
    let view = Tree::from_desk(stack.active().unwrap()).chart_path(pane_id, "view");
    assert_eq!(
        Tree::from_desk(stack.active().unwrap())
            .read(&view)
            .unwrap()["panes"],
        posted
    );

    let home = tempfile::tempdir().expect("a desks dir");
    crate::desks_dir::create(home.path(), stack.active().unwrap()).expect("its dir");
    let relaunched = crate::desks_dir::load(home.path());
    let desk = &relaunched[0].2;
    assert_eq!(
        serde_json::to_value(&desk.pane_views[&pane_id].panes).unwrap(),
        posted
    );
    assert!(desk.sync.time && desk.sync.date_range);
}

/// The fixture's EMA as a live binding.
fn ema_binding(record: &IndicatorRecord) -> taji_indicators_host::IndicatorBinding {
    taji_indicators_host::IndicatorBinding {
        def: taji_indicators::defs::resolve(&record.snapshot.definition),
        ..taji_indicators_host::IndicatorBinding::new(
            record.id,
            taji_chart_objects::source::ChartObjectSource {
                owner: taji_chart_objects::source::ObjectOwner::Builtin,
                desk_id: desk_id(),
                model: None,
                turn_id: None,
            },
            record.snapshot.definition.clone(),
            record.snapshot.params.clone(),
        )
    }
}

/// The bars are generated, never a recording: a recorded price carries
/// sub-cent ticks and an odd share count, a generated one a cent and a hundred.
#[test]
fn the_bar_fixture_is_generated_not_recorded() {
    let on = |x: f64, step: f64| ((x / step).round() * step - x).abs() < 1e-9;
    let bars = bars();
    assert_eq!(bars.len(), 78);
    for b in &bars {
        let at = b.time;
        for price in [b.open, b.high, b.low, b.close] {
            assert!(on(price, 0.01), "{at}: {price} is not on a cent");
        }
        assert!(on(b.volume, 100.0), "{at}: {} is not round lots", b.volume);
        assert!(b.high >= b.open.max(b.close), "{at}: high under the body");
        assert!(b.low <= b.open.min(b.close), "{at}: low over the body");
    }
}

/// The fixture's bars as the engine holds them.
fn ohlcv() -> Vec<taji_types::OHLCV> {
    bars()
        .into_iter()
        .map(|b| taji_types::OHLCV {
            time: b.time,
            open: d(b.open),
            high: d(b.high),
            low: d(b.low),
            close: d(b.close),
            volume: d(b.volume),
            vwap: None,
            ..taji_types::OHLCV::default()
        })
        .collect()
}

/// A live pane's streamed EMA is the kernel store's, which the pane no longer
/// computes: the tree reads its series off the store and describes exactly
/// what the batch drew.
#[test]
fn a_streamed_binding_reads_its_series_off_the_store() {
    let record = record().panes[0].indicators[0].clone();
    let (mut stack, pane_id) = stack_with_pane("equity:RKLB");
    let pane = stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("the fixture stack is a Grid")
        .chart_pane_mut(pane_id)
        .expect("the pane just inserted");
    pane.engine_mut(taji_chart::DirtyReasons::DATA)
        .set_data(ohlcv());
    pane.engine_mut(taji_chart::DirtyReasons::CHART_OBJECTS)
        .chart_objects_mut()
        .add(Box::new(ema_binding(&record)))
        .expect("the binding seats");

    let desk = stack.active().unwrap();
    let chart_pane = desk
        .layout
        .as_grid()
        .expect("the fixture stack is a Grid")
        .chart_pane(pane_id)
        .expect("the pane just inserted");
    let mut store = crate::indicators::Store::new(taji_indicators_host::IndicatorHost::of(
        taji_indicators::defs::DEFS,
    ));
    store.pass(
        &[crate::indicators::Pane {
            id: pane_id,
            series: crate::data::SubscriptionKey::new(
                crate::it("equity:RKLB"),
                Timeframe::FiveMinute,
            ),
            engine: &chart_pane.engine_ref(),
            live: true,
        }],
        &[],
        std::time::Instant::now(),
    );
    let path = |tree: &Tree| tree.chart_path(pane_id, &format!("indicators/{}", record.id.0));
    let bare = Tree::from_desk(desk);
    assert_eq!(
        bare.describe(&path(&bare)).as_deref(),
        Some("A  EMA(20) · overlay · 0 pts · last —"),
    );
    let live = Tree::from_desk(desk).with_indicators(&store);
    assert_eq!(
        live.describe(&path(&live)).as_deref(),
        Some("A  EMA(20) · overlay · 59 pts · last 49.51"),
    );
    assert_eq!(
        pinned_series(&live, &record),
        pinned_series(&tree(), &record),
    );
    assert_eq!(
        live.read(&path(&live)).expect("the indicator node")["series"],
        json!(["ema", "ma", "bb_upper", "bb_lower"]),
    );
    // A second build over the same store shares the first one's handles.
    let again = Tree::from_desk(desk).with_indicators(&store);
    let handle = |tree: &Tree| tree.charts[0].indicators[0].1.clone();
    assert!(std::sync::Arc::ptr_eq(&handle(&live), &handle(&again)));
    assert_eq!(again.cost().indicator_points, live.cost().indicator_points);
    assert_eq!(again.cost().indicator_points_copied, 0);
    assert_eq!(
        live.cost().indicator_points_copied,
        live.cost().indicator_points
    );
}

/// A bound column's series is the kernel store's too: the Bound here carries no
/// rows, so a bare tree reads none and every point is the store's.
#[test]
fn a_column_reads_its_series_off_the_store() {
    let bars = ohlcv();
    let (mut stack, pane_id) = stack_with_pane("equity:RKLB");
    let pane = stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("the fixture stack is a Grid")
        .chart_pane_mut(pane_id)
        .expect("the pane just inserted");
    pane.engine_mut(taji_chart::DirtyReasons::DATA)
        .set_data(bars.clone());

    let record = taji_pane_layout::SeriesRecord {
        id: ObjectId::new(),
        pane_id,
        dataset: "series:vix".into(),
        column: "high".into(),
    };
    let released: std::sync::Arc<[(i64, f64)]> = vec![(bars[0].time, 7.5)].into();
    let bound = vec![(
        record.clone(),
        crate::series::Bound {
            dataset_id: "series:vix@1".into(),
            available: None,
            arrived: Vec::new(),
            table: taji_trading::hub::store::Table {
                columns: vec!["high".into()],
                rows: Vec::new(),
            },
            column: 0,
            released: released.clone(),
            stepped: crate::series::Stepped::default(),
        },
    )];
    let desk = stack.active().unwrap();
    let chart_pane = desk
        .layout
        .as_grid()
        .expect("the fixture stack is a Grid")
        .chart_pane(pane_id)
        .expect("the pane just inserted");
    let mut store = crate::indicators::Store::new(taji_indicators_host::IndicatorHost::of(
        taji_indicators::defs::DEFS,
    ));
    store.pass(
        &[crate::indicators::Pane {
            id: pane_id,
            series: crate::data::SubscriptionKey::new(
                crate::it("equity:RKLB"),
                Timeframe::FiveMinute,
            ),
            engine: &chart_pane.engine_ref(),
            live: true,
        }],
        &[crate::indicators::Column {
            pane: pane_id,
            id: record.id,
            dataset: record.dataset.clone(),
            dataset_id: "series:vix@1".into(),
            name: series_name(&record),
            column: record.column.clone(),
            released,
        }],
        std::time::Instant::now(),
    );

    let path = |tree: &Tree| tree.chart_path(pane_id, &format!("indicators/{}", record.id.0));
    let bare = Tree::from_desk(desk).with_series(&bound);
    assert_eq!(
        bare.describe(&path(&bare)).as_deref(),
        Some(r#"A  custom("high", "series:vix") · overlay · 0 pts · last —"#),
    );
    // A second build over the same pane's bars shares the first one's step.
    let twice = Tree::from_desk(desk).with_series(&bound);
    let stepped = |tree: &Tree| {
        tree.charts[0]
            .indicators
            .last()
            .expect("the column")
            .1
            .clone()
    };
    assert!(std::sync::Arc::ptr_eq(&stepped(&bare), &stepped(&twice)));
    let live = Tree::from_desk(desk)
        .with_series(&bound)
        .with_indicators(&store);
    assert_eq!(
        live.describe(&path(&live)).as_deref(),
        Some(r#"A  custom("high", "series:vix") · overlay · 78 pts · last 7.50"#),
    );
    assert_eq!(
        live.read(&path(&live)).expect("the series node")["series"],
        json!(["vix.high"]),
    );
    let bound_at = format!("desk/{}/series", live.desk_id);
    let rows = live.read(&bound_at).expect("the Desk's series");
    assert_eq!(rows[0]["dataset_id"], "series:vix@1");
    crate::wire::answers::conforms(
        "GET",
        &format!("/read/{bound_at}"),
        "",
        200,
        "application/json",
        &rows.to_string(),
    )
    .unwrap_or_else(|fault| panic!("{fault}"));
}

// ── the snapshot on disk ────────────────────────────────────────────────

/// A directory the tree was written to, and the tree read back out of it.
fn written() -> (tempfile::TempDir, Tree) {
    let dir = tempfile::tempdir().expect("a temp snapshot dir");
    tree().write(dir.path(), None).expect("the tree writes");
    let (loaded, _) = Tree::load(dir.path()).expect("the snapshot loads");
    (dir, loaded)
}

#[test]
fn a_written_tree_loads_back_as_the_tree_that_was_written() {
    let (dir, loaded) = written();
    // TEXT, not parsed values: the point of the roundtrip is that every pinned
    // f64 survives a reparse (serde_json's `float_roundtrip`).
    assert_eq!(
        serde_json::to_string_pretty(&loaded.snapshot()).expect("printable") + "\n",
        std::fs::read_to_string(dir.path().join("tree.json")).expect("tree.json"),
        "the loaded tree is not the tree that was written"
    );

    let id = record().panes[0].indicators[0].id.0.to_string();
    let path = node(&format!("chart/indicators/{id}"));
    assert_eq!(
        pinned_series(&loaded, &record().panes[0].indicators[0]),
        pinned_series(&tree(), &record().panes[0].indicators[0]),
        "the values are read off tree.json, not recomputed"
    );
    assert_eq!(
        loaded.describe(&path).as_deref(),
        Some("A  EMA(20) · overlay · 59 pts · last 49.51"),
    );
}

/// A loaded snapshot shares nothing: its cost counts every bar and point it
/// read as copied, as a fresh `from_desk` does.
#[test]
fn a_loaded_snapshot_counts_every_bar_and_point_copied() {
    let (_dir, loaded) = written();
    let cost = loaded.cost();
    assert!(cost.indicator_points > 0, "the fixture draws an indicator");
    assert_eq!(
        (cost.bars_copied, cost.indicator_points_copied),
        (cost.bars, cost.indicator_points)
    );
}

/// Several panes write a `bars/<pane_id>.json` each and read back under their
/// own ids — the `charts` form of the root node survives a roundtrip too.
#[test]
fn several_panes_roundtrip_under_their_own_ids() {
    let record = record();
    let mut second = record.panes[0].clone();
    second.pane_id = 4;
    second.symbol = Some(crate::it("equity:NVDA"));
    let tree = tree().with_chart(chart(second, &record));

    let dir = tempfile::tempdir().expect("a temp snapshot dir");
    tree.write(dir.path(), None)
        .expect("the two-pane tree writes");
    let (loaded, _) = Tree::load(dir.path()).expect("the snapshot loads");

    assert_eq!(
        serde_json::to_string_pretty(&loaded.snapshot()).expect("printable") + "\n",
        std::fs::read_to_string(dir.path().join("tree.json")).expect("tree.json"),
    );
    assert_eq!(
        loaded.snapshot()["charts"]["4"]["view"]["symbol"],
        "equity:NVDA"
    );
    assert!(dir.path().join("bars/1.json").exists());
    assert!(dir.path().join("bars/4.json").exists());
}

/// Two recorded panes on one pair, ADJ off and on, are two subscriptions:
/// the recording keeps both.
#[test]
fn a_recording_keeps_each_subscription_on_one_pair() {
    let record = record();
    let mut adjusted = chart(record.panes[0].clone(), &record);
    adjusted.pane.pane_id = 4;
    adjusted.bars = adjusted.bars[..3].into();
    let mut tree = tree().with_chart(adjusted);
    tree.record
        .pane_views
        .entry(4)
        .or_default()
        .adjust_dividends = true;
    let dir = tempfile::tempdir().expect("a temp snapshot dir");
    tree.write(dir.path(), None)
        .expect("the two-pane tree writes");

    let recorded = super::snapshot::recorded_bars(dir.path());
    let key = crate::data::SubscriptionKey::new(crate::it("equity:RKLB"), Timeframe::FiveMinute);
    let lens =
        [false, true].map(|dividends| recorded.get(&key.clone().adj(dividends)).map(Vec::len));
    assert_eq!(lens, [Some(bars().len()), Some(3)], "{:?}", recorded.keys());
}

#[test]
fn a_directory_with_no_tree_json_is_no_snapshot() {
    let dir = tempfile::tempdir().expect("a temp dir");
    assert!(Tree::load(dir.path()).is_err());
}

/// A recording's bars read back into the tree as the tree that wrote them.
#[test]
fn a_snapshot_reads_back_the_bars_it_recorded() {
    let tree = tree();
    let dir = tempfile::tempdir().expect("a temp snapshot dir");
    tree.write(dir.path(), None).expect("the tree writes");
    let (loaded, _) = Tree::load(dir.path()).expect("the snapshot loads");
    assert_eq!(loaded.charts[0].bars.len(), tree.charts[0].bars.len());
    assert_eq!(loaded.charts[0].bars, tree.charts[0].bars);
}

/// The `TAJI_SNAPSHOT` boot, headless: the same call `kernel.rs` makes, over a
/// directory this test wrote. The booted Desk holds the snapshot's bars —
/// same rows, same sha — with no pipeline, no vendor and no arm behind it.
#[test]
fn a_snapshot_boots_a_desk_holding_its_own_bars() {
    let (dir, loaded) = written();
    let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);

    let (stack, booted, trading) =
        super::boot_from_snapshot(dir.path(), &host, 800.0, 600.0).expect("the snapshot boots");

    let live = Tree::from_desk(stack.active().unwrap());
    assert_eq!(
        bars_sha(&live.charts[0].bars),
        bars_sha(&loaded.charts[0].bars),
        "the booted pane holds the bars the snapshot pinned"
    );
    assert_eq!(
        booted.snapshot(),
        loaded.snapshot(),
        "the tree the boot answers with is the loaded one"
    );
    assert!(
        trading.is_none(),
        "a snapshot with no trading.json seats no trading node"
    );
}

// ── every drawn object names a node ─────────────────────────────────────

/// A bare human draft on AMD, priced below spot so it rests —
/// the draft the trading model tests use.
fn draft(price: i64) -> taji_trading::Draft {
    taji_trading::Draft::human(
        "equity:AMD".parse().unwrap(),
        rust_decimal::Decimal::new(price, 2),
        rust_decimal::Decimal::new(21310, 2),
        taji_brokerage::intent::Side::Buy,
    )
}

/// The app's trading state over `model` — the production projection, with no
/// window and no bridge boot.
fn app_over(
    root: &std::sync::Arc<taji_trading::TradingRoot>,
    model: &TradingModel,
) -> crate::trading::TradingState {
    let mut app = crate::trading::TradingState::inert();
    app.bridge = Some(crate::trading::bridge::TradingBridge {
        models: vec![model.clone()],
        accounts: Vec::new(),
        unbound: std::collections::BTreeMap::new(),
        root: root.clone(),
        // Nothing was spawned: this bridge is the projection, not a boot.
        tasks: Vec::new(),
    });
    app.book = Some(ACCOUNT.to_string());
    app
}

fn drawn(app: &crate::trading::TradingState) -> &taji_chart_objects::geometry::ChartObjectState {
    app.objects.get("AMD").expect("AMD's objects")
}

/// One plan leg's move out at the venue draws that leg PENDING and no other,
/// though every tranche's stop sits at the same price.
#[tokio::test]
async fn a_leg_move_draws_its_own_tranche_pending() {
    let (_dir, root, model) = sim_root().await;
    model.mark(
        "AMD",
        rust_decimal::Decimal::new(21310, 2),
        taji_types::clock::now(),
    );
    model.stage(draft(20400)).expect("the draft seats");
    model
        .open_plan(
            &"equity:AMD".parse().unwrap(),
            &taji_trading::ladder(
                rust_decimal::Decimal::new(20000, 2),
                &[
                    rust_decimal::Decimal::new(21000, 2),
                    rust_decimal::Decimal::new(21500, 2),
                ],
                true,
            ),
            false,
        )
        .expect("a plan over the staged entry");
    model
        .arm_plan("AMD", false, false)
        .await
        .expect("the entry slices place");
    let stops: Vec<_> = model
        .plan_legs("AMD")
        .into_iter()
        .filter(|leg| leg.leg == taji_brokerage::order::Leg::Stop)
        .collect();
    assert_eq!(stops.len(), 3, "{stops:?}");
    assert!(stops.iter().all(|leg| leg.price == stops[0].price));
    model.seed_pending_leg(taji_trading::PendingLeg {
        symbol: "AMD".to_string(),
        intent_id: taji_types::ids::mint("intent"),
        tranche: stops[0].tranche.clone(),
        leg: taji_brokerage::order::Leg::Stop,
        from: stops[0].price,
        to: rust_decimal::Decimal::new(20100, 2),
    });

    let mut app = app_over(&root, &model);
    app.rebuild("AMD", desk_id(), Some(213.10));
    let pending: Vec<String> = drawn(&app)
        .objects
        .values()
        .filter_map(|o| {
            o.as_any()
                .downcast_ref::<crate::trading::objects::PlanLegLine>()
        })
        .filter(|line| line.state == taji_trading::LineState::Pending)
        .map(|line| line.label.clone())
        .collect();
    assert_eq!(pending, [stops[0].label.clone()]);
}

/// Every drawn object whose node `trading` will not read — the invariant made
/// mechanical: **if a developer cannot `read` it, the UI may not draw it.** An
/// empty answer is the pass.
fn unread_objects(
    objects: &ChartObjectState,
    trading: Option<&TradingNode>,
) -> Vec<(ObjectId, String)> {
    named(objects)
        .into_iter()
        .filter(|(_, _, node)| trading.and_then(|t| t.read(node)).is_none())
        .map(|(id, _, node)| (id, node))
        .collect()
}

/// The invariant, mechanically: every object the trading projection draws names
/// a node, and every node it names reads. Checked over the whole loop — a
/// resting order, three armed entry slices, the plan's legs and its caption —
/// then over the fold that takes the plan away.
#[tokio::test]
async fn every_drawn_object_reads_back_as_a_node() {
    let _vendors = crate::wire::fixture::composed();
    let (_dir, root, model) = sim_root().await;
    model.mark(
        "AMD",
        rust_decimal::Decimal::new(21310, 2),
        taji_types::clock::now(),
    );
    model.stage(draft(20500)).expect("the draft seats");
    model.place(false).await.expect("the resting limit places");
    model.stage(draft(20400)).expect("the second draft seats");
    model
        .open_plan(
            &"equity:AMD".parse().unwrap(),
            &taji_trading::ladder(
                rust_decimal::Decimal::new(20000, 2),
                &[
                    rust_decimal::Decimal::new(21000, 2),
                    rust_decimal::Decimal::new(21500, 2),
                ],
                true,
            ),
            false,
        )
        .expect("a plan over the staged entry");
    model
        .arm_plan("AMD", false, false)
        .await
        .expect("the entry slices place");

    let mut app = app_over(&root, &model);
    app.rebuild("AMD", desk_id(), Some(213.10));
    let trading = TradingNode::live(vec![model.clone()], std::collections::BTreeMap::new());
    assert_eq!(
        unread_objects(drawn(&app), Some(&trading)),
        Vec::new(),
        "an object was drawn that the tree will not read"
    );
    assert!(
        super::named(drawn(&app)).len() >= 4,
        "the walk is not vacuous: {:?}",
        super::named(drawn(&app)),
    );

    // The same walk, positive: a node the tree has no answer for is REPORTED,
    // so an empty answer above means read, not skipped.
    let bogus = ObjectId::new();
    let nowhere = format!(
        "trading/{ACCOUNT}/orders/{}",
        taji_types::ids::mint("intent")
    );
    app.objects
        .get_mut("AMD")
        .expect("AMD's objects")
        .add(Box::new(crate::trading::objects::OrderLine {
            id: bogus,
            source: taji_chart_objects::source::ChartObjectSource {
                owner: taji_chart_objects::source::ObjectOwner::Builtin,
                desk_id: desk_id(),
                model: None,
                turn_id: None,
            },
            node: Some(nowhere.clone()),
            inert: false,
            intent_id: None,
            symbol: "AMD".to_string(),
            side: taji_brokerage::intent::Side::Buy,
            exec: taji_trading::Exec::Lmt,
            price: 205.0,
            qty: rust_decimal::Decimal::new(100, 0),
            state: taji_trading::LineState::Working,
            actor: None,
        }))
        .expect("the bogus line seats");
    assert_eq!(
        unread_objects(drawn(&app), Some(&trading)),
        vec![(bogus, nowhere)],
    );

    // The entry dies unfilled: the plan folds, and its lines go with it.
    let entries: Vec<uuid::Uuid> = model
        .symbol("AMD")
        .orders
        .into_iter()
        .filter(|o| o.price == rust_decimal::Decimal::new(20400, 2))
        .map(|o| o.intent_id)
        .collect();
    for id in entries {
        model.cancel(id).await.expect("the sim cancels");
    }
    assert!(
        model.plan("AMD").is_none(),
        "the plan folded with its entry"
    );
    app.rebuild("AMD", desk_id(), Some(213.10));
    assert_eq!(unread_objects(drawn(&app), Some(&trading)), Vec::new());

    // And the sixth noun: a market fill draws a position line, which names a
    // node of the account rather than of any order.
    model
        .place_at_market(
            &"equity:AMD".parse().unwrap(),
            taji_brokerage::intent::Side::Buy,
            rust_decimal::Decimal::new(100, 0),
            false,
        )
        .await
        .expect("the sim fills at market");
    app.rebuild("AMD", desk_id(), Some(213.10));
    assert!(
        super::named(drawn(&app))
            .iter()
            .any(|(_, kind, node)| *kind == "position"
                && node == &format!("trading/{ACCOUNT}/account/positions/AMD")),
        "no position line was drawn: {:?}",
        super::named(drawn(&app)),
    );
    assert_eq!(unread_objects(drawn(&app), Some(&trading)), Vec::new());
}

/// `chart/objects` lists the trading lines beside the annotations, each naming
/// the node it projects — one place to ask what is on the pane.
#[tokio::test]
async fn chart_objects_lists_the_trading_lines() {
    let _vendors = crate::wire::fixture::composed();
    let (_dir, root, model) = sim_root().await;
    model.mark(
        "AMD",
        rust_decimal::Decimal::new(21310, 2),
        taji_types::clock::now(),
    );
    model.stage(draft(20500)).expect("the draft seats");
    let resting = model.place(false).await.expect("the resting limit places");

    let mut app = app_over(&root, &model);
    app.rebuild("AMD", desk_id(), Some(213.10));

    // The fixture's pane is RKLB; this one's lines are AMD's, so the pane the
    // rows land on is a second chart bound to AMD.
    let record = record();
    let mut amd = record.panes[0].clone();
    amd.pane_id = 4;
    amd.symbol = Some(crate::it("equity:AMD"));
    let tree = tree()
        .with_chart(chart(amd, &record))
        .with_trading_objects(&app.objects);
    let trading = TradingNode::live(vec![model.clone()], std::collections::BTreeMap::new());

    let rows = tree
        .read(&node("chart/4/objects"))
        .expect("the objects node");
    let rows = rows.as_array().expect("rows");
    assert_eq!(rows.len(), 1, "one order line, no annotations on AMD");
    assert_eq!(rows[0]["kind"], "order");
    assert_eq!(
        rows[0]["node"],
        format!("trading/{ACCOUNT}/orders/{resting}"),
    );
    assert_eq!(
        trading
            .read(rows[0]["node"].as_str().expect("the node it projects"))
            .expect("the projected node")["intent_id"],
        resting.to_string(),
        "what a row names is readable"
    );
    assert_eq!(
        tree.describe(&node("chart/4/objects")).as_deref(),
        Some("0 annotations · 1 trading lines"),
    );
    assert_eq!(
        tree.describe(&node("chart/1/objects")).as_deref(),
        Some("1 annotations"),
        "the RKLB pane draws no line",
    );

    // And the rows survive a snapshot: `tree.json` is what the pane drew, so a
    // loaded tree lists the same lines without the objects that drew them.
    let dir = tempfile::tempdir().expect("a temp snapshot dir");
    tree.write(dir.path(), Some(&trading))
        .expect("the tree writes");
    let (loaded, recorded) = Tree::load(dir.path()).expect("the snapshot loads");
    assert_eq!(
        serde_json::to_string_pretty(&loaded.snapshot()).expect("printable") + "\n",
        std::fs::read_to_string(dir.path().join("tree.json")).expect("tree.json"),
        "a tree with trading lines is not the tree that was written"
    );
    assert_eq!(
        recorded,
        Some(trading.value()),
        "trading.json is the root's node"
    );

    // A report's copy says nothing of the order: a user may attach it to a public issue.
    let report = tempfile::tempdir().expect("a temp report dir");
    let files = crate::report::recorded(tree, report.path()).expect("the report's tree writes");
    assert!(files.contains(&"tree.json".to_string()), "{files:?}");
    for file in files {
        let text = std::fs::read_to_string(report.path().join(&file)).expect("a listed file");
        assert!(!text.contains("trading/"), "{file} names a trading node");
        assert!(
            !text.contains(&resting.to_string()),
            "{file} names the order"
        );
    }
    assert!(!report.path().join("trading.json").exists());
}

/// `view.visible_range` is a range a verb set: null after a load's fit, the range after `set_visible_range`, null
/// again after a reread, so a window opens on its default frame unless one was set.
#[test]
fn the_view_serves_only_a_range_a_verb_set() {
    let (mut stack, pane_id) = stack_with_pane("equity:RKLB");
    let load = |stack: &mut taji_pane_layout::Desks| {
        let grid = stack.active_mut().unwrap().layout.as_grid_mut().unwrap();
        let mut engine = grid
            .chart_pane_mut(pane_id)
            .unwrap()
            .engine_mut(taji_chart::DirtyReasons::DATA);
        engine.set_data(ohlcv());
        engine.zoom_to_latest_day();
    };
    let range = |stack: &taji_pane_layout::Desks| {
        let view = Tree::from_desk(stack.active().unwrap()).chart_path(pane_id, "view");
        Tree::from_desk(stack.active().unwrap())
            .read(&view)
            .unwrap()["visible_range"]
            .clone()
    };
    load(&mut stack);
    assert_eq!(range(&stack), Value::Null);
    let bars = ohlcv();
    {
        let grid = stack.active_mut().unwrap().layout.as_grid_mut().unwrap();
        let mut engine = grid
            .chart_pane_mut(pane_id)
            .unwrap()
            .engine_mut(taji_chart::DirtyReasons::VIEWPORT);
        engine
            .set_visible_time_window(bars[10].time, bars[20].time)
            .unwrap();
    }
    assert_eq!(
        range(&stack),
        json!({ "start_utc": bars[10].time, "end_utc": bars[20].time })
    );
    load(&mut stack);
    assert_eq!(range(&stack), Value::Null);
}

/// The layouts read lists each layout's own panes: a pane added to the second
/// layout is under the second and not the first.
#[test]
fn a_layout_lists_the_panes_it_holds() {
    use taji_pane_layout::{KindPane, PaneKindRecord, Position};
    let (mut stack, first) = stack_with_pane("equity:SPY");
    let desk = stack.active_mut().unwrap();
    let desk_id = desk.id;
    drop(desk.shelve());
    desk.open_layout(None);
    let second = stack.mint_pane_id();
    stack.active_mut().unwrap().install_single(
        second,
        Box::new(taji_chart::ChartPane::new(
            second,
            taji_chart::ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(crate::it("equity:QQQ"), Timeframe::FiveMinute),
        )),
    );
    let notes = stack
        .add_pane(
            &PaneKindRecord::Notes,
            Some(second),
            Position::Right,
            |id| {
                Box::new(KindPane {
                    id,
                    kind: PaneKindRecord::Notes,
                    props: serde_json::Value::Null,
                    unread: None,
                })
            },
        )
        .unwrap();
    let read = Tree::from_desk(stack.active().unwrap())
        .read(&format!("desk/{desk_id}/layouts"))
        .unwrap();
    assert_eq!(read[0]["panes"], json!([first]), "{read}");
    assert_eq!(read[1]["panes"], json!([second, notes]), "{read}");
}

/// A drawing reads at `drawings/<oid>` whichever symbol the active layout
/// shows, naming the layouts whose panes show its symbol; `chart/objects`
/// follows the active layout and loses it.
#[test]
fn a_drawing_reads_off_the_active_layout() {
    use taji_pane_layout::persist::{DeskLayoutRecord, LayoutSlot, ShelvedLayout};
    let mut tree = tree();
    let rklb = tree.charts[0].pane.clone();
    let oid = tree.record.annotations["equity:RKLB"][0].id.0.to_string();
    tree.record.layouts = vec![
        LayoutSlot {
            id: 1,
            name: "RKLB".into(),
            shelved: Some(ShelvedLayout {
                layout: DeskLayoutRecord::Empty,
                popup: None,
                panes: vec![rklb],
                agent_pane_provenance: std::collections::BTreeMap::new(),
                chart_pane_id: Some(1),
                pane_views: std::collections::BTreeMap::new(),
                sync: Default::default(),
                popup_rect: None,
            }),
        },
        LayoutSlot {
            id: 2,
            name: "SPY".into(),
            shelved: None,
        },
    ];
    tree.charts[0].pane.symbol = Some(crate::it("equity:SPY"));
    tree.charts[0].annotations.clear();
    tree.record.panes[0].symbol = Some(crate::it("equity:SPY"));
    assert_eq!(tree.read(&node(&format!("chart/objects/{oid}"))), None);
    let drawing = tree
        .read(&node(&format!("drawings/{oid}")))
        .expect("the drawing");
    crate::wire::answers::conforms(
        "GET",
        &format!("/read/desk/d/drawings/{oid}"),
        "",
        200,
        "application/json",
        &drawing.to_string(),
    )
    .unwrap_or_else(|fault| panic!("{fault}"));
    assert_eq!(drawing["symbol"], "equity:RKLB", "{drawing}");
    assert_eq!(drawing["annotation"]["id"], json!(oid), "{drawing}");
    assert_eq!(drawing["layouts"], json!([1]), "{drawing}");
    assert_eq!(
        tree.read(&node("layouts/01")).map(|row| row["id"].clone()),
        Some(json!(1))
    );
}

/// `bars` held at `interval` over `span`, as the hub holds them.
fn hold_bars(
    store: &Store,
    interval: taji_brokerage::Interval,
    bars: &[taji_types::OHLCV],
    span: (i64, i64),
) {
    use taji_trading::hub::store::{Fetch, Series};
    let series = Series {
        symbol: "AAPL".into(),
        class: taji_brokerage::InstrumentClass::Equity,
        interval,
        adjustment: taji_types::Adjustment::SplitSpinoff,
        provider: taji_alpaca::provider(),
        session: taji_brokerage::EquitySession::Regular,
    };
    let fetch = Fetch {
        at_utc: span.1,
        from: span.0,
        to: span.1,
        rows: bars.len(),
        cost_usd: Decimal::ZERO,
    };
    store
        .seed(&series, bars, span, false, fetch, None, None)
        .expect("the bars");
}

/// A frozen pane's `window` is not its rows' first bucket to its last plus one
/// step, which would re-read base rows the load never held. The `get` the window asks is the kernel's load in every field: a 5m
/// window starting mid-bucket, and a monthly one whose load ends in February
/// with March held.
#[test]
fn a_frozen_windows_get_is_its_loads_rows() {
    let _vendors = crate::wire::fixture::composed();
    let bar = |time: i64, i: i64| taji_types::OHLCV {
        time,
        open: d(100.0 + i as f64 * 0.25),
        high: d(101.0 + i as f64 * 0.25 + (i % 7) as f64),
        low: d(99.0 + i as f64 * 0.25 - (i % 5) as f64),
        close: d(100.5 + i as f64 * 0.25),
        volume: d(100.0 + i as f64),
        vwap: None,
        ..taji_types::OHLCV::default()
    };
    /// 2024-01-03 14:30 UTC.
    const JAN_3_2024_1430: i64 = 1_704_292_200;
    let cache = tempfile::tempdir().expect("a temp cache");
    let store = Store::new(cache.path().to_path_buf());
    let minutes: Vec<_> = (0..390).map(|i| bar(JAN_3_2024_1430 + i * 60, i)).collect();
    hold_bars(
        &store,
        taji_brokerage::Interval::OneMinute,
        &minutes,
        (JAN_3_2024_1430, JAN_3_2024_1430 + 390 * 60),
    );
    let fives = taji_trading::hub::aggregate_session(
        &minutes,
        taji_types::Timeframe::FiveMinute,
        "AAPL",
        taji_brokerage::InstrumentClass::Equity,
        taji_brokerage::EquitySession::Regular,
    );
    hold_bars(
        &store,
        taji_brokerage::Interval::FiveMinute,
        &fives,
        (JAN_3_2024_1430, JAN_3_2024_1430 + 390 * 60),
    );
    const JUN_1_2023: i64 = 1_685_577_600;
    let days: Vec<_> = (0..335).map(|i| bar(JUN_1_2023 + i * 86_400, i)).collect();
    hold_bars(
        &store,
        taji_brokerage::Interval::Daily,
        &days,
        (JUN_1_2023, JUN_1_2023 + 335 * 86_400),
    );
    // 2023-11-12 for 30 days: its load reads 2023-10-13 to 2024-02-10.
    const NOV_12_2023: i64 = 1_699_747_200;
    let start = JAN_3_2024_1430 + 123 * 60;
    for (tf, window) in [
        (
            taji_types::Timeframe::FiveMinute,
            taji_types::HistoricalWindow {
                start_utc: start,
                end_utc: start + 30 * 60,
            },
        ),
        (
            taji_types::Timeframe::Monthly,
            taji_types::HistoricalWindow {
                start_utc: NOV_12_2023,
                end_utc: NOV_12_2023 + 30 * 86_400,
            },
        ),
    ] {
        let mut tree = tree().with_data(store.clone(), None);
        let (from, to) = crate::frozen::load_span(window, tf);
        let loaded =
            crate::frozen::load(&store, &crate::it("equity:AAPL"), tf, from, to).expect("the load");
        let chart = &mut tree.charts[0];
        chart.pane.symbol = Some(crate::it("equity:AAPL"));
        chart.pane.timeframe = Some(tf);
        chart.pane.window = Some(window);
        chart.bars = loaded
            .iter()
            .map(|b| Bar {
                time: b.time,
                open: taji_types::px::to_f64(b.open),
                high: taji_types::px::to_f64(b.high),
                low: taji_types::px::to_f64(b.low),
                close: taji_types::px::to_f64(b.close),
                volume: taji_types::px::to_f64(b.volume),
            })
            .collect();
        let view = tree
            .read(&format!("desk/{}/chart/view", desk_id()))
            .expect("the view node");
        let span = &view["window"];
        let query = format!(
            "symbols=equity:AAPL&timeframe={tf}&from={}&to={}&adjustment=split-spinoff&store_only=1&limit=10000",
            span["from"], span["to"]
        );
        let answer = crate::wire::data::bars(&query, &Stored(store.clone()), 1_800_000_000)
            .unwrap_or_else(|refused| panic!("{tf}: {}", String::from_utf8_lossy(&refused.body)));
        let ohlcv = |b: &taji_types::OHLCV| (b.time, b.open, b.high, b.low, b.close, b.volume);
        assert_eq!(
            answer.parts[0]
                .rows
                .batch()
                .map(taji_brokerage::read::ohlcv)
                .unwrap_or_default()
                .iter()
                .map(ohlcv)
                .collect::<Vec<_>>(),
            loaded.iter().map(ohlcv).collect::<Vec<_>>(),
            "{tf}: {span}"
        );
    }
}

/// A plane over `store` alone, as the hub answers a `store_only` get.
struct Stored(Store);

#[async_trait::async_trait]
impl taji_trading::hub::HistoryPlane for Stored {
    async fn fetch(
        &self,
        ask: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        _paid: &store::Paid,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        taji_trading::hub::held_bars(&self.0, ask, policy, false)
    }

    async fn get(
        &self,
        g: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        now: i64,
    ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
    {
        taji_trading::hub::answer(self, &self.0, g, policy, now).await
    }
}

mod drawing_values {
    use serde_json::{Value, json};
    use taji_chart_objects::{Anchor, AnnotationPrimitive, DrawingTool, DrawingV1, ObjectId};
    use taji_indicators::drawings::{
        PROFILE_ROWS, REGRESSION_DEVIATION, VALUE_AREA, anchored_vwap, atr_box, regression,
        round_box, volume_profile,
    };
    use taji_pane_layout::{ChartStyle, PaneView};

    use super::*;

    const T0: i64 = 1_788_442_200;

    fn at(bar: i64) -> f64 {
        (T0 + 300 * bar) as f64
    }

    fn drawing(n: u128, tool: DrawingTool, bars: &[i64]) -> Annotation {
        let mut a = record().annotations["equity:RKLB"][0].clone();
        a.id = ObjectId(uuid::Uuid::from_u128(n));
        a.primitive = AnnotationPrimitive::Drawing(DrawingV1 {
            tool,
            points: bars
                .iter()
                .map(|&b| Anchor::TimePrice {
                    time: at(b),
                    price: 60.0,
                })
                .collect(),
            levels: Vec::new(),
        });
        a
    }

    fn with_drawings() -> Tree {
        let mut tree = tree();
        let keep = tree.charts[0].annotations.clone();
        tree.charts[0].annotations = [
            keep,
            vec![
                drawing(1, DrawingTool::RegressionTrend, &[2, 10]),
                drawing(2, DrawingTool::AnchoredVwap, &[5]),
                drawing(3, DrawingTool::FixedRangeVolumeProfile, &[10, 20]),
                drawing(4, DrawingTool::AnchoredVolumeProfile, &[60]),
            ],
        ]
        .concat();
        tree
    }

    fn read(tree: &Tree, tail: &str) -> Option<Value> {
        tree.read(&node(&format!("chart/{tail}")))
    }

    fn id(n: u128) -> String {
        uuid::Uuid::from_u128(n).to_string()
    }

    /// RKLB trades above $1: a penny tick.
    fn profile_of(bars: &[Bar]) -> Option<Value> {
        let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect::<Vec<_>>();
        let profile = volume_profile(
            &col(|b| b.open),
            &col(|b| b.high),
            &col(|b| b.low),
            &col(|b| b.close),
            &col(|b| b.volume),
            PROFILE_ROWS,
            Some(0.01),
            VALUE_AREA,
        );
        profile
            .as_ref()
            .map(|p| crate::wire::to_wire(VolumeProfile::of(p)))
    }

    #[test]
    fn the_values_list_each_computed_drawing_with_its_figures() {
        let tree = with_drawings();
        let bars = &tree.charts[0].bars;
        let read = read(&tree, "drawings/values").expect("the node");
        let drawings = read["drawings"].as_array().unwrap();
        assert_eq!(
            drawings
                .iter()
                .map(|d| d["tool"].clone())
                .collect::<Vec<_>>(),
            [
                "regression_trend",
                "anchored_vwap",
                "fixed_range_volume_profile",
                "anchored_volume_profile"
            ]
        );

        let closes: Vec<f64> = bars[2..=10].iter().map(|b| b.close).collect();
        let fit = regression(&closes, REGRESSION_DEVIATION).unwrap();
        assert_eq!(drawings[0]["id"], id(1));
        assert_eq!(
            (&drawings[0]["from"], &drawings[0]["to"]),
            (&json!(T0 + 600), &json!(T0 + 3000))
        );
        assert_eq!(drawings[0]["base"], json!(fit.base.map(|p| p.to_string())));
        assert_eq!(
            drawings[0]["upper"],
            json!(fit.upper.map(|p| p.to_string()))
        );
        assert_eq!(drawings[0]["pearson_r"], json!(fit.pearson_r));

        let span = &bars[5..];
        let col = |f: fn(&Bar) -> f64| span.iter().map(f).collect::<Vec<_>>();
        let vwap = anchored_vwap(
            &col(|b| b.high),
            &col(|b| b.low),
            &col(|b| b.close),
            &col(|b| b.volume),
        );
        assert_eq!(
            drawings[1]["v"],
            json!(
                vwap.iter()
                    .map(|v| v.map(|v| v.to_string()))
                    .collect::<Vec<_>>()
            )
        );
        assert_eq!(
            drawings[1]["t"],
            json!(span.iter().map(|b| b.time).collect::<Vec<_>>())
        );

        assert_eq!(
            Some(drawings[2]["profile"].clone()),
            profile_of(&bars[10..=20])
        );
        assert_eq!(
            Some(drawings[3]["profile"].clone()),
            profile_of(&bars[60..])
        );
        assert_eq!(
            tree.describe(&node("chart/drawings/values")).as_deref(),
            Some("4 drawings computed")
        );
    }

    #[test]
    fn an_id_with_anchors_answers_that_drawing_with_the_override() {
        let tree = with_drawings();
        let bars = &tree.charts[0].bars;
        let one = read(
            &tree,
            &format!("drawings/values?id={}&anchors={},{}", id(1), at(0), at(3)),
        )
        .unwrap();
        let drawings = one["drawings"].as_array().unwrap();
        assert_eq!(drawings.len(), 1);
        let closes: Vec<f64> = bars[0..=3].iter().map(|b| b.close).collect();
        assert_eq!(
            drawings[0]["base"],
            json!(
                regression(&closes, REGRESSION_DEVIATION)
                    .unwrap()
                    .base
                    .map(|p| p.to_string())
            )
        );
        assert_eq!(drawings[0]["from"], T0);

        // Release: no override reads the stored anchors again.
        let stored = read(&tree, &format!("drawings/values?id={}", id(1))).unwrap();
        assert_eq!(stored["drawings"][0]["from"], T0 + 600);
    }

    #[test]
    fn a_tool_with_anchors_answers_an_unsaved_drawing() {
        let tree = with_drawings();
        let bars = &tree.charts[0].bars;
        let read = read(
            &tree,
            &format!("drawings/values?tool=anchored_vwap&anchors={}", at(70)),
        )
        .unwrap();
        let drawing = &read["drawings"][0];
        assert_eq!(
            (&drawing["id"], &drawing["tool"]),
            (&Value::Null, &json!("anchored_vwap"))
        );
        assert_eq!(drawing["t"].as_array().unwrap().len(), bars.len() - 70);
    }

    #[test]
    fn an_anchor_before_the_bars_clamps_or_empties_the_span() {
        let tree = with_drawings();
        let first = read(
            &tree,
            &format!("drawings/values?tool=anchored_vwap&anchors={}", at(-5)),
        )
        .unwrap();
        assert_eq!(first["drawings"][0]["from"], T0);
        let empty = read(
            &tree,
            &format!(
                "drawings/values?tool=regression_trend&anchors={},{}",
                at(-9),
                at(-5)
            ),
        )
        .unwrap();
        let drawing = &empty["drawings"][0];
        assert_eq!(
            (&drawing["from"], &drawing["base"], &drawing["pearson_r"]),
            (&Value::Null, &Value::Null, &Value::Null)
        );
        // One bar is under a regression's two.
        let one_bar = read(
            &tree,
            &format!(
                "drawings/values?tool=regression_trend&anchors={},{}",
                at(4),
                at(4)
            ),
        )
        .unwrap();
        assert_eq!(one_bar["drawings"][0]["base"], Value::Null);
    }

    #[test]
    fn a_malformed_query_reads_nothing() {
        let tree = with_drawings();
        let known = id(1);
        for query in [
            "anchors=abc".to_string(),
            format!("id={known}&anchors=1"),
            format!("id={known}&anchors=1,x"),
            "id=00000000-0000-0000-0000-0000000000ff".to_string(),
            // An annotation that is not one of the four.
            format!("id={}", record().annotations["equity:RKLB"][0].id.0),
            "tool=trend_angle&anchors=1,2".to_string(),
            "tool=anchored_vwap&anchors=1,2".to_string(),
            "tool=anchored_vwap".to_string(),
            "anchors=1".to_string(),
        ] {
            assert!(
                read(&tree, &format!("drawings/values?{query}")).is_none(),
                "{query}"
            );
        }
    }

    #[test]
    fn the_profile_read_is_the_profile_of_the_slice() {
        let tree = with_drawings();
        let bars = &tree.charts[0].bars;
        let read = read(
            &tree,
            &format!("profile?from={}&to={}", T0 + 300, T0 + 6000),
        )
        .unwrap();
        assert_eq!(
            (&read["from"], &read["to"]),
            (&json!(T0 + 300), &json!(T0 + 6000))
        );
        assert_eq!(Some(read["profile"].clone()), profile_of(&bars[1..=20]));
        let all = super::drawing_values::read(&tree, "profile").unwrap();
        assert_eq!(Some(all["profile"].clone()), profile_of(bars));
        let none = super::drawing_values::read(&tree, "profile?from=9999999999").unwrap();
        assert_eq!(none["profile"], Value::Null);
        assert_eq!(
            tree.describe(&node(&format!("chart/profile?from={}&to={}", T0, T0 + 600)))
                .as_deref(),
            Some("profile over 3 bars")
        );
    }

    fn view(tree: &mut Tree, style: ChartStyle, pick: Option<f64>, percent: Option<f64>) -> Value {
        let pane = tree.charts[0].pane.pane_id;
        let mut picks = PaneView {
            style,
            box_size: pick,
            ..PaneView::default()
        };
        picks.settings.box_percent = percent;
        tree.record.pane_views.insert(pane, picks);
        read(tree, "view").unwrap()
    }

    fn size(v: f64) -> Value {
        json!(Decimal::from_f64(v).unwrap().normalize().to_string())
    }

    #[test]
    fn the_box_is_the_pick_then_the_percent_then_the_atr_of_the_panes_bars() {
        let mut tree = tree();
        let bars = &tree.charts[0].bars;
        let last = bars.last().unwrap().close;
        let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect::<Vec<_>>();
        let atr = atr_box(&col(|b| b.high), &col(|b| b.low), &col(|b| b.close), None);
        let percent = round_box(last * 2.0 / 100.0, None);

        let picked = view(&mut tree, ChartStyle::Renko, Some(0.5), Some(2.0));
        assert_eq!(
            (&picked["box_size"], &picked["box_method"]),
            (&json!("0.5"), &json!("traditional"))
        );
        let pct = view(&mut tree, ChartStyle::Kagi, None, Some(2.0));
        assert_eq!(
            (&pct["box_size"], &pct["box_method"]),
            (&size(percent), &json!("percent"))
        );
        let auto = view(&mut tree, ChartStyle::PointFigure, None, None);
        assert_eq!(
            (&auto["box_size"], &auto["box_method"]),
            (&size(atr), &json!("atr"))
        );
        // Range has no Percentage LTP.
        let range = view(&mut tree, ChartStyle::Range, None, Some(2.0));
        assert_eq!(
            (&range["box_size"], &range["box_method"]),
            (&size(atr), &json!("atr"))
        );
    }

    #[test]
    fn no_box_off_the_boxed_styles_or_without_bars() {
        let mut tree = tree();
        let candles = view(&mut tree, ChartStyle::Candles, Some(1.0), None);
        assert_eq!(
            (&candles["box_size"], &candles["box_method"]),
            (&Value::Null, &Value::Null)
        );
        let line_break = view(&mut tree, ChartStyle::LineBreak, None, None);
        assert_eq!(line_break["box_size"], Value::Null);
        tree.charts[0].bars = Arc::default();
        let empty = view(&mut tree, ChartStyle::Renko, Some(1.0), None);
        assert_eq!(
            (&empty["box_size"], &empty["box_method"]),
            (&Value::Null, &Value::Null)
        );
    }

    fn equity_bars() -> Vec<Bar> {
        let bar = |time, open, high, low, close| Bar {
            time,
            open,
            high,
            low,
            close,
            volume: 1000.0,
        };
        vec![
            bar(T0, 100.0, 100.5, 100.0, 100.5),
            bar(T0 + 300, 100.5, 101.0, 100.5, 101.0),
        ]
    }

    #[test]
    fn an_equity_profile_rows_are_penny_ticks_at_the_last_close() {
        // 1.00 over 24 rows at 0.01: 4.17 ticks round up to 5, a row of 0.05, 20 rows (not 24 equal rows).
        let mut tree = tree();
        tree.charts[0].bars = equity_bars().into();
        let profile = &read(&tree, "profile").unwrap()["profile"];
        assert_eq!(profile["row_height"], json!("0.05"));
        assert_eq!(profile["up"].as_array().unwrap().len(), 20);
    }

    #[test]
    fn an_equity_box_is_a_multiple_of_its_penny_tick() {
        let mut tree = tree();
        tree.charts[0].bars = equity_bars().into();
        let picked = view(&mut tree, ChartStyle::Renko, Some(0.333), None);
        assert_eq!(picked["box_size"], json!("0.33"));
        let atr = view(&mut tree, ChartStyle::Renko, None, None);
        assert_eq!(atr["box_size"], json!("0.5"));
    }

    #[test]
    fn id_with_tool_is_malformed() {
        let tree = with_drawings();
        let known = id(1);
        assert!(
            read(
                &tree,
                &format!("drawings/values?id={known}&tool=regression_trend")
            )
            .is_none()
        );
    }
}

/// A Desk of `panes` chart panes, each holding `bars` bars.
pub(crate) fn desk_of_charts(panes: usize, bars: i64) -> (taji_pane_layout::Desks, Vec<u32>) {
    use taji_pane_layout::{Desk, Desks, PaneLayout};

    let mut stack = Desks::empty();
    stack.add(Desk::new(PaneLayout::create()));
    let ids: Vec<u32> = (0..panes).map(|_| stack.mint_pane_id()).collect();
    let lines: Vec<u32> = (1..panes).map(|_| stack.mint_pane_id()).collect();
    let grid = stack
        .active_mut()
        .and_then(|desk| desk.layout.as_grid_mut())
        .expect("a Grid");
    for &id in &ids {
        grid.insert_pane_with(id, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(
                    crate::it("equity:AAPL"),
                    taji_types::Timeframe::OneMinute,
                ),
            ))
        });
    }
    let mut lines = lines.into_iter();
    grid.set_workspace_layout(columns(&ids, || lines.next().expect("a line a split")))
        .expect("every pane is live");
    for &id in &ids {
        engine_of(&mut stack, id).set_data(
            (0..bars)
                .map(|i| taji_types::OHLCV {
                    time: 1_700_000_000 + i * 60,
                    close: d(100.0 + i as f64 * 0.01),
                    ..taji_types::OHLCV::default()
                })
                .collect(),
        );
    }
    (stack, ids)
}

pub(crate) fn engine_of(
    stack: &mut taji_pane_layout::Desks,
    pane: u32,
) -> taji_chart::ChartEngineGuard<'_> {
    stack
        .active_mut()
        .and_then(|desk| desk.layout.as_grid_mut())
        .and_then(|grid| grid.chart_pane_mut(pane))
        .expect("the pane")
        .engine_mut(taji_chart::DirtyReasons::DATA)
}

/// The kernel's builds share a pane's bars while its engine holds them: a
/// second build over an unchanged Desk copies nothing, a pane that ticked is
/// copied alone, and a pane the Desk dropped leaves the handles.
#[test]
fn a_build_shares_the_bars_of_every_pane_whose_engine_held() {
    let (mut stack, ids) = desk_of_charts(2, 50);
    let mut handles = BarHandles::default();

    let first = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!((first.charts.len(), first.cost().bars_copied), (2, 100));
    let second = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(
        second.cost().bars_copied,
        0,
        "nothing moved, nothing copied"
    );
    for (a, b) in first.charts.iter().zip(&second.charts) {
        assert!(Arc::ptr_eq(&a.bars, &b.bars), "pane {}", a.pane.pane_id);
    }

    engine_of(&mut stack, ids[0]).append_bar(taji_types::OHLCV {
        time: 1_700_000_000 + 50 * 60,
        ..taji_types::OHLCV::default()
    });
    let third = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(
        third.cost().bars_copied,
        2,
        "the ticked pane's held last bar and its new one"
    );
    assert!(!Arc::ptr_eq(&second.charts[0].bars, &third.charts[0].bars));
    assert_eq!(third.charts[0].bars.len(), 51);
    assert_eq!(
        second.charts[0].bars.len(),
        50,
        "an earlier tree keeps its bars"
    );
    assert!(Arc::ptr_eq(&second.charts[1].bars, &third.charts[1].bars));
    assert_eq!(
        third
            .charts
            .iter()
            .map(|c| c.bars.to_vec())
            .collect::<Vec<_>>(),
        Tree::from_desk(stack.active().unwrap())
            .charts
            .iter()
            .map(|c| c.bars.to_vec())
            .collect::<Vec<_>>(),
        "a shared build reads as a fresh copy"
    );

    let desk = stack.active_mut().unwrap();
    desk.close_pane(ids[1]).expect("the second pane closes");
    let fourth = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(fourth.charts.len(), 1);
    assert_eq!(handles.len(), 1, "the closed pane left the handles");
}

/// A forming tick moves the pane's last bar alone: the build keeps the held
/// prefix and converts that one bar, reading as a fresh copy; a bar closing
/// converts it and the new one; a reload the whole pane.
#[test]
fn a_forming_tick_converts_the_last_bar_alone() {
    let (mut stack, ids) = desk_of_charts(1, 50);
    let mut handles = BarHandles::default();
    let first = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(first.cost().bars_copied, 50);
    let at = 1_700_000_000 + 49 * 60;
    let forming = |close: f64| taji_types::OHLCV {
        time: at,
        close: d(close),
        ..taji_types::OHLCV::default()
    };
    let fresh = |stack: &taji_pane_layout::Desks| -> Vec<Bar> {
        Tree::from_desk(stack.active().unwrap()).charts[0]
            .bars
            .to_vec()
    };
    {
        let mut engine = engine_of(&mut stack, ids[0]);
        engine.reopen_tail();
        engine.update_bar(forming(123.0));
    }
    let ticked = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(ticked.cost().bars_copied, 1, "the forming bar alone");
    assert!(!Arc::ptr_eq(&first.charts[0].bars, &ticked.charts[0].bars));
    assert_eq!(ticked.charts[0].bars.to_vec(), fresh(&stack));
    assert_eq!(
        first.charts[0].bars[49].close, 100.49,
        "the earlier tree keeps its bar"
    );
    assert_eq!(ticked.charts[0].history_rev, first.charts[0].history_rev);

    engine_of(&mut stack, ids[0]).update_bar(taji_types::OHLCV {
        time: at + 60,
        close: d(124.0),
        ..taji_types::OHLCV::default()
    });
    let rolled = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(
        rolled.cost().bars_copied,
        2,
        "a bar closed: it and the next"
    );
    assert_eq!(rolled.charts[0].bars.to_vec(), fresh(&stack));
    assert_eq!(rolled.charts[0].history_rev, ticked.charts[0].history_rev);

    engine_of(&mut stack, ids[0]).set_data(vec![taji_types::OHLCV {
        time: at,
        close: d(1.0),
        ..taji_types::OHLCV::default()
    }]);
    let reloaded = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!(reloaded.cost().bars_copied, 1, "the whole pane, one bar");
    assert_eq!(reloaded.charts[0].bars.to_vec(), fresh(&stack));
    assert_ne!(reloaded.charts[0].history_rev, rolled.charts[0].history_rev);
}

/// The same handles over two Desks: building one never drops the other's.
#[test]
fn a_build_keeps_another_desks_handles() {
    let (stack, _) = desk_of_charts(1, 10);
    let (other, _) = desk_of_charts(1, 10);
    let mut handles = BarHandles::default();
    let _ = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    let _ = Tree::from_desk_with(other.active().unwrap(), &mut handles);
    assert_eq!(handles.len(), 2);
    let again = Tree::from_desk_with(stack.active().unwrap(), &mut handles);
    assert_eq!((handles.len(), again.cost().bars_copied), (2, 0));
}

/// Times the kernel's second build of a 9-pane Desk against a fresh copy
/// (`TAJI_BENCH_BARS` bars a pane, default 13,272): the handles' saving.
#[test]
#[ignore = "a timing, run by hand: cargo test -p taji --lib tree_build_bench -- --ignored --nocapture"]
fn tree_build_bench() {
    let bars = std::env::var("TAJI_BENCH_BARS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(13_272);
    let (stack, _) = desk_of_charts(9, bars);
    let desk = stack.active().unwrap();
    let mut handles = BarHandles::default();
    let _ = Tree::from_desk_with(desk, &mut handles);
    let time = |build: &mut dyn FnMut() -> Tree| {
        let mut ms: Vec<f64> = (0..50)
            .map(|_| {
                let at = std::time::Instant::now();
                let tree = build();
                let took = at.elapsed().as_secs_f64() * 1e3;
                std::hint::black_box(tree.cost());
                took
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        (ms[ms.len() / 2], ms[ms.len() * 99 / 100])
    };
    let copied = Tree::from_desk(desk).cost().bars_copied;
    let shared = Tree::from_desk_with(desk, &mut handles).cost().bars_copied;
    let fresh = time(&mut || Tree::from_desk(desk));
    let reused = time(&mut || Tree::from_desk_with(desk, &mut handles));
    println!(
        "tree_build_bench panes=9 bars_per_pane={bars} from_desk p50={:.3} p99={:.3} ms copied={copied} \
         from_desk_with p50={:.3} p99={:.3} ms copied={shared}",
        fresh.0, fresh.1, reused.0, reused.1
    );
}

/// What a tree copied, the counts the handles are sized on: each pane's bars,
/// its indicator points and the panes.
#[test]
fn a_trees_cost_counts_what_it_copied() {
    let (mut stack, pane) = stack_with_pane("equity:AAPL");
    let bars: Vec<taji_types::OHLCV> = (0..5)
        .map(|i| taji_types::OHLCV {
            time: 1_700_000_000 + i * 300,
            ..taji_types::OHLCV::default()
        })
        .collect();
    stack
        .active_mut()
        .and_then(|desk| desk.layout.as_grid_mut())
        .and_then(|grid| grid.chart_pane_mut(pane))
        .expect("the pane")
        .engine_mut(taji_chart::DirtyReasons::DATA)
        .set_data(bars);
    let tree = Tree::from_desk(stack.active().unwrap());
    assert_eq!(
        tree.cost(),
        TreeCost {
            bars: 5,
            bars_copied: 5,
            indicator_points: 0,
            indicator_points_copied: 0,
            charts: 1,
        }
    );
}

/// `first`'s active Desk with a second chart pane (`equity:NVDA`) and a book
/// pane beside it, in three columns: the second chart's id and the book's.
pub(crate) fn beside_a_chart_and_a_book(
    stack: &mut taji_pane_layout::Desks,
    first: u32,
) -> (u32, u32) {
    let (second, book) = (stack.mint_pane_id(), stack.mint_pane_id());
    let mut lines = [stack.mint_pane_id(), stack.mint_pane_id()].into_iter();
    let grid = stack
        .active_mut()
        .and_then(|desk| desk.layout.as_grid_mut())
        .expect("the fixture stack is a Grid");
    grid.insert_pane_with(second, |id| {
        Box::new(taji_chart::ChartPane::new(
            id,
            taji_chart::ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(
                crate::it("equity:NVDA"),
                taji_types::Timeframe::FiveMinute,
            ),
        ))
    });
    grid.insert_pane_with(book, |id| {
        Box::new(taji_pane_layout::KindPane {
            id,
            kind: PaneKindRecord::Book,
            props: serde_json::Value::Null,
            unread: None,
        })
    });
    grid.set_workspace_layout(columns(&[first, second, book], || {
        lines.next().expect("a line a split")
    }))
    .expect("every pane is live");
    (second, book)
}

/// A live Desk's index routes and names a chart node as the tree built off it
/// does: one chart pane, then two beside a book pane, which is no chart.
#[test]
fn a_desks_index_answers_as_its_built_tree() {
    let (mut stack, first) = stack_with_pane("equity:AAPL");
    let agree = |desk: &taji_pane_layout::Desk, panes: &[u32]| {
        let index = Tree::index_of(desk);
        let tree = Tree::from_desk(desk);
        assert_eq!(index, tree.index());
        assert_eq!(index.pane_ids, panes);
        let root = format!("desk/{}", desk.id);
        let mut paths = vec![
            format!("{root}/chart"),
            format!("{root}/chart/view"),
            format!("{root}/chart/9"),
            format!("{root}/nothing"),
            "desk/other/chart".to_string(),
        ];
        for pane in panes {
            paths.push(format!("{root}/chart/{pane}"));
            paths.push(format!("{root}/chart/{pane}/view"));
            assert_eq!(
                index.chart_path(*pane, "view"),
                tree.chart_path(*pane, "view")
            );
            assert_eq!(
                index.chart_path(*pane, "view"),
                Tree::chart_path_in(desk, *pane, "view")
            );
        }
        for path in &paths {
            assert_eq!(index.chart_pane(path), tree.chart_pane(path), "{path}");
            assert_eq!(
                index.unnamed_chart(path),
                tree.unnamed_chart(path),
                "{path}"
            );
        }
        (index, root)
    };
    let (index, root) = agree(stack.active().unwrap(), &[first]);
    assert_eq!(index.chart_pane(&format!("{root}/chart")), Some(first));
    assert_eq!(
        index.chart_path(first, "view"),
        format!("{root}/chart/{first}/view")
    );

    let (second, book) = beside_a_chart_and_a_book(&mut stack, first);
    let (index, root) = agree(stack.active().unwrap(), &[first, second]);
    assert_eq!(index.chart_pane(&format!("{root}/chart")), None);
    assert_eq!(
        index.unnamed_chart(&format!("{root}/chart")).as_deref(),
        Some(&*format!(
            "this Desk has 2 panes; name one: chart/{first}, chart/{second}"
        ))
    );
    assert_eq!(index.chart_pane(&format!("{root}/chart/{book}")), None);
    assert_eq!(
        index.chart_path(second, "view"),
        format!("{root}/chart/{second}/view")
    );
}

/// A chart frame names its pane on a one-pane desk too.
#[test]
fn a_chart_path_names_its_pane_on_a_one_pane_desk() {
    let (stack, first) = stack_with_pane("equity:AAPL");
    let desk = stack.active().unwrap();
    let tree = Tree::from_desk(desk);
    let want = format!("desk/{}/chart/{first}/indicators", desk.id);
    assert_eq!(tree.chart_path(first, "indicators"), want);
    assert_eq!(Tree::chart_path_in(desk, first, "indicators"), want);
}

/// The indicator handles' build cost on the lane bench's rig: 9 panes of
/// `TAJI_BENCH_BARS` (default 13,272) bars, one EMA and one registered
/// column each. Prints `series()` per build fresh and as a memo hit, and
/// `with_series`' `step_series` per build. Debug, ignored.
#[test]
#[ignore = "a measurement: cargo test -p taji --lib indicator_handles_bench -- --ignored --nocapture"]
fn indicator_handles_bench() {
    use crate::indicators::tests::{EMA, engine, ohlcv, pass};
    let n: usize = std::env::var("TAJI_BENCH_BARS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13_272);
    let rounds = 20;
    let all = ohlcv(n);
    let panes: Vec<_> = (0..9).map(|_| engine(&all, &[EMA])).collect();
    let mut store = crate::indicators::Store::new(taji_indicators_host::IndicatorHost::of(
        taji_indicators::defs::DEFS,
    ));
    let listed: Vec<_> = panes
        .iter()
        .enumerate()
        .map(|(i, (e, _))| (i as u32 + 1, e))
        .collect();
    pass(&mut store, &listed, std::time::Instant::now());
    let ids: Vec<ObjectId> = panes.iter().map(|(_, ids)| ids[0]).collect();
    let ms = |f: &mut dyn FnMut()| {
        let mut runs: Vec<f64> = (0..rounds)
            .map(|_| {
                let t = std::time::Instant::now();
                f();
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        runs.sort_by(f64::total_cmp);
        (runs[rounds / 2], runs[rounds - 1])
    };
    let fresh = ms(&mut || {
        for id in &ids {
            store.forget_drawn(*id);
            assert!(store.series(*id).is_some());
        }
    });
    let hit = ms(&mut || {
        for id in &ids {
            assert!(store.series(*id).is_some());
        }
    });
    let bars: Vec<Bar> = all
        .iter()
        .map(|b| Bar {
            time: b.time,
            open: taji_types::px::to_f64(b.open),
            high: taji_types::px::to_f64(b.high),
            low: taji_types::px::to_f64(b.low),
            close: taji_types::px::to_f64(b.close),
            volume: taji_types::px::to_f64(b.volume),
        })
        .collect();
    let handle: std::sync::Arc<[Bar]> = bars.clone().into();
    // One release a session's worth of bars, as a daily column steps.
    let rows: Vec<(i64, f64)> = bars
        .iter()
        .step_by(390)
        .map(|b| (b.time, b.close))
        .collect();
    let bound = crate::series::Bound {
        dataset_id: "series:bench@1".into(),
        available: None,
        arrived: Vec::new(),
        table: taji_trading::hub::store::Table {
            columns: vec!["v".into()],
            rows: rows.iter().map(|&(t, v)| (t, vec![v])).collect(),
        },
        column: 0,
        released: rows.into(),
        stepped: crate::series::Stepped::default(),
    };
    let _ = crate::series::stepped("bench.v", &bound, &handle, None);
    let stepped = ms(&mut || {
        for _ in 0..9 {
            let s = crate::series::step_series("bench.v", &bound, &bars);
            assert_eq!(s.points.len(), n);
        }
    });
    let held = ms(&mut || {
        for _ in 0..9 {
            let (s, drawn) = crate::series::stepped("bench.v", &bound, &handle, None);
            assert_eq!((s[0].points.len(), drawn > 0), (n, false));
        }
    });
    println!(
        "indicator_handles_bench bars={n} panes=9 rounds={rounds} debug: series() fresh p50 {:.3} max {:.3} ms, memo hit p50 {:.4} max {:.4} ms; step_series p50 {:.3} max {:.3} ms, stepped hit p50 {:.4} max {:.4} ms per build",
        fresh.0, fresh.1, hit.0, hit.1, stepped.0, stepped.1, held.0, held.1
    );
}

/// `GET /`'s Desk bytes are the snapshot's, again after a binding's handle
/// moves: a repeat write copies the bytes it wrote off the same handle, a new
/// handle is written afresh.
#[test]
fn the_snapshot_body_writes_the_snapshots_bytes_through_a_new_handle() {
    let written = |tree: &Tree| {
        let mut out = Vec::new();
        tree.snapshot_body().write(&mut out);
        assert_eq!(
            String::from_utf8(out).expect("utf-8"),
            serde_json::to_string(&tree.snapshot()).expect("prints")
        );
    };
    let mut tree = tree();
    assert!(
        !tree.charts[0].indicators.is_empty(),
        "the fixture binds one"
    );
    written(&tree);
    written(&tree);
    let held = tree.charts[0].indicators[0].1.clone();
    Arc::make_mut(&mut tree.charts[0].indicators[0].1)[0]
        .points
        .truncate(3);
    assert!(!Arc::ptr_eq(&held, &tree.charts[0].indicators[0].1));
    written(&tree);
}

/// The snapshot's `values` hold `PinnedValues`' hand-written schema.
#[test]
fn the_pinned_values_hold_their_schema() {
    let tree = tree();
    let values = tree.snapshot()["values"].clone();
    assert!(
        values.as_object().is_some_and(|panes| !panes.is_empty()),
        "{values}"
    );
    let schema =
        serde_json::to_value(schemars::schema_for!(super::PinnedValues<'_>)).expect("a schema");
    let validator = jsonschema::validator_for(&schema).expect("a valid schema");
    let faults: Vec<String> = validator
        .iter_errors(&values)
        .map(|e| e.to_string())
        .collect();
    assert!(faults.is_empty(), "{faults:?}");
}

/// A layout holding `rsi@1` and a Desk's custom, restored on a host holding
/// neither: both bindings are kept, each faulted `no indicator …`, and the
/// record saves back byte for byte; on the full host the same record computes.
#[test]
fn heavy_a_binding_whose_definition_is_gone_is_kept_faulted_and_saved_back() {
    use crate::indicators::tests::{key, ohlcv};
    use taji_chart_objects::{AddIndicatorCmd, AgentCommand};
    use taji_indicators_host::IndicatorHost;
    const RSI_RS: &str = include_str!("../../../taji-script/examples/rsi.rs");

    let full = IndicatorHost::of(taji_indicators::defs::DEFS);
    let chart = |pane| -> Box<dyn taji_chart::Pane> {
        Box::new(taji_chart::ChartPane::new(
            pane,
            taji_chart::ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(crate::it("equity:AAPL"), Timeframe::OneMinute),
        ))
    };
    let mut stack = taji_pane_layout::Desks::empty();
    stack.add(Desk::new(taji_pane_layout::PaneLayout::create()));
    let pane = stack.mint_pane_id();
    let grid = stack.active_mut().unwrap().layout.as_grid_mut().unwrap();
    grid.insert_pane_with(pane, chart);
    (stack.active_mut().unwrap())
        .set_workspace_layout(taji_pane_layout::Tree::single(pane))
        .expect("a single layout");
    let desk = stack.active_id().unwrap();
    let manifest = taji_script::Lane::shared()
        .compile(RSI_RS)
        .expect("the example compiles")
        .manifest;
    full.customs.insert(
        Some(desk),
        taji_indicators_host::customs::Version {
            name: "mine".into(),
            n: 1,
            source: RSI_RS.into(),
            manifest: Some(manifest),
            held: None,
        },
    );
    for definition in ["rsi", "mine"] {
        crate::agent_dispatch::dispatch_agent_chart_command(
            &mut stack,
            desk,
            Some(taji_types::TurnId::new()),
            None,
            Some(&full),
            AgentCommand::AddIndicator(AddIndicatorCmd {
                pane_id: pane,
                definition: definition.into(),
                params: json!({}),
            }),
        )
        .expect("the add applies");
    }
    let (meta, record) = taji_pane_layout::persist::capture(stack.active().unwrap());
    let mut ids: Vec<(ObjectId, String)> = (record.panes[0].indicators.iter())
        .map(|i| (i.id, i.snapshot.definition.clone()))
        .collect();
    ids.sort_by(|a, b| b.1.cmp(&a.1));
    assert_eq!(
        ids.iter().map(|(_, d)| d.as_str()).collect::<Vec<_>>(),
        ["rsi@1", "mine"]
    );
    let saved = crate::desks_dir::layout_json(&record);

    // Restored on `host`, the record re-encoded and each binding's fault
    // after one pass over bars.
    let restored = |host: &IndicatorHost| {
        let mut rebind = |rec: &taji_pane_layout::persist::IndicatorRecord| {
            crate::kernel::rebind_indicator(host, desk, rec)
        };
        let mut desk_ = Desk::from_record(
            meta.clone(),
            &record,
            std::collections::HashMap::from([(pane, chart(pane))]),
            &mut rebind,
        )
        .expect("the desk restores");
        let again = crate::desks_dir::layout_json(&taji_pane_layout::persist::capture(&desk_).1);
        let grid = desk_.layout.as_grid_mut().expect("a grid");
        let chart = grid.chart_pane_mut(pane).expect("the pane");
        chart
            .engine_mut(taji_chart::DirtyReasons::DATA)
            .set_data(ohlcv(300));
        let mut store = crate::indicators::Store::new(host.clone());
        store.set_desk(Some(desk));
        let chart = desk_.layout.as_grid().unwrap().chart_pane(pane).unwrap();
        store.pass(
            &[crate::indicators::Pane {
                id: pane,
                series: key(),
                engine: &chart.engine_ref(),
                live: true,
            }],
            &[],
            std::time::Instant::now(),
        );
        let read: Vec<(Option<String>, usize)> = (ids.iter())
            .map(|(id, _)| {
                let read = store.read(*id).expect("the binding is listed");
                let drawn = read
                    .columns
                    .first()
                    .map_or(0, |c| c.iter().filter(|v| !v.is_nan()).count());
                (read.fault.map(|f| f.message), drawn)
            })
            .collect();
        (again, read)
    };

    let (again, read) = restored(&IndicatorHost::default());
    assert_eq!(again, saved, "the held record saves back byte for byte");
    assert_eq!(
        read,
        [
            (Some("no indicator rsi@1".into()), 0),
            (Some("no indicator mine".into()), 0)
        ]
    );
    let (again, read) = restored(&full);
    assert_eq!(again, saved);
    for (fault, drawn) in read {
        assert_eq!(fault, None);
        assert!(drawn > 200, "{drawn} values");
    }
}
