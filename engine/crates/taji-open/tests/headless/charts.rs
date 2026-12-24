//! The Desk's chart pane on a booted kernel: its tools, view, width and
//! provider verbs, drawings and their computed reads, undo and redo, and a
//! registered series (`data/register`, `data/datasets`, `get/series`,
//! `data/dump`) drawn on the pane, each read back off `chart/...`. The
//! fake serves 1m bars of `FAKE`, so a pane loaded through `/ws/market` holds
//! bars whose figures follow from the fake's minute-of-the-hour prices.

use std::net::TcpStream;

use serde_json::json;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

use super::reference::table;
use super::*;

pub const COVERS: &[(&str, fn())] = &[
    (
        "desk/{desk}/chart/{pane}/{tool}",
        tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone,
    ),
    (
        "desk/{desk}/chart/{tool}",
        tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone,
    ),
    (
        "desk/{desk}/chart/set_view",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "desk/{desk}/chart/{pane}/set_view",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "/read/desk/{desk}/chart/view",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "desk/{desk}/chart/set_provider",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "desk/{desk}/chart/{pane}/set_provider",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    ("desk/{desk}/chart/set_width", width),
    ("desk/{desk}/chart/{pane}/set_width", width),
    (
        "/read/desk/{desk}/chart/drawings/values",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "/read/desk/{desk}/chart/profile",
        a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs,
    ),
    (
        "desk/{desk}/chart/undo",
        tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone,
    ),
    (
        "desk/{desk}/chart/redo",
        tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone,
    ),
    (
        "/read/desk/{desk}/undo",
        tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone,
    ),
    (
        "desk/{desk}/series/add",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "desk/{desk}/series/remove",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "/read/desk/{desk}/series",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "data/register",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "/read/data/datasets",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "/get/series",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
    (
        "data/dump",
        a_registered_series_is_listed_read_drawn_and_dumped,
    ),
];

type Socket = tungstenite::WebSocket<TcpStream>;

/// An unsized 1m pane's first load: its first paint, 300 bars and 100 to warm
/// up, and its reach, three screens of 300 behind that (`FIRST_PAINT_BARS`,
/// `WARM_BARS`, `HELD_VIEWPORTS` in `taji/src/data/mod.rs`).
const FIRST_LOAD: u64 = 300 + 100 + 3 * 300;

/// The active Desk's chart pane.
struct Chart<'a> {
    kernel: &'a Kernel,
    desk: String,
    pane: u64,
}

impl<'a> Chart<'a> {
    fn new(kernel: &'a Kernel) -> Self {
        let desks = kernel.json("GET", "/read/desks", "").1;
        let desk = desks[0]["id"].as_str().expect("a desk").to_string();
        let mut chart = Chart {
            kernel,
            desk,
            pane: 0,
        };
        chart.pane = chart.get("layout")["chart_pane_id"].as_u64().unwrap();
        chart
    }

    /// `GET /read/desk/<desk>/<tail>`, which must answer 200.
    fn get(&self, tail: &str) -> Value {
        let (code, said) = self
            .kernel
            .json("GET", &format!("/read/desk/{}/{tail}", self.desk), "");
        assert_eq!(code, 200, "{tail}: {said}");
        said
    }

    /// `POST /verb/desk/<desk>/<tail>`; a null `body` posts none.
    fn post(&self, tail: &str, body: &Value) -> (u16, Value) {
        let path = format!("/verb/desk/{}/{tail}", self.desk);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        self.kernel.json("POST", &path, &body)
    }

    /// `post(tail, body)`, which must answer 200.
    fn ok(&self, tail: &str, body: &Value) -> Value {
        let (code, said) = self.post(tail, body);
        assert_eq!(code, 200, "{tail}: {said}");
        said
    }

    fn view(&self) -> Value {
        self.get("chart/view")
    }

    /// The pane on `FAKE`'s 1m bars.
    fn on_fake(&self) {
        self.ok("chart/set_symbol", &json!({"symbol": "equity:FAKE"}));
        self.ok("chart/set_timeframe", &json!({"timeframe": "1m"}));
    }

    /// Open the bars stream the window opens for the pane and hold it until
    /// the pane holds at least [`FIRST_LOAD`]. The socket's frames are not
    /// counted: a load and its reach come as one frame when both land before
    /// one drain, or before the socket joins the series.
    fn load(&self) -> Socket {
        let view = self.view();
        let ask = format!("ws://127.0.0.1:{}/ws/market", self.kernel.port)
            .into_client_request()
            .unwrap();
        let tcp = TcpStream::connect(("127.0.0.1", self.kernel.port)).unwrap();
        let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
        let stream = json!({
            "type": "stream", "id": "pane", "product": "bars",
            "symbols": [view["symbol"]], "timeframe": view["timeframe"],
            "session": view["session"],
        });
        for ask in [json!({"type": "auth", "token": self.kernel.token}), stream] {
            socket.send(Message::text(ask.to_string())).unwrap();
        }
        self.bars(|n| n >= FIRST_LOAD);
        socket
    }

    /// The pane's `bar_count` once `done` holds of it, within [`kernel::HANG`].
    fn bars(&self, done: impl Fn(u64) -> bool) -> u64 {
        let deadline = Instant::now() + kernel::HANG;
        loop {
            let n = self.view()["bar_count"].as_u64().unwrap();
            if done(n) {
                return n;
            }
            assert!(Instant::now() < deadline, "bar_count stayed {n}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The `chart/objects` ids.
    fn objects(&self) -> Vec<String> {
        let rows = self.get("chart/objects");
        let ids = rows.as_array().unwrap().iter();
        ids.map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    }
}

fn style() -> Value {
    json!({"color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid"})
}

/// A level at `price`.
fn level(price: f64) -> Value {
    json!({
        "primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": price}}},
        "style": style(), "scope": {"kind": "desk"},
    })
}

/// A level drawn is undone and redone: `act` names the step, the objects
/// follow, and `undo` reads which of the two would act. The tools on the
/// pane's route and the Desk's: navigation moves the view, an indicator added
/// and removed shows in the pane's bindings.
#[test]
fn tools_act_on_the_pane_and_a_drawn_level_is_undone_and_redone() {
    let kernel = boot();
    let chart = Chart::new(&kernel);
    let pane = chart.pane;
    assert_eq!(chart.objects(), Vec::<String>::new());
    chart.ok("chart/add_annotation", &level(150.0));
    assert_eq!(chart.objects().len(), 1);
    assert_eq!(chart.get("undo"), json!({"undo": true, "redo": false}));

    let undone = chart.ok("chart/undo", &Value::Null);
    assert_eq!(undone["act"], "add drawing", "{undone}");
    assert_eq!(chart.objects(), Vec::<String>::new());
    assert_eq!(chart.get("undo")["redo"], true);

    let redone = chart.ok("chart/redo", &Value::Null);
    assert_eq!(redone["act"], "add drawing", "{redone}");
    assert_eq!(chart.objects().len(), 1);
    assert_eq!(chart.get("undo")["redo"], false);

    assert_eq!(chart.view()["symbol"], "equity:SPY");

    chart.ok(
        &format!("chart/{pane}/set_symbol"),
        &json!({"symbol": "equity:FAKE"}),
    );
    assert_eq!(chart.view()["symbol"], "equity:FAKE");
    chart.ok("chart/set_timeframe", &json!({"timeframe": "1m"}));
    assert_eq!(chart.view()["timeframe"], "1m");

    let ids = |chart: &Chart| -> Vec<String> {
        let rows = chart.get("chart/indicators");
        let rows = rows.as_array().unwrap().iter();
        let mut ids: Vec<String> = rows
            .map(|row| row["definition"]["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&chart), ["volume@1"]);
    let added = chart.ok(
        "chart/add_indicator",
        &json!({"definition": "sma", "params": {}}),
    );
    let node = added["node"].as_str().unwrap();
    let id = node.rsplit('/').next().unwrap().to_string();
    assert_eq!(ids(&chart), ["sma@1", "volume@1"]);
    chart.ok(
        &format!("chart/{pane}/remove_indicator"),
        &json!({"id": id}),
    );
    assert_eq!(ids(&chart), ["volume@1"]);
}

/// The measured width sizes the pane's first load: a plot of 5,000 bars loads
/// far more than the unmeasured pane's few hundred. A width that is not a
/// positive number, and a pane the Desk lacks, are refused.
#[test]
fn width() {
    let kernel = boot();
    let chart = Chart::new(&kernel);
    let pane = chart.pane;
    chart.on_fake();

    let (code, said) = chart.post("chart/set_width", &json!({"width": 0, "spacing": 6}));
    assert_eq!(code, 400, "{said}");
    let (code, said) = chart.post("chart/9/set_width", &json!({"width": 600, "spacing": 6}));
    assert_eq!(code, 404, "{said}");
    chart.ok("chart/set_width", &json!({"width": 60, "spacing": 6}));
    chart.ok(
        &format!("chart/{pane}/set_width"),
        &json!({"width": 30_000, "spacing": 6}),
    );
    let _socket = chart.load();
    chart.bars(|n| n > 5_000);
}

/// An anchored VWAP drawn on the loaded pane computes off the pane's bars: one
/// point past the last bar runs from it, its figure the fake's hlc3 there.
/// The pane's volume profile holds every bar's volume, all of it `up` since
/// each fake bar closes above its open. Deleting the drawing empties the read.
/// Style and scale are set on the Desk's route and the pane's, a visible range
/// narrows the bars the view counts, and the provider pin is set, refused for a
/// provider not linked, and cleared.
#[test]
fn a_loaded_pane_computes_its_drawings_and_takes_view_and_provider_verbs() {
    let kernel = boot();
    let chart = Chart::new(&kernel);
    let pane = chart.pane;
    chart.on_fake();
    let _socket = chart.load();
    assert_eq!(chart.get("chart/drawings/values"), json!({"drawings": []}));

    let anchored = json!({
        "primitive": {"kind": "drawing", "payload": {"tool": "anchored_vwap",
            "points": [{"kind": "time_price", "time": 4_000_000_000.0, "price": 100.0}]}},
        "style": style(), "scope": {"kind": "desk"},
    });
    let added = chart.ok("chart/add_annotation", &anchored);
    let id = added["node"].as_str().unwrap().rsplit('/').next().unwrap();
    let values = chart.get("chart/drawings/values");
    let drawing = &values["drawings"][0];
    assert_eq!(drawing["id"], id, "{values}");
    assert_eq!(drawing["tool"], "anchored_vwap", "{values}");
    // The last bar opens at minute `m` of its hour: open 100 + m cents, high
    // +5, low -5, close +1.
    let last = drawing["from"].as_i64().unwrap();
    assert_eq!(drawing["t"], json!([last]), "{values}");
    let open = 100.0 + (last / 60 % 60) as f64 / 100.0;
    let vwap: f64 = drawing["v"][0].as_str().unwrap().parse().unwrap();
    assert!((vwap - (open + 0.01 / 3.0)).abs() < 1e-9, "{vwap} {open}");

    let count = chart.view()["bar_count"].as_f64().unwrap();
    let profile = &chart.get("chart/profile")["profile"];
    let sum = |side: &str| -> f64 {
        let rows = profile[side].as_array().unwrap().iter();
        rows.map(|v| v.as_f64().unwrap()).sum()
    };
    assert!((sum("up") - 1000.0 * count).abs() < 1.0, "{profile}");
    assert_eq!(sum("down"), 0.0, "{profile}");

    chart.ok("chart/delete_object", &json!({"id": id}));
    assert_eq!(chart.get("chart/drawings/values"), json!({"drawings": []}));

    let view = chart.view();
    assert_eq!(
        (&view["scale"], &view["style"], &view["pin"]),
        (&json!("linear"), &json!("candles"), &Value::Null)
    );
    chart.ok("chart/set_view", &json!({"scale": "log"}));
    chart.ok(&format!("chart/{pane}/set_view"), &json!({"style": "line"}));
    let view = chart.view();
    assert_eq!(
        (&view["scale"], &view["style"]),
        (&json!("log"), &json!("line"))
    );
    let (code, said) = chart.post("chart/set_view", &json!({"style": "pizza"}));
    assert_eq!(code, 400, "{said}");

    let profile = chart.get("chart/profile");
    let last = profile["to"].as_i64().unwrap();
    let (code, said) = chart.post(
        "chart/set_visible_range",
        &json!({"from": last, "to": last}),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(chart.view()["bar_count"], 1);

    chart.ok("chart/set_provider", &json!({"provider": "fake"}));
    assert_eq!(chart.view()["pin"], "fake");
    let (code, said) = chart.post(
        &format!("chart/{pane}/set_provider"),
        &json!({"provider": "alpaca"}),
    );
    assert_eq!(code, 422, "{said}");
    assert_eq!(said["error"], "not_linked", "{said}");
    assert_eq!(chart.view()["pin"], "fake");
    chart.ok(
        &format!("chart/{pane}/set_provider"),
        &json!({"provider": null}),
    );
    assert_eq!(chart.view()["pin"], Value::Null);
}

/// A registered series: `register` answers its dataset id, the datasets list
/// holds it and `get/series` reads its two rows back. Drawn on the loaded pane,
/// the answer counts the pane's bars the table has a value at, the Desk's
/// `series` lists the row, and removing it empties the list. `dump` takes it off
/// the datasets list and leaves the table unregistered.
#[test]
fn a_registered_series_is_listed_read_drawn_and_dumped() {
    let kernel = boot();
    let chart = Chart::new(&kernel);
    let file = kernel.root.path().join("pair.csv");
    std::fs::write(&file, "time,x\n1000,1.5\n2000,2.5\n").unwrap();
    let (code, said) = kernel.json(
        "POST",
        "/verb/data/register",
        &json!({
            "desk_id": chart.desk, "name": "pair", "kind": "series",
            "path": file, "source": "a test",
            "available": {"local_time": "00:00", "zone": "UTC"},
        })
        .to_string(),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["dataset_id"], "series:pair@1");
    assert_eq!(said["rows"], 2);

    let datasets = kernel.read("/read/data/datasets");
    let rows = datasets["datasets"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{datasets}");
    assert_eq!(rows[0]["dataset_id"], "series:pair@1");
    assert_eq!(rows[0]["origin"], "custom");
    assert_eq!(rows[0]["columns"], json!(["x"]));

    let series = table(&kernel, "/get/series?symbols=series:pair");
    assert_eq!(series.len(), 2);
    assert_eq!(series.cell("column", 0), "x");
    assert_eq!(series.dec("value", 0), "1.5");
    assert_eq!(series.dec("value", 1), "2.5");

    chart.on_fake();
    let _socket = chart.load();
    assert_eq!(chart.get("series"), json!([]));
    let (code, said) = chart.post(
        "series/add",
        &json!({"pane_id": chart.pane, "dataset": "series:pair", "column": "y"}),
    );
    assert_eq!(code, 400, "{said}");
    let added = chart.ok(
        "series/add",
        &json!({"pane_id": chart.pane, "dataset": "series:pair"}),
    );
    assert_eq!(added["aligned"], chart.view()["bar_count"], "{added}");
    let rows = chart.get("series");
    assert_eq!(rows.as_array().map(Vec::len), Some(1), "{rows}");
    assert_eq!(
        (&rows[0]["id"], &rows[0]["dataset"], &rows[0]["column"]),
        (&added["id"], &json!("series:pair"), &json!("x"))
    );

    chart.ok("series/remove", &json!({"id": added["id"]}));
    assert_eq!(chart.get("series"), json!([]));

    let (code, said) = kernel.json("POST", "/verb/data/dump", r#"{"dataset":"series:pair@1"}"#);
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["dumped"], true);
    let left = kernel.read("/read/data/datasets");
    let custom = |row: &Value| row["origin"] == "custom";
    assert!(
        !left["datasets"].as_array().unwrap().iter().any(custom),
        "{left}"
    );
    let (code, said) = kernel.json("GET", "/get/series?symbols=series:pair", "");
    assert_eq!(code, 400, "{said}");
}

/// A saved chart whose source never answers holds nothing at start: the wire
/// answers, and the chart says it is loading.
#[test]
fn a_start_waits_for_no_source() {
    let kernel = boot();
    let chart = Chart::new(&kernel);
    chart.on_fake();
    let silent = json!(format!("equity:{}", generative::drift::SILENT));
    chart.ok("chart/set_symbol", &json!({ "symbol": silent }));
    let kernel = boot_in(indicators::quit(kernel));
    let view = Chart::new(&kernel).view();
    assert_eq!(
        (&view["symbol"], &view["loading"], &view["error"]),
        (&silent, &json!(true), &Value::Null),
        "{view}"
    );
}
