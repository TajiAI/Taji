//! Native parity on this machine (M7i decision 14): each example and plugin source, and a source making
//! NaNs and an infinity, built natively (the SDK's host rlibs `build.rs` lays in `taji-native/`, the kernel's
//! crate root, its `COMMON` and `RLIB` flags, `substrate/taji-sdk/native.rs` as the runner) and
//! to wasm through the lane, run over the fixture: every output equal bit for bit, a NaN equal to any NaN,
//! and every log line equal. A source observing a NaN's sign is outside the promise: its difference is
//! printed, not asserted.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use taji_indicators::manifest::{Feed, Manifest, PRODUCT_WIDTH};
use taji_indicators::stream::Bar;
use taji_script::{
    COMMON, Columns, Lane, NO_DRAWINGS, RLIB, ROOT, Told, fixture, fixture_feeds, told,
};

const HAZARDS: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Hazards {
    nan: Plot,
    root: Plot,
    log: Plot,
}

impl Indicator for Hazards {
    const NAME: &'static str = "Hazards";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        Hazards {
            nan: d.plot("nan", Kind::Line),
            root: d.plot("root", Kind::Line),
            log: d.plot("log", Kind::Line),
        }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        // From the bar, so no compiler folds them.
        let zero = bar.close - bar.close;
        out.set(self.nan, zero / zero);
        out.set(self.root, (zero - 1.0).sqrt());
        out.set(self.log, zero.ln());
        out.log(&text::format(
            "{0} {1}",
            &[text::Arg::from(bar.close / 7.0), text::Arg::from(zero.ln())],
        ));
    }
}

taji::export!(Hazards);
"#;

/// `copysign` reads the sign of `sqrt(-1)`'s NaN, which `libm` makes negative natively on x86_64 and
/// positive in wasm.
const NAN_SIGN: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Sign {
    sign: Plot,
}

impl Indicator for Sign {
    const NAME: &'static str = "Sign";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        Sign {
            sign: d.plot("sign", Kind::Line),
        }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        let zero = bar.close - bar.close;
        out.set(self.sign, 1.0_f64.copysign((zero - 1.0).sqrt()));
    }
}

taji::export!(Sign);
"#;

/// A product's columns and their kinds, in pool order.
type Schema = &'static [(&'static str, &'static str)];

/// The hub products' columns the plugin sources read, by source and `data.product` entry.
const PRODUCTS: &[(&str, &str, Schema)] = &[
    (
        "plugins/taji-gex/indicators/gex_net.rs",
        "gex",
        &[
            ("spot", "number"),
            ("net", "number"),
            ("calls", "number"),
            ("puts", "number"),
            ("same_day", "number"),
            ("above_spot", "number"),
            ("below_spot", "number"),
            ("flip", "number"),
            ("call_wall", "number"),
            ("put_wall", "number"),
            ("magnet", "number"),
            ("max_pain", "number"),
        ],
    ),
    (
        "plugins/taji-gex/indicators/gex_expiries.rs",
        "gex",
        &[
            ("expiry", "list"),
            ("net", "list"),
            ("calls", "list"),
            ("puts", "list"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/cvd.rs",
        "flow",
        &[("delta", "number")],
    ),
    (
        "plugins/taji-orderflow/indicators/absorption.rs",
        "marks",
        &[
            ("ts_utc", "number"),
            ("ts_ms", "number"),
            ("price", "number"),
            ("size", "number"),
            ("side", "number"),
            ("threshold", "number"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/bar_delta.rs",
        "flow",
        &[
            ("ts_utc", "number"),
            ("span_ms", "number"),
            ("buy", "number"),
            ("sell", "number"),
            ("unknown", "number"),
            ("delta", "number"),
            ("gap", "number"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/large_trades.rs",
        "marks",
        &[
            ("ts_utc", "number"),
            ("ts_ms", "number"),
            ("price", "number"),
            ("size", "number"),
            ("side", "number"),
            ("prints", "number"),
            ("threshold", "number"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/sweeps.rs",
        "marks",
        &[
            ("ts_utc", "number"),
            ("ts_ms", "number"),
            ("price", "number"),
            ("size", "number"),
            ("side", "number"),
            ("from_price", "number"),
            ("prices", "number"),
            ("threshold", "number"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/volume_imbalance.rs",
        "flow",
        &[
            ("ts_utc", "number"),
            ("span_ms", "number"),
            ("buy", "number"),
            ("sell", "number"),
            ("unknown", "number"),
            ("delta", "number"),
            ("gap", "number"),
        ],
    ),
    (
        "plugins/taji-orderflow/indicators/vpoc.rs",
        "foot",
        &[
            ("ts_utc", "number"),
            ("span_ms", "number"),
            ("price", "list"),
            ("value", "list"),
            ("buy", "list"),
            ("sell", "list"),
            ("unknown", "list"),
            ("gap", "number"),
        ],
    ),
];

/// A run's outputs, as `Batch` holds them, and its log lines.
struct Run {
    values: Vec<Vec<f64>>,
    paints: Vec<Vec<f64>>,
    drawings: String,
    repaints: bool,
    logs: Vec<String>,
}

/// What a run of one source is given: `rows[i]` is bar `i`'s `width` feed cells, then its pool.
struct Given<'a> {
    source: &'a str,
    manifest: Manifest,
    columns: Option<Columns>,
    width: usize,
    rows: Vec<Vec<f64>>,
}

fn checkout() -> &'static Path {
    Path::new(env!("TAJI_CHECKOUT"))
}

/// Each example's and plugin's indicator source, by its path in the checkout.
fn sources() -> Vec<(String, String)> {
    let mut dirs = vec![checkout().join("engine/crates/taji-script/examples")];
    for plugin in std::fs::read_dir(checkout().join("plugins")).unwrap() {
        dirs.push(plugin.unwrap().path().join("indicators"));
    }
    let mut found = Vec::new();
    for dir in dirs.iter().filter(|d| d.is_dir()) {
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                let name = (path.strip_prefix(checkout()).unwrap().components())
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                let text = std::fs::read_to_string(&path).unwrap();
                found.push((name, text));
            }
        }
    }
    found.sort();
    found
}

/// A pool row of `columns` for row `k`: a number one value, a list its length then its values.
fn row(k: usize, columns: Schema, out: &mut Vec<f64>) {
    for (c, (name, kind)) in columns.iter().enumerate() {
        match *kind {
            "number" if (k + c) % 7 == 6 => out.push(f64::NAN),
            "number" => out.push(((k * 13 + c * 7) % 101) as f64 * 0.25 - 12.5),
            _ => {
                let len = (k + c) % 4;
                out.push(len as f64);
                out.extend((0..len).map(|j| {
                    if *name == "expiry" {
                        (1_700_000_000 + (k + j) * 86_400) as f64
                    } else {
                        ((k * 5 + j * 3 + c) % 37) as f64 * 1.5 - 9.0
                    }
                }));
            }
        }
    }
}

/// `source`'s manifest, its product columns, and the fixture's feeds with each product pushing `i % 3`
/// rows at bar `i`.
fn given<'a>(lane: &Lane, name: &str, source: &'a str) -> Given<'a> {
    let def = lane
        .compile(source)
        .unwrap_or_else(|d| panic!("{name}: {d:?}"))
        .def;
    let manifest = lane
        .bound(def, &Value::Null)
        .unwrap_or_else(|f| panic!("{name}: {f:?}"));
    let bars = fixture();
    let feeds = fixture_feeds(&manifest, &Value::Null, bars, bars.len())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut columns = Columns::new();
    let mut products = Vec::new();
    let mut at = 0;
    for feed in manifest.feeds() {
        if let Feed::Product(entry) = feed {
            let (_, _, cols) = PRODUCTS
                .iter()
                .find(|(s, e, _)| *s == name && *e == entry)
                .unwrap_or_else(|| panic!("{name}: no columns for data {entry}"));
            let kinds = cols.iter().map(|(c, k)| (c.to_string(), k.to_string()));
            columns.insert(entry.into(), kinds.collect());
            products.push((at, *cols));
        }
        at += feed.width();
    }
    let mut rows = Vec::new();
    let mut known = 0;
    for (i, _) in bars.iter().enumerate() {
        let mut fed: Vec<f64> = feeds.iter().map(|c| c[i]).collect();
        let pushed = i % 3;
        known += pushed;
        // Rows pushed, held and known: as many held as pushed.
        let cells: [usize; PRODUCT_WIDTH] = [pushed, pushed, known];
        for (at, cols) in &products {
            for (cell, v) in cells.into_iter().enumerate() {
                fed[*at + cell] = v as f64;
            }
            for k in known - pushed..known {
                row(k, cols, &mut fed);
            }
        }
        rows.push(fed);
    }
    Given {
        source,
        manifest,
        columns: (!columns.is_empty()).then_some(columns),
        width: feeds.len(),
        rows,
    }
}

/// The write check's full history through the lane and its logs, the one public read of an instance's logs.
fn wasm(lane: &Lane, name: &str, g: &Given) -> Run {
    let def = lane.compile(g.source).unwrap().def;
    let columns = g.columns.as_ref().map_or(Value::Null, |c| json!(c));
    let (report, batch) = lane.check_over(def, &Value::Null, &columns, fixture(), &g.rows);
    let batch = batch.unwrap_or_else(|| panic!("{name}: {:?}", report.fault));
    Run {
        values: batch.values,
        paints: batch.paints,
        drawings: batch.drawings,
        repaints: batch.repaints,
        logs: report.logs,
    }
}

fn rustc(dir: &Path, native: &Path, args: &[&str]) {
    let rustc = taji_bun::beside(&format!(
        "taji-rustc/bin/rustc{}",
        std::env::consts::EXE_SUFFIX
    ))
    .expect("the laid bundle's rustc");
    let mut taji = std::ffi::OsString::from("taji=");
    taji.push(native.join("libtaji.rlib"));
    let mut dependency = std::ffi::OsString::from("dependency=");
    dependency.push(native);
    let out = Command::new(rustc)
        .current_dir(dir)
        .args(COMMON)
        .arg("--extern")
        .arg(taji)
        .arg("-L")
        .arg(dependency)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustc {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(s.as_bytes());
}

/// What `native.rs` reads: the calls before `__setup`, then the fixture's bars, feed rows and pool.
fn input(g: &Given) -> Vec<u8> {
    let params = g.manifest.params(&Value::Null).unwrap();
    let (calls, width) = told(&g.manifest, &params, g.columns.as_ref()).unwrap();
    assert_eq!(width, g.width);
    let mut out = Vec::new();
    out.extend((calls.len() as u32).to_le_bytes());
    for call in &calls {
        match call {
            Told::BindNum(name, v) => {
                out.push(0);
                text(&mut out, name);
                out.extend(v.to_le_bytes());
            }
            Told::BindStr(name, value) => {
                out.push(1);
                text(&mut out, name);
                text(&mut out, value);
            }
            Told::Slot(name, value, colour) => {
                out.push(2);
                text(&mut out, name);
                out.extend(value.to_le_bytes());
                out.extend(colour.to_le_bytes());
            }
            Told::Place(kind, name, offset) => {
                out.push(3);
                out.extend(kind.to_le_bytes());
                text(&mut out, name);
                out.extend(offset.to_le_bytes());
            }
            Told::Column(entry, column, kind, index) => {
                out.push(4);
                text(&mut out, entry);
                text(&mut out, column);
                out.extend(kind.to_le_bytes());
                out.extend(index.to_le_bytes());
            }
        }
    }
    let bars: &[Bar] = fixture();
    out.extend((width as u32).to_le_bytes());
    out.extend((bars.len() as u32).to_le_bytes());
    for b in bars {
        let laid = [
            b.time as f64,
            b.open,
            b.high,
            b.low,
            b.close,
            b.volume,
            b.date,
            b.phase,
        ];
        out.extend(laid.iter().flat_map(|x| x.to_le_bytes()));
    }
    for fed in &g.rows {
        out.extend(fed[..width].iter().flat_map(|x| x.to_le_bytes()));
    }
    let pool: Vec<f64> = g
        .rows
        .iter()
        .flat_map(|fed| &fed[width..])
        .copied()
        .collect();
    out.extend((pool.len() as u32).to_le_bytes());
    out.extend(pool.iter().flat_map(|x| x.to_le_bytes()));
    out
}

/// The runner of a native build of the source in `dir`, run over the history.
fn runner(dir: &Path, g: &Given) -> std::process::Output {
    let laid = taji_bun::beside("taji-native/libtaji.rlib").expect("build.rs's taji-native/");
    let laid = laid.parent().unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("lib.rs"), ROOT).unwrap();
    std::fs::write(dir.join("indicator.rs"), g.source).unwrap();
    let mut rlib = RLIB.to_vec();
    rlib.extend(["lib.rs", "-o", "libindicator.rlib"]);
    rustc(dir, laid, &rlib);
    let runner = checkout().join("substrate/taji-sdk/native.rs");
    rustc(
        dir,
        laid,
        &[
            "--crate-name",
            "runner",
            "--crate-type",
            "bin",
            "--extern",
            "indicator=libindicator.rlib",
            runner.to_str().unwrap(),
            "-o",
            "runner",
        ],
    );
    let mut child = Command::new(dir.join("runner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&input(g)).unwrap();
    child.wait_with_output().unwrap()
}

/// The history through a native build of the source in `dir`.
fn native(dir: &Path, name: &str, g: &Given) -> Run {
    let out = runner(dir, g);
    assert!(
        out.status.success(),
        "{name}: the native runner: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = out.stdout;
    let mut at = 0;
    let mut take = |n: usize| {
        at += n;
        &bytes[at - n..at]
    };
    let len = u32::from_le_bytes(take(4).try_into().unwrap()) as usize;
    let results: Vec<f64> = (0..len)
        .map(|_| f64::from_le_bytes(take(8).try_into().unwrap()))
        .collect();
    let repaints = take(1)[0] == 1;
    let drawings = if take(1)[0] == 1 {
        let n = u32::from_le_bytes(take(4).try_into().unwrap()) as usize;
        let json: Value = serde_json::from_slice(take(n)).unwrap();
        json.to_string()
    } else {
        NO_DRAWINGS.into()
    };
    let len_logs = u32::from_le_bytes(take(4).try_into().unwrap()) as usize;
    let logs: Vec<String> = serde_json::from_slice(take(len_logs)).unwrap();
    let n = fixture().len();
    let width = len / n;
    let outputs = g.manifest.outputs().count();
    let mut cols: Vec<Vec<f64>> = (0..width)
        .map(|c| results.iter().skip(c).step_by(width).copied().collect())
        .collect();
    let paints = cols.split_off(outputs.min(width));
    Run {
        values: cols,
        paints,
        drawings,
        repaints,
        logs,
    }
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// Where `native` differs from `wasm`, each as one line; none when they agree.
fn differences(name: &str, wasm: &Run, native: &Run) -> Vec<String> {
    let mut found = Vec::new();
    for (what, w, n) in [
        ("value", &wasm.values, &native.values),
        ("paint", &wasm.paints, &native.paints),
    ] {
        if w.len() != n.len() {
            found.push(format!(
                "{name}: {} {what} columns, natively {}",
                w.len(),
                n.len()
            ));
            continue;
        }
        for (c, (w, n)) in w.iter().zip(n).enumerate() {
            if let Some(i) = (0..w.len()).find(|&i| !same(w[i], n[i])) {
                found.push(format!(
                    "{name}: {what} column {c} at bar {i}: wasm {:016x}, natively {:016x}",
                    w[i].to_bits(),
                    n[i].to_bits()
                ));
            }
        }
    }
    if wasm.drawings != native.drawings {
        found.push(format!(
            "{name}: drawings {}, natively {}",
            wasm.drawings, native.drawings
        ));
    }
    if wasm.repaints != native.repaints {
        found.push(format!(
            "{name}: repaints {}, natively {}",
            wasm.repaints, native.repaints
        ));
    }
    let lines = wasm.logs.len().max(native.logs.len());
    if let Some(i) = (0..lines).find(|&i| wasm.logs.get(i) != native.logs.get(i)) {
        found.push(format!(
            "{name}: log line {i}: wasm {:?}, natively {:?}",
            wasm.logs.get(i),
            native.logs.get(i)
        ));
    }
    found
}

/// A scratch directory per source, removed after.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_source_built_natively_equals_its_module() {
    let mut cases = sources();
    assert!(
        cases.iter().any(|(n, _)| n.starts_with("plugins/")),
        "no plugin source found"
    );
    cases.push(("hazards".into(), HAZARDS.into()));
    let scratch = Scratch(std::env::temp_dir().join(format!("taji-native-{}", std::process::id())));
    let lane = Lane::shared();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let found: Vec<(String, Run, Vec<String>)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut found = Vec::new();
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, source)) = cases.get(k) else {
                            return found;
                        };
                        let g = given(lane, name, source);
                        let w = wasm(lane, name, &g);
                        let n = native(&scratch.0.join(k.to_string()), name, &g);
                        let differs = differences(name, &w, &n);
                        found.push((name.clone(), w, differs));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    assert_eq!(found.len(), cases.len());
    let differs: Vec<&String> = found.iter().flat_map(|(_, _, d)| d).collect();
    assert!(differs.is_empty(), "{differs:#?}");
    let (_, hazards, _) = found.iter().find(|(n, ..)| n == "hazards").unwrap();
    let held = |c: usize, f: fn(f64) -> bool| hazards.values[c].iter().copied().all(f);
    assert!(
        held(0, f64::is_nan)
            && held(1, f64::is_nan)
            && held(2, |x| x == f64::NEG_INFINITY)
            && !hazards.logs.is_empty(),
        "the hazards are not what they test"
    );
}

/// Outside the promise (decision 14): printed, not asserted.
#[test]
fn a_nan_sign_observed_is_printed() {
    let lane = Lane::shared();
    let scratch =
        Scratch(std::env::temp_dir().join(format!("taji-native-sign-{}", std::process::id())));
    let g = given(lane, "nan_sign", NAN_SIGN);
    let w = wasm(lane, "nan_sign", &g);
    let n = native(&scratch.0, "nan_sign", &g);
    let differs = differences("nan_sign", &w, &n);
    println!(
        "a NaN's sign observed: wasm {}, natively {}",
        w.values[0][0], n.values[0][0]
    );
    for d in &differs {
        println!("{d}");
    }
}

const OVERFLOW: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Overflow {
    out: Plot,
}

impl Indicator for Overflow {
    const NAME: &'static str = "Overflow";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        Overflow {
            out: d.plot("out", Kind::Line),
        }
    }
    fn next(&mut self, _: &Bar, _: &Ctx, out: &mut Out<'_>) {
        let big = core::hint::black_box(i64::MAX);
        out.set(self.out, (big + 1) as f64);
    }
}

taji::export!(Overflow);
"#;

/// Both builds take the one `COMMON`, so an overflow panics at the author's line in each.
#[test]
fn an_overflow_panics_at_its_line_natively_and_in_the_module() {
    let line = OVERFLOW
        .lines()
        .position(|l| l.contains("(big + 1)"))
        .unwrap()
        + 1;
    let column = OVERFLOW
        .lines()
        .nth(line - 1)
        .unwrap()
        .find("(big + 1)")
        .unwrap()
        + 1;
    let lane = Lane::shared();
    let scratch =
        Scratch(std::env::temp_dir().join(format!("taji-native-overflow-{}", std::process::id())));
    let g = given(lane, "overflow", OVERFLOW);
    let def = lane.compile(OVERFLOW).unwrap().def;
    let (report, _) = lane.check_over(def, &Value::Null, &Value::Null, fixture(), &g.rows);
    let fault = report.fault.expect("the module ran past an overflow");
    let panic = format!("attempt to add with overflow (line {line}:{column})");
    assert!(fault.ends_with(&panic), "{fault}");
    let out = runner(&scratch.0, &g);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let panic = format!("panicked at indicator.rs:{line}:{column}:\nattempt to add with overflow");
    assert!(!out.status.success() && stderr.contains(&panic), "{stderr}");
}
