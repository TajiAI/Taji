//! What the lane serves for each shipped script over fixed synthetic feeds, held in
//! `tests/golden/<name>.json`: the manifest, the check's report less its time, and the
//! history batch with each `f64` as its bits (16 hex digits), so a script is held to its
//! file bit for bit. A change meant to move a value rewrites them with
//! [`write_the_goldens`] and reports what moved.

use std::path::PathBuf;

use serde_json::{Value, json};
use taji_indicators::manifest::{Feed, Manifest, PRODUCT_WIDTH};

use crate::{Batch, Lane, fixture, fixture_feeds};

/// A column's name, its kind and whether the product may serve it null.
type Columns = &'static [(&'static str, &'static str, bool)];

struct Script {
    name: &'static str,
    source: &'static str,
    /// Each `data.product` entry's columns, as [`Lane::columns`] takes them.
    products: &'static [(&'static str, Columns)],
    /// The inputs' words, as a JSON object.
    params: &'static str,
    /// No product row at any bar, bar 0 included.
    no_rows: bool,
}

const GEX_LEVELS: Columns = &[
    ("spot", "number", false),
    ("net", "number", false),
    ("calls", "number", false),
    ("puts", "number", false),
    ("same_day", "number", false),
    ("above_spot", "number", false),
    ("below_spot", "number", false),
    ("flip", "number", true),
    ("call_wall", "number", true),
    ("put_wall", "number", true),
    ("magnet", "number", true),
    ("max_pain", "number", true),
];
const GEX_EXPIRIES: Columns = &[
    ("expiry", "list", false),
    ("net", "list", false),
    ("calls", "list", true),
    ("puts", "list", true),
];
const DELTA: Columns = &[("delta", "number", false)];

macro_rules! example {
    ($name:literal) => {
        Script {
            name: concat!("example.", $name),
            source: include_str!(concat!("../examples/", $name, ".rs")),
            products: &[],
            params: "null",
            no_rows: false,
        }
    };
}

macro_rules! plugin {
    ($id:literal, $name:literal, $products:expr) => {
        plugin!(
            concat!($id, ".", $name),
            $id,
            $name,
            $products,
            "null",
            false
        )
    };
    ($id:literal, $name:literal, $products:expr, $case:literal, $params:literal, $no_rows:literal) => {
        plugin!(
            concat!($id, ".", $name, "@", $case),
            $id,
            $name,
            $products,
            $params,
            $no_rows
        )
    };
    ($full:expr, $id:literal, $name:literal, $products:expr, $params:literal, $no_rows:literal) => {
        Script {
            name: $full,
            source: include_str!(concat!(
                "../../../../plugins/",
                $id,
                "/indicators/",
                $name,
                ".rs"
            )),
            products: $products,
            params: $params,
            no_rows: $no_rows,
        }
    };
}

/// Rows a bar pushes, by its index mod 5: none, one, three, none, two.
const PUSHED: [usize; 5] = [0, 1, 3, 0, 2];

/// A list column's length by row index mod 6.
const LENGTHS: [usize; 6] = [3, 1, 2, 4, 1, 5];

/// A row's cells for `columns`, laid out as [`PRODUCT_WIDTH`] says: a number one value, a bool 1/0,
/// a list its length then its values, each NaN (a list's length alone) when null. A nullable column
/// is null at some rows, and a nullable list empty at others.
fn row(k: usize, columns: Columns, out: &mut Vec<f64>) {
    for (c, (name, kind, nullable)) in columns.iter().enumerate() {
        let null = |every: usize, at: usize| *nullable && (k + c) % every == at;
        match *kind {
            "number" => out.push(if null(7, 6) {
                f64::NAN
            } else {
                ((k * 13 + c * 7) % 101) as f64 * 0.25 - 12.5
            }),
            "bool" => out.push(if null(5, 4) {
                f64::NAN
            } else {
                ((k + c) % 2) as f64
            }),
            _ if null(6, 3) => out.push(f64::NAN),
            _ => {
                let len = if null(6, 1) {
                    0
                } else {
                    LENGTHS[k % LENGTHS.len()]
                };
                out.push(len as f64);
                for j in 0..len {
                    out.push(if *name == "expiry" {
                        (1_700_000_000 + (k + j) * 86_400) as f64
                    } else {
                        ((k * 5 + j * 3 + c) % 37) as f64 * 1.5 - 9.0
                    });
                }
            }
        }
    }
}

/// Each bar's three product cells (rows pushed, held, known) and its pool, from the bar index:
/// bar 0 holds one row from before it, then bars push [`PUSHED`] rows; with `no_rows` none ever.
fn product(columns: Columns, bars: usize, no_rows: bool) -> Vec<([f64; PRODUCT_WIDTH], Vec<f64>)> {
    let mut known = 1;
    let mut next = 1;
    (0..bars)
        .map(|i| {
            let mut pool = Vec::new();
            if no_rows {
                return ([0.0; PRODUCT_WIDTH], pool);
            }
            if i == 0 {
                row(0, columns, &mut pool);
                return ([0.0, 1.0, 1.0], pool);
            }
            let n = PUSHED[i % PUSHED.len()];
            for _ in 0..n {
                row(next, columns, &mut pool);
                next += 1;
            }
            known += n;
            ([n as f64, n as f64, known as f64], pool)
        })
        .collect()
}

fn params(script: &Script) -> Value {
    serde_json::from_str(script.params).expect("a script's params are JSON")
}

/// The fixture's feed rows with each product entry's cells and pool from [`product`].
fn rows(manifest: &Manifest, script: &Script) -> Vec<Vec<f64>> {
    let bars = fixture();
    let feeds =
        fixture_feeds(manifest, &params(script), bars, bars.len()).expect("the fixture feeds");
    let (mut entries, mut at) = (Vec::new(), 0);
    for feed in manifest.feeds() {
        if let Feed::Product(n) = feed {
            let (_, columns) = script
                .products
                .iter()
                .find(|(p, _)| *p == n)
                .unwrap_or_else(|| panic!("{}: no columns for data {n}", script.name));
            entries.push((at, product(columns, bars.len(), script.no_rows)));
        }
        at += feed.width();
    }
    (0..bars.len())
        .map(|i| {
            let mut row: Vec<f64> = feeds.iter().map(|c| c[i]).collect();
            let mut pooled = Vec::new();
            for (at, cells) in &entries {
                row[*at..*at + PRODUCT_WIDTH].copy_from_slice(&cells[i].0);
                pooled.extend_from_slice(&cells[i].1);
            }
            row.extend(pooled);
            row
        })
        .collect()
}

fn bits(columns: &[Vec<f64>]) -> Vec<Vec<String>> {
    (columns.iter())
        .map(|c| c.iter().map(|x| format!("{:016x}", x.to_bits())).collect())
        .collect()
}

/// `script`'s golden as the text the file holds.
fn golden(script: &Script) -> String {
    let lane = Lane::shared();
    let def = lane
        .compile(script.source)
        .unwrap_or_else(|d| panic!("{}: {d:?}", script.name))
        .def;
    let manifest = lane
        .bound(def, &params(script))
        .unwrap_or_else(|f| panic!("{}: {f:?}", script.name));
    let columns: serde_json::Map<String, Value> = (script.products.iter())
        .map(|(n, cols)| {
            let kinds: Vec<_> = cols.iter().map(|(c, kind, _)| json!([c, kind])).collect();
            (n.to_string(), kinds.into())
        })
        .collect();
    let columns = if columns.is_empty() {
        Value::Null
    } else {
        columns.into()
    };
    let (report, batch) = lane.check_over(
        def,
        &params(script),
        &columns,
        fixture(),
        &rows(&manifest, script),
    );
    let Some(Batch {
        values,
        paints,
        drawings,
        repaints,
    }) = batch
    else {
        panic!("{}: faulted: {:?}", script.name, report.fault);
    };
    let mut report = serde_json::to_value(&report).expect("a report");
    let report = report.as_object_mut().expect("a report is an object");
    report.remove("ms");
    let golden = json!({
        "name": script.name,
        "manifest": manifest,
        "report": report,
        "batch": {
            "values": bits(&values),
            "paints": bits(&paints),
            "drawings": drawings,
            "repaints": repaints,
        },
    });
    serde_json::to_string_pretty(&golden).expect("a golden") + "\n"
}

fn path(script: &Script) -> PathBuf {
    let dir = concat!(
        env!("TAJI_CHECKOUT"),
        "/engine/crates/taji-script/tests/golden"
    );
    PathBuf::from(dir).join(format!("{}.json", script.name))
}

/// Each script's golden against its file.
fn are_their_goldens(scripts: &[Script]) {
    for script in scripts {
        let want = std::fs::read_to_string(path(script))
            .unwrap_or_else(|e| panic!("{}: {e}", script.name));
        assert!(
            golden(script) == want,
            "{} differs from {}",
            script.name,
            path(script).display()
        );
    }
}

// One test per source: each compiles once, and under nextest each runs in its own process.
macro_rules! goldens {
    ($($(#[$m:meta])* $test:ident: [$($script:expr),+ $(,)?];)+) => {
        $(
            #[test]
            $(#[$m])*
            fn $test() {
                are_their_goldens(&[$($script),+]);
            }
        )+

        const SCRIPTS: &[&[Script]] = &[$(&[$($script),+]),+];
    };
}

/// ```text
/// cargo test -p taji-script --lib golden::write_the_goldens -- --ignored
/// ```
#[test]
#[ignore = "dev tool: writes tests/golden/<name>.json"]
fn write_the_goldens() {
    for script in SCRIPTS.iter().copied().flatten() {
        std::fs::write(path(script), golden(script))
            .unwrap_or_else(|e| panic!("{}: {e}", path(script).display()));
        println!("wrote {}", path(script).display());
    }
}

goldens! {
    anchored_vwap: [example!("anchored_vwap")];
    cvd: [example!("cvd")];
    dashboard: [example!("dashboard")];
    dialog_inputs: [example!("dialog_inputs")];
    drawings_probe: [example!("drawings_probe")];
    every_kind: [example!("every_kind")];
    gradient: [example!("gradient")];
    heavy: [example!("heavy")];
    ma_src: [example!("ma_src")];
    macd_colors: [example!("macd_colors")];
    rsi: [example!("rsi")];
    hello_rsi: [Script {
        name: "hello.hello_rsi",
        source: include_str!("../../../../plugins/hello/indicators/hello_rsi.rs"),
        products: &[],
        params: "null",
        no_rows: false,
    }];
    rsi_htf: [example!("rsi_htf")];
    rsi_ma_cross: [example!("rsi_ma_cross")];
    vwap_anchor: [example!("vwap_anchor")];
    zigzag: [example!("zigzag")];
    gex_net: [
        plugin!("taji-gex", "gex_net", &[("gex", GEX_LEVELS)]),
        plugin!("taji-gex", "gex_net", &[("gex", GEX_LEVELS)], "lens_oi", r#"{"lens":"oi"}"#, false),
        plugin!("taji-gex", "gex_net", &[("gex", GEX_LEVELS)], "expiries_0dte", r#"{"expiries":"0dte"}"#, false),
        plugin!("taji-gex", "gex_net", &[("gex", GEX_LEVELS)], "units_underlying", r#"{"units":"underlying"}"#, false),
        plugin!("taji-gex", "gex_net", &[("gex", GEX_LEVELS)], "no_rows", "null", true),
    ];
    gex_expiries: [
        plugin!("taji-gex", "gex_expiries", &[("gex", GEX_EXPIRIES)]),
        plugin!("taji-gex", "gex_expiries", &[("gex", GEX_EXPIRIES)], "lens_oi", r#"{"lens":"oi"}"#, false),
        plugin!("taji-gex", "gex_expiries", &[("gex", GEX_EXPIRIES)], "expiries_0dte", r#"{"expiries":"0dte"}"#, false),
        plugin!("taji-gex", "gex_expiries", &[("gex", GEX_EXPIRIES)], "units_underlying", r#"{"units":"underlying"}"#, false),
        plugin!("taji-gex", "gex_expiries", &[("gex", GEX_EXPIRIES)], "no_rows", "null", true),
    ];
    orderflow_cvd: [
        plugin!("taji-orderflow", "cvd", &[("flow", DELTA)]),
        plugin!("taji-orderflow", "cvd", &[("flow", DELTA)], "no_rows", "null", true),
    ];
}
