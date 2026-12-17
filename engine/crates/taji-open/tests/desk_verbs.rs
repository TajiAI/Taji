//! Desk verbs against a headless kernel whose one desk opens on SIMQ 5m, over
//! a store this test seeds with synthetic SIMQ bars: a switch loads the new desk's charts. A Desk's written indicator draws beside the
//! built-in, faults past the fixture, and comes back after a relaunch.
//! An MA of OBV, a 1h RSI on 5m and a session VWAP each held to the
//! test's own reference, and an alert reading the chart's own instance.
//! SAR's crosses, MACD's four colours, Ichimoku's forward cloud, a
//! written zig-zag's legs and dashboard's table, a style edit and visibility.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use arrow::array::{
    Array, Decimal128Array, Float64Array, PrimitiveArray, TimestampMicrosecondArray,
};
use arrow::datatypes::{ArrowPrimitiveType, Float64Type, UInt8Type, UInt32Type};
use arrow::record_batch::RecordBatch;
use serde_json::{Value, json};
use taji_brokerage::calendar::{self, SessionCalendar};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;
mod seed;

use kernel::Kernel;

fn boot() -> Kernel {
    boot_in(tempfile::tempdir().unwrap())
}

/// The kernel on `root`, its one desk laid on SIMQ 5m over the seeded store.
fn boot_in(root: tempfile::TempDir) -> Kernel {
    seed::lay(&root.path().join("store"));
    Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            command
                .env("TAJI_SYMBOL", format!("equity:{}", seed::SYMBOL))
                .env("TAJI_TIMEFRAME", "5m");
        },
        |kernel| {
            kernel
                .get("desks")
                .as_array()
                .is_some_and(|d| !d.is_empty())
        },
    )
}

/// One binding's `get/indicators` answer: the schema's metadata, each row's
/// `start_dt` in microseconds and one column's values.
#[derive(Default)]
struct Drawn {
    meta: HashMap<String, String>,
    times: Vec<i64>,
    values: Vec<Option<f64>>,
    batches: Vec<RecordBatch>,
}

impl Drawn {
    fn names(&self) -> Vec<&str> {
        self.batches.first().map_or_else(Vec::new, |b| {
            b.schema_ref()
                .fields()
                .iter()
                .map(|f| f.name().as_str())
                .collect()
        })
    }

    /// Field `name`'s metadata `key`.
    fn field(&self, name: &str, key: &str) -> Option<&str> {
        let field = self
            .batches
            .first()?
            .schema_ref()
            .field_with_name(name)
            .ok()?;
        field.metadata().get(key).map(String::as_str)
    }

    /// Schema metadata `key` as JSON; null when absent.
    fn json(&self, key: &str) -> Value {
        self.meta
            .get(key)
            .map_or(Value::Null, |text| serde_json::from_str(text).unwrap())
    }

    /// Column `name`'s values across the batches.
    fn column<T: ArrowPrimitiveType>(&self, name: &str) -> Vec<Option<T::Native>> {
        let mut out = Vec::new();
        for batch in &self.batches {
            let column = batch
                .column_by_name(name)
                .unwrap_or_else(|| panic!("no {name}"));
            out.extend(column.as_any().downcast_ref::<PrimitiveArray<T>>().unwrap());
        }
        out
    }
}

impl Kernel {
    /// The answer's status and body; status 0 for no answer.
    fn fetch(&self, method: &str, path: &str, body: &str) -> (u16, Vec<u8>) {
        self.ask(method, path, body).unwrap_or_default()
    }

    fn send(&self, method: &str, path: &str, body: &str) -> Value {
        serde_json::from_slice(&self.fetch(method, path, body).1).unwrap_or(Value::Null)
    }

    /// `get/indicators` for `binding` on `chart` with `column`'s values; empty for a refusal.
    fn indicator(&self, chart: &str, binding: &str, column: &str) -> Drawn {
        let (_, body) = self.fetch(
            "GET",
            &format!("/get/indicators?chart={chart}&binding={binding}"),
            "",
        );
        let Ok(reader) = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None) else {
            return Drawn::default();
        };
        let mut drawn = Drawn {
            meta: reader.schema().metadata().clone().into(),
            ..Drawn::default()
        };
        for batch in reader.flatten() {
            let times = batch.column(0).as_any();
            let times = times.downcast_ref::<TimestampMicrosecondArray>().unwrap();
            drawn.times.extend(times.values().iter());
            if let Some(values) = batch.column_by_name(column) {
                let values = values.as_any().downcast_ref::<Float64Array>().unwrap();
                drawn.values.extend(values.iter());
            }
            drawn.batches.push(batch);
        }
        drawn
    }

    /// The rows `get/indicators` holds for `binding` on `chart`; 0 for a refusal.
    fn indicator_rows(&self, chart: &str, binding: &str) -> usize {
        self.indicator(chart, binding, "").times.len()
    }

    /// `get/indicators` once `ready` holds, or at [`kernel::HANG`].
    fn indicator_when(
        &self,
        chart: &str,
        binding: &str,
        column: &str,
        ready: impl Fn(&Drawn) -> bool,
    ) -> Drawn {
        let deadline = Instant::now() + kernel::HANG;
        loop {
            let drawn = self.indicator(chart, binding, column);
            if ready(&drawn) || Instant::now() > deadline {
                return drawn;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// The binding `add_indicator` minted on `chart` for `definition`.
    fn bind(&self, chart: &str, definition: &str, params: &Value) -> String {
        let body = json!({ "definition": definition, "params": params });
        let added = self.verb(&format!("{chart}/add_indicator"), &body.to_string());
        let node = added["node"].as_str().unwrap_or_else(|| panic!("{added}"));
        assert!(node.contains("/indicators/"), "{added}");
        node.rsplit('/').next().unwrap().to_string()
    }

    fn write_indicator(&self, desk: &str, name: &str, source: &str) -> (u16, Value) {
        let body = json!({ "name": name, "source": source });
        let (status, answer) = self.fetch(
            "POST",
            &format!("/verb/desk/{desk}/indicators/write"),
            &body.to_string(),
        );
        (
            status,
            serde_json::from_slice(&answer).unwrap_or(Value::Null),
        )
    }

    /// `ui/quit`, then a kernel on the same dirs.
    fn relaunch(mut self) -> Kernel {
        self.verb("ui/quit", "");
        let deadline = Instant::now() + kernel::HANG;
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the kernel never quit");
            std::thread::sleep(Duration::from_millis(100));
        }
        let root = std::mem::replace(&mut self.root, tempfile::tempdir().unwrap());
        drop(self);
        boot_in(root)
    }

    fn get(&self, node: &str) -> Value {
        self.send("GET", &format!("/read/{node}"), "")
    }

    fn verb(&self, node: &str, body: &str) -> Value {
        self.send("POST", &format!("/verb/{node}"), body)
    }
}

#[test]
fn a_switch_loads_the_new_desk_s_chart_panes() {
    let kernel = boot();
    let (first, _) = active_chart(&kernel);
    let made = kernel.verb("desks/new", r#"{"name":"second"}"#);
    let id = made["desk"]
        .as_str()
        .unwrap_or_else(|| panic!("{made}"))
        .to_string();
    kernel.verb(&format!("desk/{first}/switch"), "{}");
    kernel.verb(&format!("desk/{id}/switch"), "{}");
    assert_eq!(active_chart(&kernel).0, id);
    let chart = format!("desk/{id}/chart");
    let bound = kernel.get(&format!("{chart}/indicators"));
    let volume = bound
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["definition"]["id"] == "volume@1")
        .unwrap_or_else(|| panic!("{chart} binds volume@1: {bound}"))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + kernel::HANG;
    let rows = loop {
        let rows = kernel.indicator_rows(&chart, &volume);
        if rows > 0 || Instant::now() > deadline {
            break rows;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(rows > 0, "{chart}: no Volume rows");
}

const RSI_RS: &str = include_str!("../../taji-script/examples/rsi.rs");
/// The last bar of `taji_script::fixture()`, the write's fixture: a fault past it never trips the write.
const FIXTURE_END: i64 = 1_707_525_900;

/// The active Desk's id and its first chart pane.
fn active_chart(kernel: &Kernel) -> (String, String) {
    let desks = kernel.get("desks");
    let desk = desks
        .as_array()
        .unwrap()
        .iter()
        .find(|desk| desk["active"] == true)
        .unwrap_or_else(|| panic!("no active desk: {desks}"));
    let id = desk["id"].as_str().unwrap().to_string();
    let chart = format!("desk/{id}/chart/1");
    (id, chart)
}

/// `next` plots the close as `v`, and runs `body` first.
fn script(body: &str) -> String {
    format!(
        r#"use taji::*;

#[derive(Clone)]
pub struct X {{
    v: Plot,
}}

impl Indicator for X {{
    const NAME: &'static str = "x";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        X {{ v: d.plot("v", Kind::Line) }}
    }}
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {{
        {body}
        out.set(self.v, bar.close);
    }}
}}

taji::export!(X);
"#
    )
}

#[test]
fn a_written_rsi_draws_as_the_builtin_and_survives_a_relaunch() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (status, body) = kernel.write_indicator(&desk, "rsi_ts", RSI_RS);
    assert_eq!(
        (status, &body["definition"]),
        (200, &json!("rsi_ts@1")),
        "{body}"
    );

    let defaults = kernel.get("catalog/indicator/rsi")["indicator"]["defaults"].clone();
    let builtin = kernel.bind(&chart, "rsi", &defaults);
    let custom = kernel.bind(&chart, "rsi_ts", &json!({}));
    let drawn =
        |binding: &str| kernel.indicator_when(&chart, binding, "rsi", |d| !d.times.is_empty());
    let (want, got) = (drawn(&builtin), drawn(&custom));
    let last = *want.times.last().expect("built-in RSI rows");
    assert!(
        last / 1_000_000 > FIXTURE_END,
        "the chart's bars end at {last} µs, inside the fixture"
    );
    assert_eq!(got.meta["definition"], "rsi_ts@1");
    assert_eq!(got.times, want.times);
    assert!(
        want.values.iter().flatten().count() > 100,
        "too few RSI values"
    );
    for (i, (g, w)) in got.values.iter().zip(&want.values).enumerate() {
        let near = match (g, w) {
            (Some(g), Some(w)) => (g - w).abs() <= 1e-9 * g.abs().max(w.abs()),
            (g, w) => g == w,
        };
        assert!(near, "row {i}: rsi_ts {g:?}, rsi {w:?}");
    }

    let v2 = RSI_RS.replace("\"length\", 14", "\"length\", 7");
    let (status, body) = kernel.write_indicator(&desk, "rsi_ts", &v2);
    assert_eq!(
        (status, &body["definition"]),
        (200, &json!("rsi_ts@2")),
        "{body}"
    );
    let redrawn = kernel.indicator(&chart, &custom, "rsi");
    assert_eq!(redrawn.meta["definition"], "rsi_ts@2");
    assert_eq!(redrawn.times, got.times);
    assert_ne!(redrawn.values, got.values);

    let kernel = kernel.relaunch();
    let back = kernel.indicator_when(&chart, &custom, "rsi", |d| !d.times.is_empty());
    assert_eq!(
        back.meta.get("definition").map(String::as_str),
        Some("rsi_ts@2")
    );
    assert_eq!(back.values, redrawn.values);
}

#[test]
fn a_written_indicator_faults_past_the_fixture_and_inside_it_is_refused() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let faulted = |name: &str, body: &str| {
        let (status, answer) = kernel.write_indicator(&desk, name, &script(body));
        assert_eq!(status, 200, "{name}: {answer}");
        let binding = kernel.bind(&chart, name, &json!({}));
        kernel.indicator_when(&chart, &binding, "v", |d| d.meta.contains_key("fault"))
    };

    let spun = faulted(
        "spin",
        &format!("if bar.time > {FIXTURE_END} {{ loop {{}} }}"),
    );
    let fault = spun.json("fault");
    assert_eq!(fault["kind"], "budget", "{fault}");
    assert!(
        fault["message"]
            .as_str()
            .is_some_and(|m| m.starts_with("ran past its budget (25,000 fuel a bar")),
        "{fault}"
    );
    assert!(
        fault["at"].as_i64().is_some_and(|at| at > FIXTURE_END),
        "{fault}"
    );
    assert!(spun.times.is_empty());
    assert!(kernel.get("desks").is_array());

    let threw = faulted(
        "late",
        &format!("if bar.time > {FIXTURE_END} {{ panic!(\"late\"); }}"),
    );
    let fault = threw.json("fault");
    assert_eq!(
        (&fault["kind"], &fault["message"]),
        (&json!("threw"), &json!("late")),
        "{fault}"
    );

    let early = script("if bar.time >= 1705680000 { panic!(\"early\"); }");
    let (status, body) = kernel.write_indicator(&desk, "early", &early);
    assert_eq!((status, &body["error"]), (422, &json!("check")), "{body}");
    let fault = body["report"]["fault"].as_str().unwrap_or_default();
    assert!(
        fault.starts_with("threw at 2024-01-19T16:00:00Z: early"),
        "{body}"
    );
}

const MA_SRC_RS: &str = include_str!("../../taji-script/examples/ma_src.rs");

/// One `get/bars` row: its open in UTC seconds and its prices.
struct Row {
    time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

impl Kernel {
    /// `symbol`'s `get/bars` at `tf` on the extended session, the one an
    /// intraday equity's chart reads, over the span the store holds of its 1m bars.
    fn bars(&self, symbol: &str, tf: &str) -> Vec<Row> {
        let held = self.send("GET", &format!("/held?product=bars&symbols={symbol}"), "");
        let span = held
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["timeframe"] == "1m"))
            .unwrap_or_else(|| panic!("no 1m bars held: {held}"))["spans"][0]
            .clone();
        let path = format!(
            "/get/bars?symbols={symbol}&timeframe={tf}&session=extended&from={}&to={}",
            span["from"], span["to"]
        );
        let (status, body) = self.fetch("GET", &path, "");
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
        let mut rows = Vec::new();
        for batch in reader.flatten() {
            let times = batch.column_by_name("start_dt").unwrap().as_any();
            let times = times.downcast_ref::<TimestampMicrosecondArray>().unwrap();
            let price = |name: &str, i: usize| -> f64 {
                let column = batch.column_by_name(name).unwrap().as_any();
                let column = column.downcast_ref::<Decimal128Array>().unwrap();
                column.value_as_string(i).parse().unwrap()
            };
            for i in 0..batch.num_rows() {
                rows.push(Row {
                    time: times.value(i) / 1_000_000,
                    open: price("open", i),
                    high: price("high", i),
                    low: price("low", i),
                    close: price("close", i),
                });
            }
        }
        rows
    }

    /// Asserts `definition`'s catalog row takes `params` and draws `plots`.
    fn takes(&self, definition: &str, params: &[&str], plots: &[&str]) {
        let row = self.get(&format!("catalog/indicator/{definition}"));
        for param in params {
            assert!(
                row["schema"]["properties"].get(param).is_some(),
                "{definition} takes no {param}: {}",
                row["schema"]
            );
        }
        for plot in plots {
            assert!(
                row["indicator"]["plots"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == *plot),
                "{definition} draws no {plot}: {}",
                row["indicator"]["plots"]
            );
        }
    }

    /// Writes the Desk custom `name` and asserts its check drew `plot`.
    fn write_custom(&self, desk: &str, name: &str, source: &str, plot: &str) {
        let (status, body) = self.write_indicator(desk, name, source);
        assert_eq!(
            (status, &body["definition"]),
            (200, &json!(format!("{name}@1"))),
            "{body}"
        );
        assert!(
            body["report"]["plots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == plot),
            "{body}"
        );
    }
}

/// The active chart's symbol, asserted on a 5m chart with a session calendar.
fn chart_symbol(kernel: &Kernel, chart: &str) -> (String, SessionCalendar) {
    let view = kernel.get(chart)["view"].clone();
    assert_eq!(view["timeframe"], "5m", "{view}");
    let symbol = view["symbol"].as_str().unwrap().to_string();
    let cal = SessionCalendar::of_symbol(&symbol)
        .unwrap_or_else(|| panic!("{symbol} has no session calendar"));
    (symbol, cal)
}

/// `name`'s stream with `params`, fed `src` bar by bar, every bar closed.
fn stream(name: &str, params: &Value, src: &[f64]) -> Vec<f64> {
    let def = taji_indicators::defs::by_name(name).unwrap();
    let mut step = (def.make)(params).unwrap();
    src.iter()
        .map(|&v| {
            let bar = taji_indicators::stream::Bar {
                close: v,
                ..Default::default()
            };
            step.next(&bar, v);
            step.commit();
            step.outputs()[0]
        })
        .collect()
}

fn bitwise(got: &[Option<f64>], want: &[Option<f64>]) {
    assert_eq!(got.len(), want.len());
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_eq!(
            g.map(f64::to_bits),
            w.map(f64::to_bits),
            "row {i}: {g:?} vs {w:?}"
        );
    }
}

/// Each row of `got` within `rel` of `want`'s, a null where `want` is NaN.
fn near(got: &[Option<f64>], want: &[f64], rel: f64) {
    assert_eq!(got.len(), want.len());
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let ok = match g {
            Some(g) => (g - w).abs() <= rel * g.abs().max(w.abs()),
            None => w.is_nan(),
        };
        assert!(ok, "row {i}: {g:?} vs {w}");
    }
}

fn filled(drawn: &Drawn) -> bool {
    drawn.values.iter().flatten().count() > 50
}

#[test]
fn an_ma_of_obv_is_the_custom_ma_of_its_plot_and_a_stream_over_it() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (symbol, _) = chart_symbol(&kernel, &chart);
    assert!(kernel.bars(&symbol, "5m").len() >= 300);
    kernel.takes("obv", &[], &["obv"]);
    kernel.takes("sma", &["period", "source"], &["sma"]);
    let obv = kernel.bind(
        &chart,
        "obv",
        &kernel.get("catalog/indicator/obv")["indicator"]["defaults"],
    );
    let src = json!({"binding": obv, "plot": "obv"});
    let builtin = kernel.bind(&chart, "sma", &json!({"period": 9, "source": src}));
    kernel.write_custom(&desk, "ma_src", MA_SRC_RS, "ma");
    let custom = kernel.bind(&chart, "ma_src", &json!({"src": src, "length": 9}));

    let obv = kernel.indicator_when(&chart, &obv, "obv", filled);
    let want = kernel.indicator_when(&chart, &builtin, "sma", filled);
    let got = kernel.indicator_when(&chart, &custom, "ma", filled);
    assert!(filled(&want), "{:?}", want.meta);
    assert_eq!(want.times, obv.times);
    assert_eq!(got.times, want.times);
    bitwise(&got.values, &want.values);
    let src: Vec<f64> = obv.values.iter().map(|v| v.unwrap_or(f64::NAN)).collect();
    let reference = stream("sma", &json!({"period": 9}), &src);
    near(&want.values, &reference, 1e-9);
    near(&got.values, &reference, 1e-9);
}

#[test]
fn a_session_vwap_and_its_bands_reset_on_each_trade_date() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    let (symbol, cal) = chart_symbol(&kernel, &chart);
    kernel.takes(
        "vwap",
        &["anchor", "band_1"],
        &["vwap", "upper_1", "lower_1"],
    );
    let mut params = kernel.get("catalog/indicator/vwap")["indicator"]["defaults"].clone();
    params["anchor"] = json!("session");
    let vwap = kernel.bind(&chart, "vwap", &params);
    let drawn = kernel.indicator_when(&chart, &vwap, "vwap", filled);
    let upper = kernel.indicator(&chart, &vwap, "upper_1");
    let lower = kernel.indicator(&chart, &vwap, "lower_1");
    assert_eq!(upper.times, drawn.times);
    assert_eq!(lower.times, drawn.times);
    let bars: HashMap<i64, Row> = kernel
        .bars(&symbol, "5m")
        .into_iter()
        .map(|row| (row.time, row))
        .collect();
    let times: Vec<i64> = drawn.times.iter().map(|t| t / 1_000_000).collect();
    let date = |time: i64| calendar::trade_date(cal, time * 1_000_000);

    // The origin bar opens a period, mid-session or not. A VWAP resetting on every bar passes the
    // resets alone; inside a session it moves off hlc3.
    let (mut resets, mut inside) = (0, 0);
    for i in 0..times.len() {
        let bar = &bars[&times[i]];
        let hlc3 = (bar.high + bar.low + bar.close) / 3.0;
        if i > 0 && date(times[i]) == date(times[i - 1]) {
            inside +=
                usize::from(drawn.values[i].is_some_and(|v| (v - hlc3).abs() > 1e-12 * hlc3.abs()));
            continue;
        }
        resets += 1;
        let v = drawn.values[i].unwrap_or_else(|| panic!("row {i}: no vwap"));
        assert!(
            (v - hlc3).abs() <= 1e-12 * hlc3.abs(),
            "row {i}: {v} vs hlc3 {hlc3}"
        );
        for band in [&upper, &lower] {
            let b = band.values[i].unwrap_or_else(|| panic!("row {i}: no band"));
            // The formula's float residue, √ε·|v|.
            assert!((b - v).abs() <= 1e-7 * v.abs(), "row {i}: band {b} vs {v}");
        }
    }
    assert!(resets >= 20, "{resets} session starts");
    assert!(
        inside >= 20,
        "{inside} rows inside a session off their hlc3"
    );
}

#[test]
fn an_alert_on_a_pinned_macd_reads_the_charts_instance() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (symbol, _) = chart_symbol(&kernel, &chart);
    kernel.takes("macd", &[], &["hist"]);
    let macd = kernel.bind(
        &chart,
        "macd",
        &kernel.get("catalog/indicator/macd")["indicator"]["defaults"],
    );
    let bound = kernel.get(&format!("{chart}/indicators"));
    let params = bound
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == macd.as_str())
        .unwrap_or_else(|| panic!("{bound}"))["definition"]["params"]
        .clone();
    let hist = kernel.indicator_when(&chart, &macd, "hist", filled);
    let last = hist.values.last().copied().flatten().expect("a last hist");

    let body = json!({"symbol": symbol, "when": "crosses", "price": 0, "interval": "5m",
        "of": {"indicator": {"name": "macd", "params": params, "plot": "hist"}}});
    let added = kernel.verb(&format!("desk/{desk}/watches/add"), &body.to_string());
    let id = added["id"].as_str().unwrap_or_else(|| panic!("{added}"));
    let deadline = Instant::now() + kernel::HANG;
    let row = loop {
        let row = kernel.get(&format!("desk/{desk}/watches/{id}"));
        if !row["of_value"].is_null() || Instant::now() > deadline {
            break row;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(row["of"]["indicator"]["name"], "macd@1", "{row}");
    let value = row["of_value"].as_f64().unwrap_or_else(|| panic!("{row}"));
    assert_eq!(
        value.to_bits(),
        last.to_bits(),
        "of_value {value}, last hist {last}"
    );
}

const MACD_COLORS_RS: &str = include_str!("../../taji-script/examples/macd_colors.rs");
const ZIGZAG_RS: &str = include_str!("../../taji-script/examples/zigzag.rs");
const DASHBOARD_RS: &str = include_str!("../../taji-script/examples/dashboard.rs");
const EVERY_KIND_RS: &str = include_str!("../../taji-script/examples/every_kind.rs");
const GRADIENT_RS: &str = include_str!("../../taji-script/examples/gradient.rs");

// Comparisons within 1e-10, written here rather than read off `Paint::slot`.
fn ge(a: f64, b: f64) -> bool {
    a > b || (a - b).abs() <= 1e-10
}
fn gt(a: f64, b: f64) -> bool {
    a > b && (a - b).abs() > 1e-10
}
fn lt(a: f64, b: f64) -> bool {
    a < b && (a - b).abs() > 1e-10
}

impl Kernel {
    /// `binding`'s params on `chart` replaced by `params`.
    fn update(&self, chart: &str, binding: &str, params: &Value) {
        let body = json!({ "id": binding, "params": params });
        let answer = self.verb(&format!("{chart}/update_indicator"), &body.to_string());
        assert!(answer["node"].is_string(), "{answer}");
    }

    /// The chart symbol's 5m bars by open time in UTC seconds.
    fn bars_by_time(&self, chart: &str) -> HashMap<i64, Row> {
        let (symbol, _) = chart_symbol(self, chart);
        self.bars(&symbol, "5m")
            .into_iter()
            .map(|row| (row.time, row))
            .collect()
    }
}

/// `name`'s stream with `params` over `rows`' highs, lows and closes, every bar
/// closed; NaN served as null.
fn stream_rows(name: &str, params: &Value, rows: &[&Row]) -> Vec<Option<f64>> {
    let def = taji_indicators::defs::by_name(name).unwrap();
    let mut step = (def.make)(params).unwrap();
    rows.iter()
        .map(|row| {
            let bar = taji_indicators::stream::Bar {
                time: row.time,
                high: row.high,
                low: row.low,
                close: row.close,
                ..Default::default()
            };
            step.next(&bar, row.close);
            step.commit();
            Some(step.outputs()[0]).filter(|v| !v.is_nan())
        })
        .collect()
}

#[test]
fn a_script_draws_every_kind_and_two_fills_and_aroon_osc_paints_its_line_by_sign() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (status, body) = kernel.write_indicator(&desk, "every_kind", EVERY_KIND_RS);
    assert_eq!(status, 200, "{body}");
    let every = kernel.bind(&chart, "every_kind", &json!({}));
    let drawn = kernel.indicator_when(&chart, &every, "close", filled);
    assert!(filled(&drawn), "{:?}", drawn.meta);
    let kinds: Vec<(&str, &str)> = drawn.names()[1..24]
        .iter()
        .map(|n| (*n, drawn.field(n, "kind").unwrap()))
        .collect();
    let want = [
        ("close", "line"),
        ("high_br", "line_breaks"),
        ("open_step", "step"),
        ("low_step", "step_breaks"),
        ("mid_step", "step_diamonds"),
        ("range", "histogram"),
        ("high_x", "cross"),
        ("low_area", "area"),
        ("low_area_br", "area_breaks"),
        ("body", "columns"),
        ("mid", "circles"),
        ("mark", "char"),
        ("move", "arrow"),
        ("candle.open", "candle"),
        ("candle.high", "candle"),
        ("candle.low", "candle"),
        ("candle.close", "candle"),
        ("ohlc.open", "bar"),
        ("ohlc.high", "bar"),
        ("ohlc.low", "bar"),
        ("ohlc.close", "bar"),
        ("bg", "bgcolor"),
        ("tint", "barcolor"),
    ];
    assert_eq!(kinds, want);
    assert_eq!(
        &drawn.names()[24..],
        [
            "close:color",
            "mark:color",
            "move:color",
            "candle.open:color",
            "bg:color",
            "tint:color",
            "fill:0"
        ]
    );
    assert_eq!(drawn.field("candle.high", "title"), Some("candle high"));
    assert_eq!(
        (drawn.field("mark", "char"), drawn.field("mark", "at")),
        (Some("▲"), Some("below"))
    );
    let fills = drawn.json("fills");
    assert_eq!(fills[0]["between"], json!({"plots": [0, 2]}), "{fills}");
    assert_eq!(fills[0]["colors"], json!(["#26a69a", "#ef5350"]), "{fills}");
    assert_eq!(fills[0]["alpha"], json!(0.2), "{fills}");
    assert_eq!(fills[1]["between"], json!({"plot_at": [7, 0.0]}), "{fills}");
    assert_eq!(fills[1]["colors"], json!(["#2962ff"]), "{fills}");
    let bars = kernel.bars_by_time(&chart);
    let rows: Vec<&Row> = drawn
        .times
        .iter()
        .map(|t| &bars[&(t / 1_000_000)])
        .collect();
    let served = |name: &str| drawn.column::<Float64Type>(name);
    let of = |f: fn(&Row) -> f64| rows.iter().map(|r| Some(f(r))).collect::<Vec<_>>();
    bitwise(&served("candle.open"), &of(|r| r.open));
    bitwise(&served("candle.high"), &of(|r| r.high));
    bitwise(&served("ohlc.low"), &of(|r| r.low));
    bitwise(&served("ohlc.close"), &of(|r| r.close));
    bitwise(&served("mark"), &of(|r| r.low));
    bitwise(&served("move"), &of(|r| r.close - r.open));
    let slot: Vec<Option<u8>> = rows
        .iter()
        .map(|r| Some(u8::from(r.close < r.open)))
        .collect();
    for name in [
        "close:color",
        "mark:color",
        "move:color",
        "candle.open:color",
        "bg:color",
        "fill:0",
    ] {
        assert_eq!(drawn.column::<UInt8Type>(name), slot, "{name}");
    }
    // A bar the barcolor leaves na serves no slot.
    let tint: Vec<Option<u8>> = rows
        .iter()
        .map(|r| (r.close >= r.open).then_some(0))
        .collect();
    assert_eq!(drawn.column::<UInt8Type>("tint:color"), tint);
    assert!(slot.contains(&Some(0)) && slot.contains(&Some(1)));

    let defaults = kernel.get("catalog/indicator/aroon_osc")["indicator"]["defaults"].clone();
    let aroon = kernel.bind(&chart, "aroon_osc", &defaults);
    let drawn = kernel.indicator_when(&chart, &aroon, "osc", filled);
    assert_eq!(drawn.field("osc", "kind"), Some("line"));
    let colors: Value = serde_json::from_str(drawn.field("osc", "colors").unwrap()).unwrap();
    assert_eq!(colors, json!(["#4caf50", "#ff5252"]));
    let want: Vec<Option<u8>> = drawn
        .values
        .iter()
        .map(|v| v.map(|v| u8::from(!ge(v, 0.0))))
        .collect();
    assert_eq!(drawn.column::<UInt8Type>("osc:color"), want);
    assert_eq!(drawn.column::<UInt8Type>("fill:0"), want);
    assert!(want.contains(&Some(0)) && want.contains(&Some(1)));
}

#[test]
fn a_written_gradient_serves_its_colours_as_rgba_exact_at_the_ends_midway_and_beyond() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (status, body) = kernel.write_indicator(&desk, "gradient", GRADIENT_RS);
    assert_eq!(status, 200, "{body}");
    let gradient = kernel.bind(&chart, "gradient", &json!({}));
    let drawn = kernel.indicator_when(&chart, &gradient, "pos", filled);
    assert!(filled(&drawn), "{:?}", drawn.meta);
    assert_eq!(
        drawn.names(),
        [
            "start_dt",
            "pos",
            "move",
            "pos:color",
            "move:color",
            "fill:0"
        ]
    );
    for name in ["pos", "move"] {
        assert_eq!(drawn.field(name, "computed"), Some("true"), "{name}");
        assert_eq!(drawn.field(name, "colors"), None, "{name}");
    }
    assert_eq!(drawn.field("move", "color"), Some("#2962ff"));
    let fills = drawn.json("fills");
    assert_eq!(fills[0]["computed"], json!(true), "{fills}");
    // The gradient's colour at each `pos`: red at and below 0, midway at 1, half-clear blue at and above 2.
    let at = |pos: f64| match pos as i64 {
        -1 | 0 => 0xff00_00ff_u32,
        1 => 0xa900_55bf,
        _ => 0x0000_ff80,
    };
    let want: Vec<Option<u32>> = drawn.values.iter().map(|v| Some(at(v.unwrap()))).collect();
    assert_eq!(drawn.column::<UInt32Type>("pos:color"), want);
    assert_eq!(drawn.column::<UInt32Type>("move:color"), want);
    let under: Vec<Option<u32>> = want.iter().map(|c| c.map(|c| c & !0xff | 0x33)).collect();
    assert_eq!(drawn.column::<UInt32Type>("fill:0"), under);
    for pos in [-1.0, 0.0, 1.0, 2.0, 3.0] {
        assert!(drawn.values.contains(&Some(pos)), "{pos}");
    }
}

#[test]
fn parabolic_sar_is_one_cross_column_equal_to_its_stream_over_the_served_bars() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    let params = kernel.get("catalog/indicator/parabolic_sar")["indicator"]["defaults"].clone();
    let sar = kernel.bind(&chart, "parabolic_sar", &params);
    let drawn = kernel.indicator_when(&chart, &sar, "sar", filled);
    assert!(filled(&drawn), "{:?}", drawn.meta);
    assert_eq!(drawn.names(), ["start_dt", "sar"]);
    assert_eq!(drawn.field("sar", "kind"), Some("cross"));
    let bars = kernel.bars_by_time(&chart);
    let rows: Vec<&Row> = drawn
        .times
        .iter()
        .map(|t| {
            bars.get(&(t / 1_000_000))
                .unwrap_or_else(|| panic!("no bar at {t}"))
        })
        .collect();
    bitwise(&drawn.values, &stream_rows("parabolic_sar", &params, &rows));
}

#[test]
fn macd_paints_four_colours_by_the_rule_a_script_paints_alike_and_a_style_recomputes_nothing() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let defaults = kernel.get("catalog/indicator/macd")["indicator"]["defaults"].clone();
    let macd = kernel.bind(&chart, "macd", &defaults);
    let drawn = kernel.indicator_when(&chart, &macd, "hist", filled);
    assert!(filled(&drawn), "{:?}", drawn.meta);
    assert_eq!(drawn.field("hist", "kind"), Some("columns"));
    let colors: Value = serde_json::from_str(drawn.field("hist", "colors").unwrap()).unwrap();
    assert_eq!(
        colors,
        json!(["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"]),
        "{colors}"
    );
    let levels = drawn.json("levels");
    assert_eq!(levels.as_array().map(Vec::len), Some(1), "{levels}");
    assert_eq!(levels[0]["value"].as_f64(), Some(0.0), "{levels}");
    assert_eq!(levels[0]["color"], "#787b8680", "{levels}");
    assert_eq!(drawn.field("hist:color", "of"), Some("hist"));
    let hist = drawn.column::<Float64Type>("hist");
    let slots = drawn.column::<UInt8Type>("hist:color");
    assert_eq!(slots.len(), hist.len());
    for (i, (&slot, &v)) in slots.iter().zip(&hist).enumerate() {
        let want = v.map(|v| {
            let rising = i
                .checked_sub(1)
                .and_then(|j| hist[j])
                .is_some_and(|prev| lt(prev, v));
            u8::from(!ge(v, 0.0)) * 2 + u8::from(!rising)
        });
        assert_eq!(slot, want, "row {i}: hist {v:?}");
    }
    assert!(
        (0..4).all(|s| slots.contains(&Some(s))),
        "not every colour drawn"
    );

    let (status, body) = kernel.write_indicator(&desk, "macd_colors", MACD_COLORS_RS);
    assert_eq!(status, 200, "{body}");
    let custom = kernel.bind(&chart, "macd_colors", &json!({}));
    let script = kernel.indicator_when(&chart, &custom, "hist", filled);
    assert_eq!(script.times, drawn.times);
    let got = script.column::<UInt8Type>("hist:color");
    for (i, (g, w)) in got.iter().zip(&slots).enumerate() {
        assert_eq!(g, w, "row {i}: macd_colors {g:?}, macd {w:?}");
    }
    assert_eq!(got.len(), slots.len());

    let mut styled = defaults.clone();
    styled["style"] = json!({
        "plots": {
            "macd": {"color": "#AABBCC", "width": 3},
            "hist": {"kind": "histogram"},
            "signal": {"visible": false},
        },
        "precision": 2,
    });
    kernel.update(&chart, &macd, &styled);
    let restyled = kernel.indicator_when(&chart, &macd, "hist", |d| {
        d.meta.get("precision").is_some_and(|p| p == "2")
    });
    assert_eq!(
        restyled.meta.get("precision").map(String::as_str),
        Some("2")
    );
    assert_eq!(restyled.field("macd", "color"), Some("#aabbcc"));
    assert_eq!(restyled.field("macd", "width"), Some("3"));
    assert_eq!(restyled.field("hist", "kind"), Some("histogram"));
    assert_eq!(restyled.field("signal", "visible"), Some("false"));
    assert_eq!(restyled.times, drawn.times);
    assert_eq!(restyled.names(), drawn.names());
    assert_eq!(
        restyled.column::<UInt8Type>("hist:color"),
        drawn.column::<UInt8Type>("hist:color")
    );
    for column in ["macd", "signal", "hist"] {
        bitwise(
            &restyled.column::<Float64Type>(column),
            &drawn.column::<Float64Type>(column),
        );
    }
}

#[test]
fn ichimoku_shifts_its_spans_by_displacement_less_one_and_paints_its_cloud_by_the_rule() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    let defaults = kernel.get("catalog/indicator/ichimoku")["indicator"]["defaults"].clone();
    assert_eq!(defaults["displacement"], 26, "{defaults}");
    let ichimoku = kernel.bind(&chart, "ichimoku", &defaults);
    let drawn = kernel.indicator_when(&chart, &ichimoku, "senkou_b", filled);
    assert!(filled(&drawn), "{:?}", drawn.meta);
    for (output, offset) in [
        ("tenkan", None),
        ("kijun", None),
        ("senkou_a", Some("25")),
        ("senkou_b", Some("25")),
        ("chikou", Some("-25")),
    ] {
        assert_eq!(drawn.field(output, "offset"), offset, "{output}");
    }
    let fills = drawn.json("fills");
    assert_eq!(fills[0]["title"], "Cloud Fill", "{fills}");
    assert_eq!(
        fills[0]["colors"].as_array().map(Vec::len),
        Some(2),
        "{fills}"
    );
    assert_eq!(fills[0]["alpha"], 0.1, "{fills}");
    assert_eq!(drawn.field("fill:0", "of"), Some("fill:0"));
    let (a, b) = (
        drawn.column::<Float64Type>("senkou_a"),
        drawn.column::<Float64Type>("senkou_b"),
    );
    let slots = drawn.column::<UInt8Type>("fill:0");
    assert_eq!(slots.len(), a.len());
    for (i, slot) in slots.iter().enumerate() {
        let want = a[i].zip(b[i]).map(|(a, b)| if gt(a, b) { 0 } else { 1 });
        assert_eq!(*slot, want, "row {i}: senkou {:?} {:?}", a[i], b[i]);
    }
    assert!(slots.contains(&Some(0)) && slots.contains(&Some(1)));
}

#[test]
fn a_written_zigzag_draws_legs_on_served_bars_through_no_plot_and_is_listed() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (symbol, _) = chart_symbol(&kernel, &chart);
    let (status, body) = kernel.write_indicator(&desk, "zigzag", ZIGZAG_RS);
    assert_eq!(status, 200, "{body}");
    let lines = |drawn: &Drawn| {
        drawn.json("drawings")["lines"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let mut deviation = 5.0;
    let (zigzag, drawn) = loop {
        let zigzag = kernel.bind(&chart, "zigzag", &json!({ "deviation": deviation }));
        let drawn = kernel.indicator_when(&chart, &zigzag, "", |d| !d.times.is_empty());
        assert!(!drawn.times.is_empty(), "{:?}", drawn.meta);
        if lines(&drawn).len() >= 3 || deviation < 0.01 {
            break (zigzag, drawn);
        }
        deviation /= 2.0;
    };
    let legs = lines(&drawn);
    println!("zigzag deviation {deviation}: {} lines", legs.len());
    assert!(legs.len() >= 3, "{:?}", drawn.meta);

    let macd = kernel.bind(
        &chart,
        "macd",
        &kernel.get("catalog/indicator/macd")["indicator"]["defaults"],
    );
    let served = kernel.indicator_when(&chart, &macd, "hist", filled).times;
    assert_eq!(drawn.names(), ["start_dt"]);
    assert_eq!(drawn.times, served, "a row per served bar");
    let bars = kernel.bars_by_time(&chart);
    let times: Vec<i64> = drawn.times.iter().map(|t| t / 1_000_000).collect();
    for (k, leg) in legs.iter().enumerate() {
        for (x, y) in [("x1", "y1"), ("x2", "y2")] {
            let x = leg[x].as_i64().unwrap_or_else(|| panic!("line {k}: {leg}"));
            let y = leg[y].as_f64().unwrap();
            assert!(times.contains(&x), "line {k}: {x} is no served start_dt");
            let bar = &bars[&x];
            assert!(
                y.to_bits() == bar.high.to_bits() || y.to_bits() == bar.low.to_bits(),
                "line {k}: {y} is neither {} nor {}",
                bar.high,
                bar.low
            );
        }
        if let Some(next) = legs.get(k + 1) {
            assert_eq!(
                (&leg["x2"], &leg["y2"]),
                (&next["x1"], &next["y1"]),
                "line {k}"
            );
        }
    }

    let row = kernel.get(&format!("{chart}/indicators/{zigzag}"));
    assert_eq!(row["series"], json!([]), "{row}");
    let alert = json!({"symbol": symbol, "when": "above", "price": 1,
        "of": {"indicator": {"name": "zigzag", "params": {}, "plot": "zigzag"}}});
    let (status, answer) = kernel.fetch(
        "POST",
        &format!("/verb/desk/{desk}/watches/add"),
        &alert.to_string(),
    );
    let answer = String::from_utf8_lossy(&answer);
    assert_eq!(status, 400, "{answer}");
    assert!(answer.contains("zigzag draws no plot"), "{answer}");

    let catalog = kernel.get(&format!("desk/{desk}/catalog"));
    let listed = catalog["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["indicator"]["name"] == "zigzag")
        .unwrap_or_else(|| panic!("no zigzag listed"));
    assert_eq!(listed["origin"], "yours", "{listed}");
    assert_eq!(listed["id"], "zigzag", "{listed}");
    assert!(
        listed["schema"]["properties"].get("deviation").is_some(),
        "{listed}"
    );
    let one = kernel.get(&format!("desk/{desk}/catalog/indicator/zigzag"));
    assert_eq!(one["id"], "zigzag", "{one}");
}

const DRAWINGS_PROBE_RS: &str = include_str!("../../taji-script/examples/drawings_probe.rs");
const RSI_MA_CROSS_RS: &str = include_str!("../../taji-script/examples/rsi_ma_cross.rs");

#[test]
fn a_written_script_serves_every_drawing_kind_by_bar_index_and_a_marker_its_shape() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (status, body) = kernel.write_indicator(&desk, "drawings_probe", DRAWINGS_PROBE_RS);
    assert_eq!(status, 200, "{body}");
    let probe = kernel.bind(&chart, "drawings_probe", &json!({}));
    let drawn = kernel.indicator_when(&chart, &probe, "bar_index", filled);
    let d = drawn.json("drawings");
    let times: Vec<i64> = drawn.times.iter().map(|t| t / 1_000_000).collect();
    let n = times.len();
    assert!(n > 31, "{n} rows");
    let count = |kind: &str| d[kind].as_array().map_or(0, Vec::len);
    assert_eq!(
        (
            count("lines"),
            count("labels"),
            count("boxes"),
            count("tables")
        ),
        (2, 12, 1, 0),
        "{d}"
    );
    assert!(count("polylines") >= 1, "{d}");
    let (last, step) = (times[n - 1], times[n - 1] - times[n - 2]);
    let mv = &d["lines"][0];
    assert_eq!(
        (&mv["style"], &mv["extend"]),
        (&json!("arrow_right"), &json!("right")),
        "{mv}"
    );
    assert_eq!(
        (&mv["x1"], &mv["x2"]),
        (&json!(times[n - 6]), &json!(last)),
        "{mv}"
    );
    assert_eq!(
        d["lines"][1]["x2"],
        json!(last + 10 * step),
        "ten bars ahead"
    );
    assert_eq!(d["labels"][0]["x"], json!(last), "{d}");
    assert_eq!(d["labels"][1]["x"], json!(last + 10 * step), "{d}");
    assert_eq!(
        (&d["lines"][1]["off"], &d["labels"][1]["off"], &d["last"]),
        (&json!({ "x2": 10 }), &json!({ "x": 10 }), &json!(last)),
        "the bars ahead, counted from the last bar"
    );
    let bx = &d["boxes"][0];
    assert_eq!(
        (&bx["left"], &bx["right"], &bx["extend"]),
        (&json!(times[n - 11]), &json!(last), &json!("right")),
        "{bx}"
    );
    for p in d["polylines"].as_array().unwrap() {
        let x = p["points"][0][0].as_i64().unwrap();
        assert!(times.contains(&x), "{p}");
    }

    let (status, body) = kernel.write_indicator(&desk, "rsi_ma_cross", RSI_MA_CROSS_RS);
    assert_eq!(status, 200, "{body}");
    let cross = kernel.bind(&chart, "rsi_ma_cross", &json!({}));
    let drawn = kernel.indicator_when(&chart, &cross, "rsi", filled);
    let up: Vec<Option<&str>> = ["kind", "shape", "at"]
        .iter()
        .map(|k| drawn.field("up", k))
        .collect();
    assert_eq!(up, [Some("marker"), Some("triangle-up"), Some("below")]);
}

#[test]
fn a_written_dashboard_draws_one_table_holding_the_builtin_rsi() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (status, body) = kernel.write_indicator(&desk, "dashboard", DASHBOARD_RS);
    assert_eq!(status, 200, "{body}");
    let dashboard = kernel.bind(&chart, "dashboard", &json!({}));
    let rsi = kernel.bind(
        &chart,
        "rsi",
        &kernel.get("catalog/indicator/rsi")["indicator"]["defaults"],
    );
    let drawn = kernel.indicator_when(&chart, &dashboard, "", |d| d.meta.contains_key("drawings"));
    let tables = drawn.json("drawings")["tables"].clone();
    assert_eq!(tables.as_array().map(Vec::len), Some(1), "{tables}");
    let table = &tables[0];
    assert_eq!(
        (&table["position"], &table["columns"], &table["rows"]),
        (&json!("top_right"), &json!(2), &json!(3)),
        "{table}"
    );
    let want = kernel.indicator_when(&chart, &rsi, "rsi", filled);
    assert_eq!(want.times, drawn.times);
    let last = want.values.last().copied().flatten().expect("a last rsi");
    let cell = table["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["row"] == 0 && c["column"] == 1)
        .unwrap_or_else(|| panic!("{table}"));
    assert_eq!(cell["text"], format!("{last:.2}"), "rsi {last}: {cell}");
}

#[test]
fn days_unticked_on_a_daily_chart_hide_the_interval_and_values_still_serve() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    kernel.verb(&format!("{chart}/set_timeframe"), r#"{"timeframe":"D"}"#);
    assert_eq!(kernel.get(&chart)["view"]["timeframe"], "D");
    let defaults = kernel.get("catalog/indicator/rsi")["indicator"]["defaults"].clone();
    let shown = kernel.bind(&chart, "rsi", &defaults);
    let mut params = defaults.clone();
    params["style"] = json!({"visibility": {"days": false}});
    let hidden = kernel.bind(&chart, "rsi", &params);
    let ready = |d: &Drawn| d.values.iter().flatten().count() > 10;
    // The chart's history fills in as it loads: compare two reads of one bar set.
    let deadline = Instant::now() + kernel::HANG;
    let (shown, hidden) = loop {
        let pair = (
            kernel.indicator(&chart, &shown, "rsi"),
            kernel.indicator(&chart, &hidden, "rsi"),
        );
        if ready(&pair.0) && ready(&pair.1) && pair.0.times == pair.1.times {
            break pair;
        }
        assert!(Instant::now() < deadline, "{:?}", pair.1.meta);
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(shown.json("show")["interval"], true, "{:?}", shown.meta);
    assert_eq!(hidden.json("show")["interval"], false, "{:?}", hidden.meta);
    bitwise(&hidden.values, &shown.values);
}

const ANCHORED_VWAP_RS: &str = include_str!("../../taji-script/examples/anchored_vwap.rs");

/// A written anchored VWAP (`d.time` with `confirm`, anchor `time`) is
/// refused at bind with `start` unset, naming it, and binds headless with it
/// set: NaN before the first served bar opening at or after it, hlc3 there,
/// then one period to the last bar.
#[test]
fn a_written_anchored_vwap_binds_with_its_time_set_and_is_refused_unset() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let (symbol, _) = chart_symbol(&kernel, &chart);
    kernel.write_custom(&desk, "anchored_vwap", ANCHORED_VWAP_RS, "vwap");
    let body = json!({"definition": "anchored_vwap", "params": {}}).to_string();
    let (status, answer) = kernel.fetch("POST", &format!("/verb/{chart}/add_indicator"), &body);
    let answer = String::from_utf8_lossy(&answer);
    assert_ne!(status, 200, "{answer}");
    assert!(answer.contains("set start: no default"), "{answer}");

    let close = kernel.bind(&chart, "sma", &json!({}));
    let times = kernel.indicator_when(&chart, &close, "sma", filled).times;
    let k = times.len() / 2;
    let start = times[k] / 1000 - 1;
    let anchored = kernel.bind(&chart, "anchored_vwap", &json!({"start": start}));
    let drawn = kernel.indicator_when(&chart, &anchored, "vwap", filled);
    assert_eq!(drawn.times, times);
    assert!(
        drawn.values[..k].iter().all(Option::is_none),
        "values before the anchor"
    );
    assert!(
        drawn.values[k..].iter().all(Option::is_some),
        "a gap after the anchor"
    );
    let bar = kernel
        .bars(&symbol, "5m")
        .into_iter()
        .find(|row| row.time == times[k] / 1_000_000)
        .expect("the anchor's bar");
    let hlc3 = (bar.high + bar.low + bar.close) / 3.0;
    let v = drawn.values[k].unwrap();
    assert!((v - hlc3).abs() <= 1e-12 * hlc3.abs(), "{v} vs hlc3 {hlc3}");
}

/// `params: {}` binds a definition with a required param (`sma`'s `period`)
/// and draws what its catalog defaults draw, rather than refusing for the
/// missing one.
#[test]
fn an_empty_params_binds_the_definition_s_defaults() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    let (symbol, _) = chart_symbol(&kernel, &chart);
    assert!(kernel.bars(&symbol, "5m").len() >= 300);
    let defaults = kernel.get("catalog/indicator/sma")["indicator"]["defaults"].clone();
    assert!(defaults["period"].is_number(), "{defaults}");
    let bare = kernel.bind(&chart, "sma", &json!({}));
    let explicit = kernel.bind(&chart, "sma", &defaults);
    let got = kernel.indicator_when(&chart, &bare, "sma", filled);
    let want = kernel.indicator_when(&chart, &explicit, "sma", filled);
    assert!(filled(&got), "{:?}", got.meta);
    assert_eq!(got.times, want.times);
    bitwise(&got.values, &want.values);
}

/// The window's indicator settings over the wire: a preview applies with no
/// undo step and opens a lease its window's close (`ui/gone`) reverts; a stale
/// `expect` is 409 `changed`, nothing applied; Ok over previews is one undo step
/// back to the params kept at open, and ends the lease.
#[test]
fn an_indicator_preview_reverts_with_its_window_and_ok_is_one_undo_step() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let id = kernel.bind(&chart, "sma", &json!({ "period": 9 }));
    let params = || kernel.get(&format!("{chart}/indicators/{id}"))["definition"]["params"].clone();
    let post = |body: Value| {
        let (status, body) = kernel.fetch(
            "POST",
            &format!("/verb/{chart}/update_indicator"),
            &body.to_string(),
        );
        (
            status,
            serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
        )
    };
    let preview = |period: u32, expect: u32| {
        post(
            json!({ "id": id, "params": { "period": period }, "preview": true, "expect": { "period": expect }, "client": "w1" }),
        )
    };

    assert_eq!(preview(50, 9).0, 200);
    assert_eq!(params(), json!({ "period": 50 }));
    let (status, body) = preview(20, 9);
    assert_eq!((status, &body["error"]), (409, &json!("changed")), "{body}");
    assert_eq!(
        params(),
        json!({ "period": 50 }),
        "a stale expect applies nothing"
    );

    let gone = kernel.verb("ui/gone", &json!({ "client": "w1" }).to_string());
    assert_eq!(gone["reverted"], 1, "{gone}");
    assert_eq!(
        params(),
        json!({ "period": 9 }),
        "the closed window's preview reverted"
    );

    assert_eq!(preview(30, 9).0, 200);
    let (status, body) = post(
        json!({ "id": id, "params": { "period": 30 }, "was": { "period": 9 }, "expect": { "period": 30 } }),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        kernel.verb("ui/gone", &json!({ "client": "w1" }).to_string())["reverted"],
        0,
        "Ok ended the lease"
    );
    assert_eq!(params(), json!({ "period": 30 }));

    // Undo acts on the focused pane: focus the chart's.
    let focused = kernel.verb(
        &format!("desk/{desk}/layout/focus_pane"),
        r#"{"pane_id":1}"#,
    );
    let undone = kernel.verb(&format!("desk/{desk}/chart/undo"), "");
    assert_eq!(
        undone["act"], "edit indicator",
        "{undone} after focus {focused}"
    );
    assert_eq!(
        params(),
        json!({ "period": 9 }),
        "one step back to the kept params"
    );
    let undone = kernel.verb(&format!("desk/{desk}/chart/undo"), "");
    assert_eq!(
        undone["act"], "add indicator",
        "no preview left a step: {undone}"
    );
}

/// A lease never writes back over a later change: an undo that moves the
/// previewed binding ends it, so its window's close reverts nothing; and a
/// close passes the lease to the open connection that previewed last (a
/// reconnect's), whose own close then reverts it to the base.
#[test]
fn a_preview_lease_never_reverts_over_an_undo_and_passes_to_the_last_previewer() {
    let kernel = boot();
    let (desk, chart) = active_chart(&kernel);
    let id = kernel.bind(&chart, "sma", &json!({ "period": 5 }));
    let params = || kernel.get(&format!("{chart}/indicators/{id}"))["definition"]["params"].clone();
    let post = |body: Value| {
        kernel
            .fetch(
                "POST",
                &format!("/verb/{chart}/update_indicator"),
                &body.to_string(),
            )
            .0
    };
    let preview = |period: u32, expect: u32, client: &str| {
        post(
            json!({ "id": id, "params": { "period": period }, "preview": true, "expect": { "period": expect }, "client": client }),
        )
    };
    let gone = |client: &str| {
        kernel.verb("ui/gone", &json!({ "client": client }).to_string())["reverted"].clone()
    };

    assert_eq!(post(json!({ "id": id, "params": { "period": 9 } })), 200);
    assert_eq!(preview(50, 9, "w1"), 200);
    // Undo acts on the focused pane: focus the chart's.
    let focused = kernel.verb(
        &format!("desk/{desk}/layout/focus_pane"),
        r#"{"pane_id":1}"#,
    );
    let undone = kernel.verb(&format!("desk/{desk}/chart/undo"), "");
    assert_eq!(
        undone["act"], "edit indicator",
        "{undone} after focus {focused}"
    );
    assert_eq!(
        params(),
        json!({ "period": 5 }),
        "the undo of 5 → 9 under the preview"
    );
    assert_eq!(gone("w1"), 0, "the undo ended the lease");
    assert_eq!(
        params(),
        json!({ "period": 5 }),
        "nothing written back over it"
    );

    assert_eq!(preview(50, 5, "old"), 200);
    assert_eq!(preview(60, 50, "new"), 200);
    assert_eq!(
        gone("old"),
        0,
        "passed to the connection that previewed last"
    );
    assert_eq!(params(), json!({ "period": 60 }));
    assert_eq!(gone("new"), 1);
    assert_eq!(
        params(),
        json!({ "period": 5 }),
        "its close reverts to the base"
    );
}

/// `set_view {session}` on the active desk's intraday stock chart: the `view`
/// node reads the pick back, a word off the list is 400 naming them, and a
/// daily pane serves none and refuses one.
#[test]
fn a_chart_s_session_round_trips_on_its_view() {
    let kernel = boot();
    let (_, chart) = active_chart(&kernel);
    let view = kernel.get(&format!("{chart}/view"));
    assert_eq!(view["session"], "regular", "{view}");
    let set = |body: &str| kernel.fetch("POST", &format!("/verb/{chart}/set_view"), body);
    assert_eq!(set(r#"{"session":"extended"}"#).0, 200);
    assert_eq!(kernel.get(&format!("{chart}/view"))["session"], "extended");
    let (status, body) = set(r#"{"session":"overnight"}"#);
    assert_eq!(status, 400);
    let refusal = String::from_utf8_lossy(&body);
    for word in ["regular", "extended", "24h", "pre", "post"] {
        assert!(refusal.contains(&format!("`{word}`")), "{refusal}");
    }
    kernel.verb(&format!("{chart}/set_timeframe"), r#"{"timeframe":"D"}"#);
    let daily = kernel.get(&format!("{chart}/view"));
    assert_eq!(daily["session"], serde_json::Value::Null, "{daily}");
    let (status, body) = set(r#"{"session":"regular"}"#);
    assert_eq!(status, 400, "{}", String::from_utf8_lossy(&body));
}

/// An acted toast's Undo is `chart/undo`, which hits the Desk's
/// last-interacted pane: the agent's drawing on another pane must still be
/// the step it takes back.
#[test]
fn undo_takes_back_an_agent_drawing_on_a_pane_the_user_is_not_on() {
    let mut kernel = boot();
    let (desk, _) = active_chart(&kernel);
    let left = &json!(1);
    let laid = kernel.verb(
        &format!("desk/{desk}/layout/add_pane"),
        &json!({ "kind": "chart", "anchor_pane_id": left, "position": "right" }).to_string(),
    );
    let right = &laid["pane_ids"][0];
    let focused = kernel.verb(
        &format!("desk/{desk}/layout/focus_pane"),
        &json!({ "pane_id": left }).to_string(),
    );
    let user = std::mem::take(&mut kernel.token);
    kernel.token = std::fs::read_to_string(kernel.root.path().join("state/agent-token"))
        .unwrap()
        .trim()
        .to_string();
    let drawn = kernel.verb(
        &format!("desk/{desk}/chart/{right}/add_annotation"),
        &json!({
            "primitive": { "kind": "horizontal", "payload": { "anchor": { "kind": "price_only", "price": 101 } } },
            "style": { "color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid" },
            "scope": { "kind": "pane", "pane_id": right },
        })
        .to_string(),
    );
    let node = drawn["node"]
        .as_str()
        .unwrap_or_else(|| panic!("{drawn} after {laid} and {focused}"))
        .to_string();
    kernel.token = user;
    let objects = || {
        kernel
            .get(&format!("desk/{desk}/chart/{right}/objects"))
            .to_string()
    };
    let id = node.rsplit('/').next().unwrap().to_string();
    assert!(objects().contains(&id), "{node} not in {}", objects());

    let layout = kernel.get(&format!("desk/{desk}/layout"));
    assert_eq!(
        layout["layout"]["value"]["focused"], *left,
        "the user is still on the left pane: {layout}"
    );
    let undone = kernel.verb(&format!("desk/{desk}/chart/undo"), "");
    assert_eq!(undone["act"], "add drawing", "{undone}");
    assert!(
        !objects().contains(&id),
        "{undone} left {node}: {}",
        objects()
    );
}
