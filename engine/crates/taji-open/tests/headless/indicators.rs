//! A Desk's written indicators on a booted kernel: `check` stores nothing,
//! `write` versions and `test` runs the stored or a given test, each read back
//! off the Desk's catalog; a written one drawn on the fake's bars and kept
//! across a relaunch.

use arrow::array::{Array, Float64Array, TimestampMicrosecondArray};
use serde_json::json;

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("desk/{desk}/indicators/check", check),
    ("desk/{desk}/indicators/write", write_and_test),
    ("desk/{desk}/indicators/test", write_and_test),
    ("/get/indicators", draws_and_relaunches),
    ("/read/desk/{desk}/chart/indicators", draws_and_relaunches),
];

/// An indicator whose one plot, `v`, is the bar's close; `comment` makes
/// another version of it.
pub(super) fn script(comment: &str) -> String {
    format!(
        "import {{ indicator, plot }} from \"@taji/indicators\";\n\
export default indicator({{ name: \"close_line\", pane: \"own\", plots: {{ v: plot.line() }}, setup: () => ({{}}),\n\
  next(bar) {{ return {{ v: bar.close }}; }} }}); // {comment}\n"
    )
}

pub(super) const PASSES: &str = "export default { rows(t) { const r = t.run(); t.assert(r.v.length > 0 && r.v.length === r.time.length, \"a v for each time\"); } };";
const FAILS: &str = "export default { never(t) { t.assert(false, \"always\"); } };";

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

fn indicators(kernel: &Kernel, desk: &str, verb: &str, body: Value) -> (u16, Value) {
    kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/indicators/{verb}"),
        &body.to_string(),
    )
}

/// `get/indicators` of `binding` on `chart`: each row's open in UTC
/// microseconds and its `v`, once any row is drawn.
fn drawn(kernel: &Kernel, chart: &str, binding: &str) -> Vec<(i64, f64)> {
    let path = format!("/get/indicators?chart={chart}&binding={binding}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (code, body) = kernel
            .ask("GET", &path, "")
            .expect("get/indicators answers");
        let mut rows = Vec::new();
        if code == 200
            && let Ok(reader) = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None)
        {
            for batch in reader.flatten() {
                let column = |name| batch.column_by_name(name).unwrap().as_any();
                let times = column("start_dt")
                    .downcast_ref::<TimestampMicrosecondArray>()
                    .unwrap();
                let values = column("v").downcast_ref::<Float64Array>().unwrap();
                rows.extend((0..batch.num_rows()).map(|i| (times.value(i), values.value(i))));
            }
        }
        if !rows.is_empty() {
            return rows;
        }
        assert!(
            Instant::now() < deadline,
            "{path}: no rows in 30 s ({code})"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Check answers without storing: a good source reports its plot, a bad one
/// its error position, a failing test is in the report, and the Desk's catalog
/// holds none of them.
#[test]
fn check() {
    let kernel = boot();
    let desk = active_desk(&kernel);

    let (code, said) = indicators(&kernel, &desk, "check", json!({ "source": script("") }));
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["errors"], json!([]), "{said}");
    assert_eq!(said["report"]["plots"][0]["name"], "v", "{said}");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "check",
        json!({ "source": "export default (" }),
    );
    assert_eq!(code, 200, "{said}");
    assert!(said["report"].is_null(), "{said}");
    assert!(said["errors"][0]["line"].as_u64().unwrap() >= 1, "{said}");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "check",
        json!({ "source": script(""), "test": FAILS }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["report"]["tests"][0]["ok"], false, "{said}");

    let (code, _) = kernel.json("GET", &format!("/read/desk/{desk}/catalog/close_line"), "");
    assert_eq!(code, 404, "check stored a definition");
}

/// Write stores versions (the same source stores nothing; a changed one is
/// the next; a failing test or an uncompilable source is refused), and test
/// runs the stored test, a given one, and refuses when it has neither.
#[test]
fn write_and_test() {
    let kernel = boot();
    let desk = active_desk(&kernel);
    let catalog = |definition: &str| {
        kernel.json(
            "GET",
            &format!("/read/desk/{desk}/catalog/{definition}"),
            "",
        )
    };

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
        json!({ "name": "close_line", "source": script("two"), "test": PASSES }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["definition"], "close_line@2", "{said}");
    assert_eq!(said["report"]["tests"][0]["ok"], true, "{said}");
    assert_eq!(catalog("close_line").1["test"], PASSES);

    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": script("three"), "test": FAILS }),
    );
    assert_eq!(code, 422, "{said}");
    assert_eq!(said["error"], "check", "{said}");
    let (code, said) = indicators(
        &kernel,
        &desk,
        "write",
        json!({ "name": "close_line", "source": "export default (" }),
    );
    assert_eq!(code, 422, "{said}");
    assert_eq!(said["error"], "compile", "{said}");
    assert_eq!(catalog("close_line@3").0, 404, "a refused write stored");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "test",
        json!({ "definition": "close_line" }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["definition"], "close_line@2", "{said}");
    assert_eq!(said["tests"][0]["name"], "rows", "{said}");
    assert_eq!(said["tests"][0]["ok"], true, "{said}");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "test",
        json!({ "definition": "close_line", "test": FAILS }),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["tests"][0]["ok"], false, "{said}");

    let (code, said) = indicators(
        &kernel,
        &desk,
        "test",
        json!({ "definition": "close_line@1" }),
    );
    assert_eq!(code, 400, "{said}");
    let (code, said) = indicators(&kernel, &desk, "test", json!({ "definition": "nothing" }));
    assert_eq!(code, 404, "{said}");
    assert_eq!(said["error"], "definition", "{said}");
}

/// A written indicator bound to the chart on the fake's 1m bars draws the
/// bar's close (100 plus its minute of the hour, plus a cent, in cents), and
/// after a relaunch on the same dirs the Desk still holds it and draws the same.
#[test]
fn draws_and_relaunches() {
    let boot_on = |root: tempfile::TempDir| {
        Kernel::boot(
            &example(),
            root,
            |command| {
                command
                    .env("TAJI_SYMBOL", "equity:FAKE")
                    .env("TAJI_TIMEFRAME", "1m");
            },
            |kernel| {
                kernel
                    .ask("GET", "/read/link", "")
                    .is_some_and(|(code, body)| {
                        code == 200 && String::from_utf8_lossy(&body).contains(r#""bound":true"#)
                    })
            },
        )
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
    let (code, bound) = kernel.json(
        "POST",
        &format!("/verb/{chart}/add_indicator"),
        r#"{"definition":"close_line","params":{}}"#,
    );
    assert_eq!(code, 200, "{bound}");
    let binding = bound["node"].as_str().unwrap().rsplit('/').next().unwrap();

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

    let mut kernel = kernel;
    let (code, said) = kernel.json("POST", "/verb/ui/quit", "");
    assert_eq!(code, 200, "{said}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while kernel.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the kernel never quit");
        std::thread::sleep(Duration::from_millis(100));
    }
    let root = std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap());
    drop(kernel);

    let kernel = boot_on(root);
    let desk = active_desk(&kernel);
    let chart = format!("desk/{desk}/chart");
    let (code, row) = kernel.json("GET", &format!("/read/desk/{desk}/catalog/close_line"), "");
    assert_eq!(
        (code, &row["definition"]),
        (200, &json!("close_line@1")),
        "{row}"
    );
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
