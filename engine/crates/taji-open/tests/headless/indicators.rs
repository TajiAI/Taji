//! A Desk's written indicators on a booted kernel: `check` stores nothing,
//! `compare` reads the fake's bars, `write` versions, each read back off the Desk's catalog; a written one drawn on the fake's bars and kept
//! across a relaunch.

use arrow::array::{Array, Float64Array, RecordBatch, TimestampMicrosecondArray};
use serde_json::json;

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    (
        "desk/{desk}/indicators/check",
        a_check_stores_nothing_and_each_changed_write_stores_a_version,
    ),
    ("desk/{desk}/indicators/compare", compares),
    (
        "desk/{desk}/indicators/write",
        a_check_stores_nothing_and_each_changed_write_stores_a_version,
    ),
    (
        "desk/{desk}/indicators/{name}/seat",
        a_check_stores_nothing_and_each_changed_write_stores_a_version,
    ),
    ("/get/indicators", draws_and_relaunches),
    ("/read/desk/{desk}/chart/indicators", draws_and_relaunches),
];

/// An indicator whose one plot, `v`, is the bar's close; `comment` makes
/// another version of it.
pub(super) fn script(comment: &str) -> String {
    format!(
        r#"use taji::*;

#[derive(Clone)]
pub struct CloseLine {{
    v: Plot,
}}

impl Indicator for CloseLine {{
    const NAME: &'static str = "close_line";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        CloseLine {{ v: d.plot("v", Kind::Line) }}
    }}
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {{
        out.set(self.v, bar.close);
    }}
}}

taji::export!(CloseLine); // {comment}
"#
    )
}

/// A source rustc refuses at its first line.
const BROKEN: &str = "pub fn broken(";

fn active_desk(kernel: &Kernel) -> String {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let desk = desks
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["active"] == true);
    desk.unwrap_or_else(|| panic!("no active desk: {desks}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

pub(super) fn indicators(kernel: &Kernel, desk: &str, verb: &str, body: Value) -> (u16, Value) {
    kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/indicators/{verb}"),
        &body.to_string(),
    )
}

/// The binding `add_indicator` mints on `chart` for `definition` at `params`.
pub(super) fn bind(kernel: &Kernel, chart: &str, definition: &str, params: Value) -> String {
    let body = json!({ "definition": definition, "params": params });
    let (code, bound) = kernel.json(
        "POST",
        &format!("/verb/{chart}/add_indicator"),
        &body.to_string(),
    );
    assert_eq!(code, 200, "{bound}");
    bound["node"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_string()
}

/// `get/indicators` of `binding` on `chart` once `ready` holds of its batch.
pub(super) fn served(
    kernel: &Kernel,
    chart: &str,
    binding: &str,
    ready: impl Fn(&RecordBatch) -> bool,
) -> RecordBatch {
    let path = format!("/get/indicators?chart={chart}&binding={binding}");
    let deadline = Instant::now() + kernel::HANG;
    loop {
        let (code, body) = kernel
            .ask("GET", &path, "")
            .expect("get/indicators answers");
        if code == 200
            && let Ok(mut reader) = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None)
        {
            let empty = RecordBatch::new_empty(reader.schema());
            let batch = reader.next().unwrap_or(Ok(empty)).unwrap();
            if ready(&batch) {
                return batch;
            }
        }
        assert!(Instant::now() < deadline, "{path}: never ready ({code})");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// `get/indicators` of `binding` on `chart`: each row's open in UTC
/// microseconds and its `v`, once any row is drawn.
pub(super) fn drawn(kernel: &Kernel, chart: &str, binding: &str) -> Vec<(i64, f64)> {
    let batch = served(kernel, chart, binding, |b| b.num_rows() > 0);
    let column = |name| batch.column_by_name(name).unwrap().as_any();
    let times = column("start_dt")
        .downcast_ref::<TimestampMicrosecondArray>()
        .unwrap();
    let values = column("v").downcast_ref::<Float64Array>().unwrap();
    (0..batch.num_rows())
        .map(|i| (times.value(i), values.value(i)))
        .collect()
}

/// `ui/quit`, then the dirs `kernel` ran on, for the next to boot on.
pub(super) fn quit(mut kernel: Kernel) -> tempfile::TempDir {
    let (code, said) = kernel.json("POST", "/verb/ui/quit", "");
    assert_eq!(code, 200, "{said}");
    kernel.exited();
    std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap())
}

/// Check answers without storing: a good source reports its plot, a bad one
/// its error position, and the Desk's catalog holds neither. Write stores
/// versions: the same source stores nothing, a changed one is the next, a seated
/// older one is what the bare name reads, an uncompilable source is refused.
#[test]
fn a_check_stores_nothing_and_each_changed_write_stores_a_version() {
    let kernel = boot();
    let desk = active_desk(&kernel);
    let catalog = |definition: &str| {
        kernel.json(
            "GET",
            &format!("/read/desk/{desk}/catalog/indicator/{definition}"),
            "",
        )
    };

    let (code, said) = indicators(&kernel, &desk, "check", json!({ "source": script("") }));
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["errors"], json!([]), "{said}");
    assert_eq!(said["report"]["plots"][0]["name"], "v", "{said}");
    let (code, said) = indicators(&kernel, &desk, "check", json!({ "source": BROKEN }));
    assert_eq!(code, 200, "{said}");
    assert!(said["report"].is_null(), "{said}");
    assert!(said["errors"][0]["line"].as_u64().unwrap() >= 1, "{said}");
    assert_eq!(catalog("close_line").0, 404, "check stored a definition");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": script("") }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["definition"], "close_line@1", "{said}");
    assert!(said["report"]["bars"].as_u64().unwrap() > 0, "{said}");
    assert_eq!(catalog("close_line@1").1["source"], script("").as_str());

    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": script("") }),
    );
    assert_eq!((code, &said["definition"]), (200, &json!("close_line@1")));
    assert_eq!(catalog("close_line@2").0, 404, "an identical write stored");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": script("two") }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["definition"], "close_line@2", "{said}");

    let seat = format!("/verb/desk/{desk}/indicators/close_line/seat");
    let (code, said) = kernel.json("POST", &seat, &json!({ "version": 1 }).to_string());
    assert_eq!(
        (code, &said["head"], &said["seated"]),
        (200, &json!(2), &json!(1)),
        "{said}"
    );
    assert_eq!(catalog("close_line").1["source"], script("").as_str());

    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": BROKEN }),
    );
    assert_eq!(code, 422, "{said}");
    assert_eq!(said["error"], "compile", "{said}");
    assert_eq!(catalog("close_line@3").0, 404, "a refused write stored");
}

/// Compare reads one session of the fake's 1m bars, each closing at 100 plus
/// its minute of the hour plus one, in cents: an average of 20 agrees with
/// itself on the 371 bars it draws, and with the one value worked out by hand
/// (minutes 30 to 49); a plot it does not draw is refused naming those it does.
#[test]
fn compares() {
    // Fri 2026-11-13's open, 14:30Z.
    const OPEN: i64 = 1_794_580_200;
    let kernel = boot();
    let desk = active_desk(&kernel);
    let sma = json!({ "definition": "sma", "params": { "period": 20 }, "plot": "sma" });
    let compare = |b: Value| {
        let ask = json!({
            "symbol": "equity:FAKE", "timeframe": "1m", "from": OPEN, "to": OPEN + 390 * 60,
            "a": sma, "b": b,
        });
        indicators(&kernel, &desk, "compare", ask)
    };

    let (code, said) = compare(sma.clone());
    let same = json!({
        "compared": 371, "same": 371, "differ": [], "differing": 0,
        "only_a": 0, "only_b": 0, "from": OPEN,
    });
    assert_eq!((code, &said), (200, &same));

    let by_hand = json!({ "values": [{ "at": OPEN + 19 * 60, "value": "100.405" }] });
    let (code, said) = compare(by_hand);
    assert_eq!(code, 200, "{said}");
    assert_eq!(
        (&said["compared"], &said["same"], &said["only_a"]),
        (&json!(1), &json!(1), &json!(370)),
        "{said}"
    );

    let (code, said) = compare(json!({ "definition": "sma", "plot": "smb" }));
    assert_eq!((code, &said["error"]), (400, &json!("bad_ask")), "{said}");
    let reason = said["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("plot is one of sma, ma,"), "{said}");
}

/// Probe 1's ten accepted sources (`research/indicator-runtime-rust/verify/authoring`),
/// edited only where the SDK differs from the prototype's, each under the
/// name it wrote as there: a built-in holds `donchian`, `keltner` and `supertrend`.
const AUTHORED: [(&str, &str); 10] = [
    ("donchian_rs", include_str!("../seed/authoring/donchian.rs")),
    ("dvwap_rs", include_str!("../seed/authoring/dvwap.rs")),
    ("heikin_rs", include_str!("../seed/authoring/heikin.rs")),
    ("keltner_rs", include_str!("../seed/authoring/keltner.rs")),
    ("pctb_rs", include_str!("../seed/authoring/pctb.rs")),
    ("stochrsi_rs", include_str!("../seed/authoring/stochrsi.rs")),
    ("streak_rs", include_str!("../seed/authoring/streak.rs")),
    (
        "supertrend_rs",
        include_str!("../seed/authoring/supertrend.rs"),
    ),
    ("volz_rs", include_str!("../seed/authoring/volz.rs")),
    (
        "wavetrend_rs",
        include_str!("../seed/authoring/wavetrend.rs"),
    ),
];

/// Each of probe 1's sources writes as its first version, every invariant of
/// the write's check held.
#[test]
fn authoring() {
    let kernel = boot();
    let desk = active_desk(&kernel);
    let refused: Vec<String> = AUTHORED
        .iter()
        .filter_map(|(name, source)| {
            let body = json!({ "name": name, "source": source });
            let (code, said) = indicators(&kernel, &desk, "write", body);
            let invariants = said["report"]["invariants"].as_array();
            let held =
                invariants.is_some_and(|all| all.len() == 4 && all.iter().all(|i| i["ok"] == true));
            (code != 200 || said["definition"] != format!("{name}@1") || !held)
                .then(|| format!("{name}: {code} {said}"))
        })
        .collect();
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// A written indicator bound to the chart on the fake's 1m bars draws the
/// bar's close (100 plus its minute of the hour, plus a cent, in cents), and
/// after a relaunch on the same dirs the Desk still holds it and draws the same.
/// Both kernels' clock is one instant after a session's close: in session the
/// newest bar is the wall clock's minute, which a relaunch can cross.
#[test]
fn draws_and_relaunches() {
    let boot_on = |root: tempfile::TempDir| {
        boot_with(root, |command| {
            command
                .env("TAJI_SYMBOL", "equity:FAKE")
                .env("TAJI_TIMEFRAME", "1m")
                .env("TAJI_CLOCK", "2026-12-04T22:00:00Z");
        })
    };
    let kernel = boot_on(tempfile::tempdir().unwrap());
    let desk = active_desk(&kernel);
    let chart = format!("desk/{desk}/chart");

    let view = kernel.json("GET", &format!("/read/{chart}/view"), "").1;
    assert_eq!(view["symbol"], "equity:FAKE", "{view}");
    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": script("") }),
    );
    assert_eq!(code, 200, "{said}");
    let binding = &*bind(&kernel, &chart, "close_line", json!({}));

    let close = |(micros, value): (i64, f64)| {
        let minute = (micros / 60_000_000).rem_euclid(60) as f64;
        assert!(
            (value - (100.0 + minute / 100.0 + 0.01)).abs() < 1e-9,
            "{micros}: {value}"
        );
        value
    };
    let rows = drawn(&kernel, &chart, binding);
    let last = close(*rows.last().unwrap());

    let kernel = boot_on(quit(kernel));
    let desk = active_desk(&kernel);
    let chart = format!("desk/{desk}/chart");
    let (code, row) = kernel.json(
        "GET",
        &format!("/read/desk/{desk}/catalog/indicator/close_line"),
        "",
    );
    assert_eq!((code, &row["id"]), (200, &json!("close_line")), "{row}");
    let (code, bound) = kernel.json("GET", &format!("/read/{chart}/indicators"), "");
    assert_eq!(code, 200, "{bound}");
    let row = bound
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == binding)
        .unwrap_or_else(|| panic!("{binding} is not bound: {bound}"));
    // A bare name follows the latest version.
    assert_eq!(row["definition"]["id"], "close_line", "{row}");
    let again = drawn(&kernel, &chart, binding);
    assert_eq!(close(*again.last().unwrap()), last);
}
