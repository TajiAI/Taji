//! `taji plugin check <dir>`: a process plugin held to its manifest with no
//! kernel state, key or network. It builds nothing: it runs `[process] run`
//! from `<dir>` (`run[0]` a file there, else the newer of `debug/<run0>` and
//! `release/<run0>` in cargo's target directory, `$CARGO_TARGET_DIR` or
//! `<dir>/target`, `hello` failing it when a dep its cargo dep-info file
//! `<run0>.d` lists is newer, else a program on `PATH`), its process's home
//! `<dir>/target/check/<run>`, and prints one line a step, `PASS <step>`,
//! `FAIL <step>: <why> — <fix>` or `SKIP <step>: <why>`, then, if a step
//! skipped, `not proven: <steps> (<why>)`; the exit code is the FAIL count.
//!
//! Its `get` and `stream` asks are answered from `<dir>/fixtures/<product>.jsonl`
//! alone, any other refused `403 not_granted`; a `stream` ask is first read as the
//! kernel reads a plugin's input, and its refusal is the kernel's. A fixture's line 1 is
//! `{"item": "<class>:<symbol>"}`, each later one a batch `{"knowable_utc",
//! "spot"?, "scope"?, "shut"?, "rows"}` (`scope` a depth book's `{"levels", "venues"}`,
//! as `GET /get/depth` states it, framed and answered as the kernel's is; `shut`
//! a reason the item's book is gone, with no rows, framed as a live shut is),
//! ascending (batches may share a `knowable_utc`, as the
//! kernel's feed sends each print of a second alone), or `{"lost": n}` for an
//! events product: a `stream` of its item plays each entry as `Fed::Json` or
//! `Fed::Lost(n)` through the host's framing; a `get` with `at=t` answers the
//! newest batch knowable at `t`. Each of its products is subscribed `live` on the
//! item of the first fixture (by product name) whose item's class a `[[sources]]`
//! row of that product names, else the first fixture's, at default words until its
//! feed ends; the rows it pushes are held to their columns and, a shaped product's but `marks`, to one row an
//! instant (the kernel keeps the first and drops the rest), written stamped to
//! `<dir>/target/check/rows.json` (`{"<id>.<name>": [rows]}`), then held to a
//! second run (`determinism`) and to a run on every fixture's batches up to
//! the last instant each one's first half reaches, an instant's kept whole
//! (`prefix`): each product's rows there must be the full run's first, in order,
//! through at least its last row knowable at or before that instant, a row
//! knowable as the kernel stamps a pushed one, at the later of its instant and
//! the newest batch handed (streamed or answered) before it came; it skips,
//! saying why, where a fixture's half holds no batch or every fixture's holds
//! every one, or nothing was compared.
//!
//! `read` (`read.rs`) asks each product with a `history` source row `read`
//! over the first run's span, twice, and holds its rows to their columns, to
//! each other byte for byte, and to the rows live pushed at the same instants.
//!
//! `scripts` (`scripts.rs`) puts each `[[kernel.indicators]]` script through
//! the write check, then through its invariants over the fixture's bars with
//! the first run's rows fed to its `data.product` entries at the product's
//! default words, and fails one those rows do not change the drawing of. A
//! plugin with `[[products]]` and a script also fails where
//! `indicators/products.d.ts` is not `taji_plugin::products_dts` of its
//! manifest; `--bless` writes it.
//!
//! `shader` puts each layer's `shader` through `plugin::shader::module` and
//! writes the validated text (wrapper, prelude, source) to
//! `<dir>/target/check/shader/<word>.wgsl`.
//!
//! `draw` (`draw.rs`) renders every layer alone, stock, stock with a shader
//! or custom, through `ui/mock/app/check.ts` in headless Chrome and compares
//! `<dir>/target/check/draw/<layer>.png` against `<dir>/golden/<layer>.png`
//! (or writes the golden under `--bless`). A shader layer must draw on
//! `webgpu`, time its frames into `data-shader-ms` and differ from itself drawn
//! with no shader inside the box its rects cover; a `taji.levels` layer must
//! label each level its newest row holds; a `taji.heatmap` layer must draw a
//! raster that changes 2% of the plot's pixels against the pane drawn without
//! the layer, and a `taji.bubbles` layer at least one circle. The first
//! fixture's batches must state a `spot`, from which the bars are drawn.
//!
//! `budget` redraws each shader layer 100 times (one-pixel pans) at 2560x1440@2
//! (the shot stays 960x600@1) and holds its median GPU time a frame to the
//! window's own budget (`BUDGET_MS` of `packages/plugin/layer/budget.ts`); it
//! skips where the adapter lacks `timestamp-query`. A `taji.heatmap` or
//! `taji.bubbles` layer's frame p95 over those pans is printed as
//! `budget <layer>: pan p95`, not judged (`SKIP` where none was timed).
//!
//! `pane` (`pane.rs`) packs a plugin's `ui/plugin.tsx`, draws each `[[ui.panes]]`
//! alone from `fixtures/` through the same harness and holds
//! `<dir>/target/check/pane/<word>.png` to `<dir>/golden/pane.<word>.png`. A plugin
//! with no `[process]` runs `manifest` and `pane` alone.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_host::process::Life;
use taji_host::{FED_DEPTH, Fed, Kind, Process, Spec};
use taji_plugin::{ColumnType, Manifest, ProductDecl, Refusal, Shape};
use tokio::sync::{Notify, mpsc};

const HELLO_WAIT: Duration = Duration::from_secs(10);
const SAY_HELLO: &str = "make its first line {\"hello\": \"taji-plugin/1\", \"id\": \"<its id>\"}";
const BUILD: &str = "build it with cargo build";
/// How long a run waits for every product's `live` to end once its feeds have handed their last
/// batch: a long fixture takes as long as it takes to play.
const LIVE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

mod draw;
mod pane;
mod read;
mod scripts;

/// Prints each step's line; answers the FAIL count.
#[must_use]
pub fn check(dir: &Path, bless: bool) -> usize {
    let mut fails = 0;
    steps(dir, bless, &mut |line| {
        fails += usize::from(line.starts_with("FAIL "));
        println!("{line}");
    });
    fails
}

fn fail(step: &str, why: &str, fix: &str) -> String {
    format!("FAIL {step}: {why} — {fix}")
}

/// A drawing step's PASS line: what it blessed, and why it compared no pixels
/// where it did not (its goldens blessed on another renderer).
fn passed(step: &str, blessed: &[&str], unmatched: Option<&str>) -> String {
    let mut line = format!("PASS {step}");
    if !blessed.is_empty() {
        line += &format!(" (blessed {})", blessed.join(", "));
    }
    if let Some(why) = unmatched {
        line += &format!(" (pixels not compared: {why})");
    }
    line
}

fn skip(say: &mut dyn FnMut(String), steps: &[&str], why: &str) {
    for step in steps {
        say(format!("SKIP {step}: {why}"));
    }
}

/// `not proven: <step>, … (<why>), …` naming each SKIPped step, steps with
/// one reason in a row sharing it; none when no step SKIPped.
fn unproven(lines: impl IntoIterator<Item = String>) -> Option<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for line in lines {
        let Some((step, why)) = line.strip_prefix("SKIP ").and_then(|l| l.split_once(": ")) else {
            continue;
        };
        match groups.last_mut() {
            Some((last, steps)) if last == why => steps.push(step.into()),
            _ => groups.push((why.into(), vec![step.into()])),
        }
    }
    (!groups.is_empty()).then(|| {
        let said: Vec<String> = (groups.iter())
            .map(|(why, steps)| format!("{} ({why})", steps.join(", ")))
            .collect();
        format!("not proven: {}", said.join(", "))
    })
}

/// Each step's line, then [`unproven`]'s.
fn steps(dir: &Path, bless: bool, say: &mut dyn FnMut(String)) {
    let mut skipped = Vec::new();
    each_step(dir, bless, &mut |line| {
        if line.starts_with("SKIP ") {
            skipped.push(line.clone());
        }
        say(line);
    });
    if let Some(line) = unproven(skipped) {
        say(line);
    }
}

fn each_step(dir: &Path, bless: bool, say: &mut dyn FnMut(String)) {
    match manifest(dir) {
        Ok(m) => {
            say("PASS manifest".into());
            let played = if m.process.is_some() {
                shader(dir, &m, say);
                let played = crate::block_on(run(dir, &m, say));
                say(scripts::step(dir, &m, played.as_ref(), bless));
                for line in draw::step(dir, &m, played.as_ref(), bless) {
                    say(line);
                }
                played
            } else {
                None
            };
            if let Some(line) = pane::step(dir, &m, played.as_ref(), bless) {
                say(line);
            }
        }
        Err(line) => {
            say(line);
            skip(
                say,
                &[
                    "shader",
                    "hello",
                    "rows",
                    "determinism",
                    "prefix",
                    "read",
                    "scripts",
                    "draw",
                    "budget",
                ],
                "manifest failed",
            );
        }
    }
}

pub(crate) fn manifest(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join("taji-plugin.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| {
        fail(
            "manifest",
            &format!("{}: {e}", path.display()),
            "run check on a plugin's directory",
        )
    })?;
    let m = Manifest::try_parse(&text)
        .map_err(|why| fail("manifest", &why, "change taji-plugin.toml as it says"))?;
    if m.process.is_none() && m.ui.as_ref().is_none_or(|ui| ui.panes.is_empty()) {
        return Err(fail(
            "manifest",
            "taji-plugin.toml has no [process] table and no [[ui.panes]]",
            "add [process] run = [\"<its binary>\"], or [[ui.panes]] for a window-only plugin",
        ));
    }
    layers_read_live_alone(&m)?;
    Ok(m)
}

/// The window draws a layer's product over the view, a `history` read, and the hub
/// refuses a read no `[[sources]]` row serves: a class read `live` alone fails there.
fn layers_read_live_alone(m: &Manifest) -> Result<(), String> {
    let reads = || m.sources.iter().flat_map(|s| s.reads.iter().flatten());
    for layer in m.ui.iter().flat_map(|u| &u.layers) {
        let product = &layer.product;
        let stored =
            (m.products.iter()).any(|d| d.store && format!("{}.{}", m.id, d.name) == *product);
        if stored {
            continue;
        }
        let mut alone: Vec<&str> = (reads())
            .filter(|r| r.product == *product && r.span == "live")
            .map(|r| r.class.as_str())
            .filter(|class| {
                !reads().any(|r| r.product == *product && r.span == "history" && r.class == *class)
            })
            .collect();
        alone.dedup();
        if alone.is_empty() {
            continue;
        }
        let rows: Vec<String> = (alone.iter())
            .map(|class| {
                format!("`{{ class = \"{class}\", product = \"{product}\", span = \"history\" }}`")
            })
            .collect();
        return Err(fail(
            "manifest",
            &format!(
                "`{}` draws `{product}` over the view, a history read, and {} reads it live alone",
                layer.id,
                alone.join(", ")
            ),
            &format!(
                "add {} to [reads], or store the product (`store = true`)",
                rows.join(", ")
            ),
        ));
    }
    Ok(())
}

/// The `shader` step: a line for each layer with a `shader`, whose validated
/// text is written for its author to read; no process runs.
fn shader(dir: &Path, m: &Manifest, say: &mut dyn FnMut(String)) {
    let layers = m.ui.iter().flat_map(|u| &u.layers);
    let mut any = false;
    for layer in layers {
        let Some(shaded) = crate::plugin::layer_shader(m, layer, dir) else {
            continue;
        };
        any = true;
        let file = layer.shader.as_deref().unwrap_or_default();
        let word = layer.id.rsplit('.').next().unwrap_or_default();
        let target = format!("target/check/shader/{word}.wgsl");
        let written = shaded.and_then(|shaded| {
            let out = dir.join(&target);
            std::fs::create_dir_all(out.parent().unwrap_or(dir))
                .and_then(|()| std::fs::write(out, format!("{}{}", shaded.wrapper, shaded.module)))
                .map_err(|e| format!("{target}: {e}"))
        });
        say(match written {
            Ok(()) => format!("PASS shader: {} ({target})", layer.id),
            Err(why) => {
                let sep = if why.starts_with("line ") { " " } else { ": " };
                fail(
                    "shader",
                    &format!("{}{sep}{why}", layer.id),
                    &format!("edit {file}"),
                )
            }
        });
    }
    if !any {
        say("SKIP shader: it declares no shader".into());
    }
}

/// The steps `hello` through `read`; the first run's rows when `rows` passed.
async fn run(dir: &Path, manifest: &Manifest, say: &mut dyn FnMut(String)) -> Option<Played> {
    let later = ["rows", "determinism", "prefix", "read"];
    if manifest
        .process
        .as_ref()
        .is_some_and(|p| p.python.is_some())
    {
        skip(
            say,
            &["hello"],
            "a [process] python plugin is not checked yet",
        );
        skip(say, &later, "hello was not run");
        return None;
    }
    let dir = match std::fs::canonicalize(dir) {
        Ok(dir) => dir,
        Err(e) => {
            say(fail(
                "hello",
                &format!("{}: {e}", dir.display()),
                "run check on a plugin's directory",
            ));
            skip(say, &later, "hello failed");
            return None;
        }
    };
    let fixtures = fixtures(&dir, manifest);
    let full = fixtures.clone().unwrap_or_default();
    let first = match play(&dir, manifest, &full, "rows").await {
        Ok(played) => Ok(played),
        Err(Failed::Hello { why, fix }) => {
            say(fail("hello", &why, fix));
            skip(say, &later, "hello failed");
            return None;
        }
        Err(Failed::Rows { why, fix }) => Err(fail("rows", &why, fix)),
    };
    say("PASS hello".into());
    // A fixture off its form is why a run broke, so it is said first.
    let first = match fixtures
        .and(first)
        .and_then(|p| p.rows_fit(manifest).map(|()| p))
        .and_then(|p| write_rows(&dir, manifest, &p).map(|()| p))
    {
        Ok(first) => first,
        Err(line) => {
            say(line);
            skip(say, &later[1..], "rows failed");
            return None;
        }
    };
    say("PASS rows".into());
    let line = compared(
        manifest,
        &first,
        play(&dir, manifest, &full, "determinism").await,
        None,
    );
    let deterministic = line.starts_with("PASS");
    say(line);
    if deterministic {
        say(match full.halved() {
            Err(why) => nothing_compared(why),
            Ok((half, last)) => compared(
                manifest,
                &first,
                play(&dir, manifest, &half, "prefix").await,
                Some(last),
            ),
        });
    } else {
        skip(say, &["prefix"], "determinism failed");
    }
    read::step(&dir, manifest, &full, &first, say).await;
    Some(first)
}

/// Writes `played`'s stamped rows by `<id>.<name>` to `<dir>/target/check/rows.json`.
fn write_rows(dir: &Path, manifest: &Manifest, played: &Played) -> Result<(), String> {
    let rows: BTreeMap<String, Vec<Value>> = (played.stamped(manifest).into_iter())
        .map(|(name, rows)| (format!("{}.{name}", manifest.id), rows))
        .collect();
    let path = dir.join("target/check/rows.json");
    let bytes = serde_json::to_vec_pretty(&rows).map_err(|e| {
        fail(
            "rows",
            &format!("target/check/rows.json: {e}"),
            "fix the rows",
        )
    })?;
    std::fs::create_dir_all(path.parent().unwrap_or(dir))
        .and_then(|()| std::fs::write(&path, bytes))
        .map_err(|e| {
            fail(
                "rows",
                &format!("{}: {e}", path.display()),
                "make target/check writable",
            )
        })
}

/// `other`'s rows against `first`'s: every row (`determinism`), or with `upto`
/// the rows at or before it (`prefix`).
fn compared(
    manifest: &Manifest,
    first: &Played,
    other: Result<Played, Failed>,
    upto: Option<i64>,
) -> String {
    let prefix = upto.is_some();
    let step = if prefix { "prefix" } else { "determinism" };
    let (when, fix) = if prefix {
        (
            "on the first half of the batches",
            "a row may depend only on the batches up to its own",
        )
    } else {
        (
            "on a second run",
            "compute each row from its batches alone: no clock, no randomness, nothing kept across runs",
        )
    };
    let other = match other {
        Ok(other) => other,
        Err(Failed::Hello { why, .. } | Failed::Rows { why, .. }) => {
            return fail(step, &format!("{why}, {when}"), fix);
        }
    };
    match differs(manifest, first, &other.rows, upto) {
        Err((product, row, column)) => fail(
            step,
            &format!("{product} row {row} {column} differs {when}"),
            fix,
        ),
        Ok(0) if prefix => nothing_compared("no row at or before the half's last instant"),
        Ok(_) => format!("PASS {step}"),
    }
}

fn nothing_compared(why: &str) -> String {
    format!("SKIP prefix: nothing compared: {why}; widen the fixture")
}

/// A run that did not play: its process said no hello, or the run broke.
enum Failed {
    Hello { why: String, fix: &'static str },
    Rows { why: String, fix: &'static str },
}

/// One run's pushes and ends, by product, and the asks it was refused.
#[derive(Default)]
struct Played {
    rows: BTreeMap<String, Vec<Value>>,
    /// Per row of `rows`, the newest batch knowable handed to the plugin before it came.
    handed: BTreeMap<String, Vec<Option<i64>>>,
    /// The newest batch knowable handed so far, by a stream or a `get`.
    newest: Option<i64>,
    /// When the latest batch of any feed was handed to the plugin.
    last_handed: Option<tokio::time::Instant>,
    ended: BTreeMap<String, Value>,
    refused: Vec<(String, Refusal)>,
    exited: bool,
}

impl Played {
    /// `rows` stamped as the kernel stamps a pushed row, at its receipt: here the later of
    /// its instant and the newest batch handed before it came. Restated, as the kernel's
    /// clock is a receipt's wall time and `taji_host`'s `Knowable` is its `read` call's.
    fn stamped(&self, m: &Manifest) -> BTreeMap<String, Vec<Value>> {
        let [knowable, ..] = taji_plugin::KERNELS;
        let mut stamped = scripts::stamped(m, &self.rows);
        for (name, rows) in &mut stamped {
            let handed = self.handed.get(name).map_or(&[][..], Vec::as_slice);
            for (row, &newest) in rows.iter_mut().zip(handed) {
                if let (Some(at), Some(newest)) = (row[knowable].as_i64(), newest) {
                    row[knowable] = at.max(newest).into();
                }
            }
        }
        stamped
    }

    /// The `rows` step's FAIL line for the first row off its columns, a
    /// refused ask, a `live` that ended refused, a shaped product with no row,
    /// or a second row at one instant the kernel would drop.
    fn rows_fit(&self, manifest: &Manifest) -> Result<(), String> {
        if let Some((ask, r)) = self.refused.first() {
            return Err(fail(
                "rows",
                &format!(
                    "its ask `{ask}` was refused {} {}: {}",
                    r.status, r.error, r.reason
                ),
                if r.error == "not_granted" {
                    "check answers only a get or stream of a product its manifest reads, with fixtures/<product>.jsonl naming the item asked"
                } else {
                    "ask it as the kernel's live read takes it (docs/plugins/protocol.md, stream)"
                },
            ));
        }
        for decl in &manifest.products {
            let name = &decl.name;
            if let Some(end) = self.ended.get(name)
                && end["error"] != "lapsed"
            {
                return Err(fail(
                    "rows",
                    &format!("{name}'s live ended {} {}", end["status"], end["reason"]),
                    "register live for each product it declares, and return Ok from it once its feed ends",
                ));
            }
            let rows = self.rows.get(name).map_or(&[][..], Vec::as_slice);
            for (i, row) in rows.iter().enumerate() {
                fits(decl, row)
                    .map_err(|(why, fix)| fail("rows", &format!("{name} row {i} {why}"), fix))?;
            }
            if decl.shape.is_some() && rows.is_empty() {
                return Err(fail(
                    "rows",
                    &format!("{name} pushed no row from the fixtures"),
                    "push a row for each batch it can compute one from, or widen the fixture",
                ));
            }
            if decl.shape.is_some_and(|s| s != Shape::Marks) {
                let mut seen = std::collections::HashSet::new();
                if let Some(at) = (rows.iter())
                    .filter_map(|row| instant(decl, row))
                    .find(|at| !seen.insert(*at))
                {
                    return Err(fail(
                        "rows",
                        &format!(
                            "a second {}.{name} row at {} {at}, dropped: one row an instant",
                            manifest.id,
                            instant_column(decl)
                        ),
                        "push one row an instant: fold an instant's batches into one row, pushed once the next instant's batch or the feed's end closes it",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The column a row of `decl` is placed by, as the kernel's: `ts_ms` where declared, else `ts_utc`.
fn instant_column(decl: &ProductDecl) -> &'static str {
    if decl.columns.iter().any(|c| c.name == "ts_ms") {
        "ts_ms"
    } else {
        "ts_utc"
    }
}

/// `row`'s instant in its [`instant_column`].
fn instant(decl: &ProductDecl, row: &Value) -> Option<i64> {
    row[instant_column(decl)].as_i64()
}

/// `(why, fix)` for the first column of `row` off `decl`.
fn fits(decl: &ProductDecl, row: &Value) -> Result<(), (String, &'static str)> {
    let Some(object) = row.as_object() else {
        return Err((
            "is not an object".into(),
            "push each row as an object of its columns",
        ));
    };
    if let Some(key) = object
        .keys()
        .find(|k| !decl.columns.iter().any(|c| &c.name == *k))
    {
        return Err((
            format!("column `{key}` is not declared"),
            "declare it among the product's columns, or stop pushing it",
        ));
    }
    let mut length = None::<(usize, &str)>;
    for c in &decl.columns {
        let value = object.get(&c.name).unwrap_or(&Value::Null);
        if value.is_null() {
            if c.nullable {
                continue;
            }
            return Err((
                format!("column `{}` is missing or null", c.name),
                "push it, or declare it nullable",
            ));
        }
        if !is_a(c.r#type, value) {
            return Err((
                format!(
                    "column `{}` is not a {}: {value}",
                    c.name,
                    c.r#type.as_str()
                ),
                "push it in its declared type's form, or change its declaration",
            ));
        }
        if let Some(items) = value.as_array() {
            match length {
                Some((n, first)) if n != items.len() => {
                    return Err((
                        format!(
                            "column `{}` holds {} items, `{first}` {n}",
                            c.name,
                            items.len()
                        ),
                        "push every list of a row at one length",
                    ));
                }
                Some(_) => {}
                None => length = Some((items.len(), &c.name)),
            }
        }
    }
    Ok(())
}

/// Whether `value` is `kind`'s one JSON form.
fn is_a(kind: ColumnType, value: &Value) -> bool {
    let decimal = |v: &Value| {
        v.as_str()
            .is_some_and(|s| rust_decimal::Decimal::from_str(s).is_ok())
    };
    let list = |item: &dyn Fn(&Value) -> bool| value.as_array().is_some_and(|a| a.iter().all(item));
    match kind {
        ColumnType::String => value.is_string(),
        ColumnType::Int => value.is_i64(),
        ColumnType::Float => value.is_number(),
        ColumnType::Decimal => decimal(value),
        ColumnType::Bool => value.is_boolean(),
        ColumnType::Date => value
            .as_str()
            .is_some_and(|s| jiff::civil::Date::from_str(s).is_ok()),
        ColumnType::ListFloat => list(&Value::is_number),
        ColumnType::ListDecimal => list(&decimal),
        ColumnType::ListInt => list(&Value::is_i64),
    }
}

/// The first `(product, row, column)` where `other` differs from `first`, else
/// how many of `first`'s rows were compared: every row, or with `upto` its
/// first `other` holds, through at least its last knowable at or before `upto`
/// (a product with no instant column, its first rows alone).
fn differs(
    manifest: &Manifest,
    first: &Played,
    other: &BTreeMap<String, Vec<Value>>,
    upto: Option<i64>,
) -> Result<usize, (String, usize, String)> {
    let [knowable, ..] = taji_plugin::KERNELS;
    let none = Vec::new();
    let stamped = first.stamped(manifest);
    let mut compared = 0;
    for decl in &manifest.products {
        let b = other.get(&decl.name).unwrap_or(&none);
        let rows = first.rows.get(&decl.name).unwrap_or(&none);
        // A batch is noted handed before the plugin reads it, so a stamp here may be
        // later than the kernel's: a row stamped past `upto` may still be in the half.
        let a: Vec<&Value> = match upto {
            Some(last) if decl.columns.iter().any(|c| c.name == instant_column(decl)) => {
                let kept = |s: &Value| s[knowable].as_i64().is_none_or(|t| t <= last);
                let through = (stamped[&decl.name].iter()).rposition(kept);
                let n = b.len().max(through.map_or(0, |i| i + 1));
                rows.iter().take(n).collect()
            }
            Some(_) => rows.iter().take(b.len()).collect(),
            None => rows.iter().collect(),
        };
        if let Some(i) = (0..a.len().min(b.len())).find(|&i| *a[i] != b[i]) {
            let (x, y) = (a[i].as_object(), b[i].as_object());
            let column = decl
                .columns
                .iter()
                .find(|c| x.and_then(|x| x.get(&c.name)) != y.and_then(|y| y.get(&c.name)))
                .map_or_else(|| "a column".into(), |c| format!("column `{}`", c.name));
            return Err((decl.name.clone(), i, column));
        }
        if a.len() != b.len() {
            let i = a.len().min(b.len());
            return Err((
                decl.name.clone(),
                i,
                format!("(one run has {} rows, the other {})", a.len(), b.len()),
            ));
        }
        compared += a.len();
    }
    Ok(compared)
}

/// A depth book's scope, as `GET /get/depth` states it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scope {
    levels: Option<u32>,
    venues: Option<Vec<String>>,
}

/// A fixture's batch.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Batch {
    pub(crate) knowable_utc: i64,
    pub(crate) spot: Option<String>,
    pub(crate) scope: Option<Scope>,
    /// Why the item's book is gone, with no rows.
    pub(crate) shut: Option<String>,
    pub(crate) rows: Vec<Value>,
}

/// One line of a fixture after its header: a batch index into `Fixture::batches`,
/// or `n` rows lost before the next batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Batch(usize),
    Lost(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fixture {
    /// `<class>:<symbol>`.
    pub(crate) item: String,
    pub(crate) batches: Vec<Batch>,
    pub(crate) entries: Vec<Entry>,
}

/// Each `fixtures/<product>.jsonl`, by product.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fixtures(pub(crate) BTreeMap<String, Fixture>);

impl Fixtures {
    /// The batches at or before the last instant every fixture's own first
    /// half reaches (an instant's batches kept whole), so no fixture plays past
    /// another's, and that instant; or why a run on it compares nothing: a
    /// fixture's half holds no batch, or every fixture's holds every one.
    fn halved(&self) -> Result<(Self, i64), &'static str> {
        let own = |f: &Fixture| {
            let mut keep = f.batches.len() / 2;
            while keep > 0
                && f.batches.get(keep).map(|b| b.knowable_utc)
                    == Some(f.batches[keep - 1].knowable_utc)
            {
                keep += 1;
            }
            keep
        };
        let held: usize = self.0.values().map(own).sum();
        if held == self.0.values().map(|f| f.batches.len()).sum::<usize>() {
            return Err("every batch is at one knowable_utc");
        }
        let last = (self.0.values())
            .map(|f| own(f).checked_sub(1).map(|i| f.batches[i].knowable_utc))
            .min()
            .flatten()
            .ok_or("half of the batches holds none")?;
        let mut half = self.clone();
        for f in half.0.values_mut() {
            let keep = f.batches.partition_point(|b| b.knowable_utc <= last);
            f.batches.truncate(keep);
            if keep == 0 {
                f.entries.clear();
            } else if let Some(pos) = f.entries.iter().position(|&e| e == Entry::Batch(keep - 1)) {
                f.entries.truncate(pos + 1);
            }
        }
        Ok((half, last))
    }

    /// The item `product` is subscribed on: that of the first fixture whose
    /// class a `[[sources]]` row of `product` names, else the first fixture's.
    fn item_of(&self, manifest: &Manifest, product: &str) -> &str {
        let mut items = self.0.values().map(|f| f.item.as_str());
        let classes: Vec<&str> = (manifest.sources.iter())
            .flat_map(|source| source.reads.iter().flatten())
            .filter(|read| read.product == product)
            .map(|read| read.class.as_str())
            .collect();
        let named = items.clone().find(|item| {
            item.split_once(':')
                .is_some_and(|(c, _)| classes.contains(&c))
        });
        named.or_else(|| items.next()).unwrap_or_default()
    }

    /// The fixture an ask of `product` on `query` reads: one `manifest`
    /// reads, whose item `query`'s `symbols` names.
    fn of(&self, manifest: &Manifest, product: &str, query: &str) -> Option<&Fixture> {
        let fixture = self.0.get(product).filter(|_| manifest.reads(product))?;
        (word(query, "symbols").as_deref() == Some(fixture.item.as_str())).then_some(fixture)
    }
}

/// `key`'s value in `query`, percent-decoded.
fn word(query: &str, key: &str) -> Option<String> {
    let (_, value) =
        (query.split('&').filter_map(|pair| pair.split_once('='))).find(|(k, _)| *k == key)?;
    Some(
        percent_encoding::percent_decode_str(value)
            .decode_utf8_lossy()
            .into_owned(),
    )
}

/// `dir`'s fixtures, or the `rows` line that refuses one.
pub(crate) fn fixtures(dir: &Path, manifest: &Manifest) -> Result<Fixtures, String> {
    let held = dir.join("fixtures");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&held)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    paths.sort();
    if paths.is_empty() {
        return Err(fail(
            "rows",
            &format!("no fixture in {}", held.display()),
            "write fixtures/<product>.jsonl for a product its manifest reads",
        ));
    }
    let mut out = Fixtures::default();
    for path in paths {
        let product = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let named = format!("fixtures/{product}.jsonl");
        if !manifest.reads(&product) {
            return Err(fail(
                "rows",
                &format!("{named}: `{product}` is not a product taji-plugin.toml reads"),
                "name it after a product of [grants] reads, or delete it",
            ));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| fail("rows", &format!("{named}: {e}"), "make it readable"))?;
        let fixture = parse(&product, &text).map_err(|why| fail("rows", &format!("{named} {why}"), "write it as check's fixture: line 1 {\"item\"}, then one batch {\"knowable_utc\", \"spot\"?, \"scope\"?, \"shut\"?, \"rows\"} a line, ascending"))?;
        out.0.insert(product, fixture);
    }
    Ok(out)
}

/// One fixture's text; `line <n>: <why>` for its first line off its form.
pub(crate) fn parse(product: &str, text: &str) -> Result<Fixture, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Head {
        item: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Lost {
        lost: u64,
    }
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let Some((_, head)) = lines.next() else {
        return Err("line 1: the file is empty".into());
    };
    let item = serde_json::from_str::<Head>(head)
        .map_err(|e| format!("line 1: {e}"))?
        .item;
    if !item
        .split_once(':')
        .is_some_and(|(class, symbol)| !class.is_empty() && !symbol.is_empty())
    {
        return Err(format!("line 1: item `{item}` is not `<class>:<symbol>`"));
    }
    let mut batches: Vec<Batch> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for (i, line) in lines {
        let at = |why: String| format!("line {}: {why}", i + 1);
        if let Ok(Lost { lost }) = serde_json::from_str::<Lost>(line) {
            if taji_host::kind(product) == Some(Kind::Snapshot) {
                return Err(at(format!(
                    "a `lost` line is for `trades`: `{product}` keeps only its newest state"
                )));
            }
            entries.push(Entry::Lost(lost));
            continue;
        }
        let batch = serde_json::from_str::<Batch>(line).map_err(|e| at(e.to_string()))?;
        if let Some(spot) = &batch.spot
            && rust_decimal::Decimal::from_str(spot).is_err()
        {
            return Err(at(format!("spot `{spot}` is not a decimal string")));
        }
        if batch.shut.is_some() && !batch.rows.is_empty() {
            return Err(at("a `shut` batch holds no rows".into()));
        }
        if let Some(last) = batches.last()
            && batch.knowable_utc < last.knowable_utc
        {
            return Err(at(format!(
                "knowable_utc {} is before {}",
                batch.knowable_utc, last.knowable_utc
            )));
        }
        entries.push(Entry::Batch(batches.len()));
        batches.push(batch);
    }
    Ok(Fixture {
        item,
        batches,
        entries,
    })
}

/// Cargo's target directory for the plugin at `dir`: `$CARGO_TARGET_DIR`, else `<dir>/target`.
pub(crate) fn target_dir(dir: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| dir.join("target"), PathBuf::from)
}

/// `run[0]`: a file in `dir`, else the newer of its `debug` and `release`
/// builds under `target`, refused when older than a source of `dir`, else a
/// program on `PATH`.
pub(crate) fn program(dir: &Path, run0: &str, target: &Path) -> Result<PathBuf, String> {
    let names = [
        run0.to_string(),
        format!("{run0}{}", std::env::consts::EXE_SUFFIX),
    ];
    let local = names.iter().map(|n| dir.join(n)).find(|p| p.is_file());
    let built = || {
        (["debug", "release"].iter())
            .flat_map(|profile| names.iter().map(move |n| target.join(profile).join(n)))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max_by_key(|(modified, _)| *modified)
    };
    let path = || {
        let path = std::env::var_os("PATH")?;
        let bare = Path::new(run0).components().count() == 1;
        std::env::split_paths(&path)
            .flat_map(|d| names.iter().map(move |n| d.join(n)))
            .find(|p| bare && p.is_file())
    };
    if let Some((modified, built)) = local.is_none().then(built).flatten() {
        let deps = built.with_file_name(format!("{run0}.d"));
        if let Some(source) = newer_dep(&deps, modified) {
            return Err(format!(
                "{} is newer than {}, so that binary is not its build",
                source.display(),
                built.display()
            ));
        }
        return Ok(built);
    }
    local.or_else(path).ok_or_else(|| {
        format!(
            "[process] `run[0]` `{run0}` is neither a file in {}, nor built under {} or {}, nor a program on PATH",
            dir.display(),
            target.join("debug").display(),
            target.join("release").display()
        )
    })
}

/// The newest dep cargo's dep-info file `deps` lists (its first line,
/// `<bin>: <dep> <dep> …`, a space in a path escaped `\ `) modified after
/// `than`; none without the file, as nothing then says what the build read.
fn newer_dep(deps: &Path, than: SystemTime) -> Option<PathBuf> {
    let text = std::fs::read_to_string(deps).ok()?;
    let line = text.lines().next()?.replace("\\ ", "\0");
    let (_, listed) = line.split_once(": ")?;
    listed
        .split_whitespace()
        .map(|dep| PathBuf::from(dep.replace('\0', " ")))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .filter(|(modified, _)| *modified > than)
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, p)| p)
}

/// One run of the plugin at `dir` on `fixtures`, its home `target/check/<name>`.
async fn play(
    dir: &Path,
    manifest: &Manifest,
    fixtures: &Fixtures,
    name: &str,
) -> Result<Played, Failed> {
    let (process, played, moved) = start(dir, manifest, fixtures, name).await?;
    let played = subscribe(&process, manifest, fixtures, &played, &moved).await;
    process.stop().await;
    played
}

/// The plugin at `dir` started, its home `target/check/<name>`, its asks
/// answered from `fixtures` and its pushes, ends and exit recorded.
async fn start(
    dir: &Path,
    manifest: &Manifest,
    fixtures: &Fixtures,
    name: &str,
) -> Result<(Process, Arc<Mutex<Played>>, Arc<Notify>), Failed> {
    let decl = manifest
        .process
        .as_ref()
        .expect("manifest() held [process]");
    let program = program(dir, &decl.run[0], &target_dir(dir))
        .map_err(|why| Failed::Hello { why, fix: BUILD })?;
    let gate = taji_host::sandbox::probe();
    let spec = Spec {
        id: manifest.id.clone(),
        argv: std::iter::once(program.to_string_lossy().into_owned())
            .chain(decl.run[1..].iter().cloned())
            .collect(),
        code: dir.to_path_buf(),
        home: dir.join("target/check").join(name),
        call_timeout: Duration::from_secs(decl.call_timeout_s),
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: vec![program],
        env: Vec::new(),
        python: None,
    };
    let process = Process::new(spec, &gate);
    let played = Arc::new(Mutex::new(Played::default()));
    let moved = Arc::new(Notify::new());
    let fixtures = Arc::new(fixtures.clone());
    let (m, f, p) = (manifest.clone(), fixtures.clone(), played.clone());
    process.on_ask(move |kind, body| {
        let answer = (kind == "get")
            .then(|| answer(&m, &f, &body))
            .flatten()
            .ok_or_else(|| refuse(&p, &kind, &body));
        if let Ok(ok) = &answer {
            let mut held = lock(&p);
            held.newest = held.newest.max(ok["knowable_utc"].as_i64());
        }
        Box::pin(std::future::ready(answer))
    });
    let (m, f, p) = (manifest.clone(), fixtures.clone(), played.clone());
    process.on_stream(move |product, query, every| {
        let body = json!({ "product": product, "query": query });
        if let Some(refusal) = crate::wire::plugin_feed::refusal(product, query, every) {
            let said = format!("stream {product}?{query}");
            lock(&p).refused.push((said, refusal.clone()));
            return Err(refusal);
        }
        let fixture = f
            .of(&m, product, query)
            .ok_or_else(|| refuse(&p, "stream", &body))?;
        let (tx, rx) = mpsc::channel(FED_DEPTH);
        let items: Vec<(Option<i64>, Fed)> = (fixture.entries.iter())
            .map(|entry| match entry {
                Entry::Batch(i) => {
                    let b = &fixture.batches[*i];
                    if let Some(reason) = &b.shut {
                        let fed = Fed::Shut {
                            knowable_ms: b.knowable_utc * 1000,
                            symbol: fixture.item.clone(),
                            reason: reason.clone(),
                        };
                        return (Some(b.knowable_utc), fed);
                    }
                    let fed = Fed::Json {
                        knowable_utc: b.knowable_utc,
                        knowable_ms: b.knowable_utc * 1000,
                        symbol: None,
                        rows: b.rows.clone(),
                        spot: b.spot.clone(),
                        scope: b.scope.as_ref().map(|s| json!(s)),
                    };
                    (Some(b.knowable_utc), fed)
                }
                Entry::Lost(n) => (None, Fed::Lost(*n)),
            })
            .collect();
        let p = p.clone();
        tokio::spawn(async move {
            for (knowable, fed) in items {
                // Noted before the send, so no row the batch led to is stamped earlier.
                {
                    let mut held = lock(&p);
                    held.newest = held.newest.max(knowable);
                }
                if tx.send(fed).await.is_err() {
                    return;
                }
                lock(&p).last_handed = Some(tokio::time::Instant::now());
            }
            let end = Refusal::new(503, "lapsed", "the fixture's batches are played");
            let _ = tx.send(Fed::End(end)).await;
        });
        Ok(rx)
    });
    let names: Vec<String> = manifest.products.iter().map(|d| d.name.clone()).collect();
    let (p, n, said) = (played.clone(), names.clone(), moved.clone());
    process.on_message(move |kind, body| {
        let Some(product) = (body["sub"].as_u64())
            .and_then(|s| usize::try_from(s).ok()?.checked_sub(1))
            .and_then(|i| n.get(i))
        else {
            return;
        };
        let mut played = lock(&p);
        match kind {
            "push" => {
                let rows = body["rows"].as_array().cloned().unwrap_or_default();
                let newest = played.newest;
                (played.handed.entry(product.clone()).or_default())
                    .extend(rows.iter().map(|_| newest));
                played.rows.entry(product.clone()).or_default().extend(rows);
            }
            "end" => {
                played.ended.insert(product.clone(), body.clone());
                said.notify_one();
            }
            _ => {}
        }
    });
    let (p, said) = (played.clone(), moved.clone());
    process.on_life(move |life| {
        if matches!(life, Life::Exited | Life::Off(_)) {
            lock(&p).exited = true;
            said.notify_one();
        }
    });
    let started = match tokio::time::timeout(HELLO_WAIT, process.start()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(why)) => Err(Failed::Hello {
            why,
            fix: SAY_HELLO,
        }),
        Err(_) => Err(Failed::Hello {
            why: format!("no hello in {} s", HELLO_WAIT.as_secs()),
            fix: SAY_HELLO,
        }),
    };
    if let Err(failed) = started {
        process.stop().await;
        return Err(failed);
    }
    Ok((process, played, moved))
}

/// Subscribes each product `live` on its own fixture's item (`Fixtures::item_of`), then waits for every end.
async fn subscribe(
    process: &Process,
    manifest: &Manifest,
    fixtures: &Fixtures,
    played: &Arc<Mutex<Played>>,
    moved: &Notify,
) -> Result<Played, Failed> {
    let rows_fail = |why: String, fix: &'static str| Failed::Rows { why, fix };
    let subs: Vec<Value> = (manifest.products.iter().enumerate())
        .map(|(i, d)| {
            let product = format!("{}.{}", manifest.id, d.name);
            let item = fixtures.item_of(manifest, &product);
            let (class, asked) = item.split_once(':').unwrap_or_default();
            json!({ "sub": i + 1, "source": manifest.id, "product": product, "class": class, "asked": asked, "words": {} })
        })
        .collect();
    process
        .call("subscribe", json!({ "subs": subs }))
        .await
        .map_err(|r| {
            rows_fail(
                format!(
                    "its subscribe was refused {} {}: {}",
                    r.status, r.error, r.reason
                ),
                "answer subscribe ok {}",
            )
        })?;
    let subscribed = tokio::time::Instant::now();
    let due = |held: &Played| held.last_handed.unwrap_or(subscribed).max(subscribed) + LIVE_WAIT;
    loop {
        let deadline;
        {
            let mut held = lock(played);
            if held.ended.len() == manifest.products.len() {
                return Ok(std::mem::take(&mut *held));
            }
            if held.exited {
                return Err(rows_fail(
                    "its process exited before every live ended".into(),
                    "see its log under target/check",
                ));
            }
            deadline = due(&held);
        }
        if tokio::time::timeout_at(deadline, moved.notified())
            .await
            .is_err()
        {
            let held = lock(played);
            if due(&held) > tokio::time::Instant::now() {
                continue;
            }
            let open: Vec<&str> = (manifest.products.iter())
                .filter(|d| !held.ended.contains_key(&d.name))
                .map(|d| d.name.as_str())
                .collect();
            return Err(rows_fail(
                format!(
                    "{} did not end in {} s after its last batch was handed",
                    open.join(", "),
                    LIVE_WAIT.as_secs()
                ),
                "return from live when its feed ends",
            ));
        }
    }
}

/// A `get`'s answer from its fixture: the newest batch knowable at its `at`
/// (no `at`, the newest), none an empty `rows`.
fn answer(manifest: &Manifest, fixtures: &Fixtures, body: &Value) -> Option<Value> {
    let (product, query) = (body["product"].as_str()?, body["query"].as_str()?);
    let fixture = fixtures.of(manifest, product, query)?;
    let at = match word(query, "at") {
        Some(at) => Some(at.parse::<i64>().ok()?),
        None => None,
    };
    let newest = (fixture.batches.iter())
        .rev()
        .find(|b| at.is_none_or(|at| b.knowable_utc <= at));
    let knowable_utc = at.or(newest.map(|b| b.knowable_utc)).unwrap_or_default();
    let mut ok = json!({ "rows": newest.map_or(&[][..], |b| b.rows.as_slice()), "knowable_utc": knowable_utc });
    if let Some(spot) = newest.and_then(|b| b.spot.as_ref()) {
        ok["spot"] = json!(spot);
    }
    if let Some(scope) = newest.and_then(|b| b.scope.as_ref()) {
        ok["scope"] = json!(scope);
    }
    Some(ok)
}

/// Records the ask `kind` of `body` refused, and refuses it.
fn refuse(played: &Mutex<Played>, kind: &str, body: &Value) -> Refusal {
    let product = body["product"].as_str().unwrap_or_default();
    let query = body["query"].as_str().unwrap_or_default();
    let said = format!("{kind} {product}?{query}");
    let refusal = Refusal::new(
        403,
        "not_granted",
        format!("taji plugin check answers {said} from no fixture"),
    );
    lock(played).refused.push((said, refusal.clone()));
    refusal
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOY: &str = r#"
id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["toy"]

[grants]
reads = ["chains"]

[[products]]
name = "levels"
description = "A toy."
shape = "values"
columns = [
  { name = "ts_utc", type = "int" },
  { name = "spot", type = "decimal", unit = "price" },
  { name = "price", type = "list<decimal>", unit = "price" },
  { name = "size", type = "list<float>" },
  { name = "note", type = "string", nullable = true },
]
"#;

    fn toy() -> Manifest {
        Manifest::try_parse(TOY).unwrap()
    }

    fn row() -> Value {
        json!({ "ts_utc": 1, "spot": "6000.5", "price": ["1", "2"], "size": [0.5, 1.0], "note": null })
    }

    fn lines(dir: &Path) -> Vec<String> {
        let mut said = Vec::new();
        steps(dir, false, &mut |line| said.push(line));
        said
    }

    #[test]
    fn plugin_check_fails_a_bad_manifest_and_skips_every_later_step() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("taji-plugin.toml"),
            TOY.replace("type = \"int\"", "type = \"integer\""),
        )
        .unwrap();
        let said = lines(tmp.path());
        assert!(
            said[0].starts_with("FAIL manifest: taji-plugin.toml: "),
            "{said:?}"
        );
        assert!(said[0].contains(" — "), "{said:?}");
        assert_eq!(
            said.last().unwrap(),
            "not proven: shader, hello, rows, determinism, prefix, read, scripts, draw, budget (manifest failed)"
        );
        let rest: Vec<&str> = said[1..said.len() - 1]
            .iter()
            .map(|l| l.split(':').next().unwrap())
            .collect();
        assert_eq!(
            rest,
            [
                "SKIP shader",
                "SKIP hello",
                "SKIP rows",
                "SKIP determinism",
                "SKIP prefix",
                "SKIP read",
                "SKIP scripts",
                "SKIP draw",
                "SKIP budget"
            ]
        );
        assert_eq!(said.iter().filter(|l| l.starts_with("FAIL ")).count(), 1);
    }

    #[test]
    fn plugin_check_fails_a_layer_read_live_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let text = format!(
            "{TOY}\n[[sources]]\nid = \"toy\"\nreads = [\n  {{ class = [\"equity\", \"crypto\"], product = \"toy.levels\", span = \"live\", delay_s = 0 }},\n  {{ class = \"equity\", product = \"toy.levels\", span = \"history\" }},\n]\n\n[[ui.layers]]\nid = \"toy.walls\"\nlabel = \"Walls\"\nproduct = \"toy.levels\"\nrenderer = \"taji.levels\"\n"
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), &text).unwrap();
        let said = lines(tmp.path());
        assert_eq!(
            said[0],
            "FAIL manifest: `toy.walls` draws `toy.levels` over the view, a history read, and crypto reads it live alone — add `{ class = \"crypto\", product = \"toy.levels\", span = \"history\" }` to [reads], or store the product (`store = true`)",
            "{said:?}"
        );
        assert_eq!(said.iter().filter(|l| l.starts_with("FAIL ")).count(), 1);

        let stored = text.replace("shape = \"values\"", "shape = \"values\"\nstore = true");
        std::fs::write(tmp.path().join("taji-plugin.toml"), stored).unwrap();
        assert_eq!(lines(tmp.path())[0], "PASS manifest");
    }

    fn shaded(dir: &Path, source: Option<&str>) -> Vec<String> {
        let text = format!(
            "{TOY}\n[[ui.layers]]\nid = \"toy.walls\"\nlabel = \"Walls\"\nproduct = \"toy.levels\"\nrenderer = \"ui/walls.js\"\n{}",
            source.map_or("", |_| "shader = \"ui/walls.wgsl\"\n")
        );
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(dir.join("taji-plugin.toml"), &text).unwrap();
        if let Some(source) = source {
            std::fs::write(dir.join("ui/walls.wgsl"), source).unwrap();
        }
        let mut said = Vec::new();
        shader(dir, &Manifest::try_parse(&text).unwrap(), &mut |l| {
            said.push(l)
        });
        said
    }

    #[test]
    fn plugin_check_shader_passes_writes_its_module_fails_at_a_line_and_skips_none() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            shaded(tmp.path(), None),
            ["SKIP shader: it declares no shader"]
        );

        let plain = "fn shade(in: ShadeIn) -> vec4f {\n  return in.base;\n}\n";
        assert_eq!(
            shaded(tmp.path(), Some(plain)),
            ["PASS shader: toy.walls (target/check/shader/walls.wgsl)"]
        );
        let written =
            std::fs::read_to_string(tmp.path().join("target/check/shader/walls.wgsl")).unwrap();
        assert!(
            written.starts_with("fn layer_shade(r_spot: f32"),
            "{written}"
        );
        assert!(written.ends_with(plain), "{written}");

        let looped = "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  for (var i = 0; i < 4; i++) { c *= 0.9; }\n  return c;\n}\n";
        let said = shaded(tmp.path(), Some(looped));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("FAIL shader: toy.walls line 3: loops are not allowed: "),
            "{said:?}"
        );
        assert!(said[0].ends_with(" — edit ui/walls.wgsl"), "{said:?}");
    }

    #[test]
    fn plugin_check_fails_a_row_missing_a_column_naming_product_row_and_column() {
        let m = toy();
        let mut played = Played::default();
        let mut missing = row();
        missing.as_object_mut().unwrap().remove("spot");
        played.rows.insert("levels".into(), vec![row(), missing]);
        played
            .ended
            .insert("levels".into(), json!({ "error": "lapsed" }));
        let line = played.rows_fit(&m).unwrap_err();
        assert!(
            line.starts_with("FAIL rows: levels row 1 column `spot` is missing or null — "),
            "{line}"
        );

        let mut uneven = row();
        uneven["size"] = json!([0.5]);
        played.rows.insert("levels".into(), vec![uneven]);
        let line = played.rows_fit(&m).unwrap_err();
        assert!(
            line.contains("levels row 0 column `size` holds 1 items, `price` 2"),
            "{line}"
        );

        let mut typed = row();
        typed["spot"] = json!(6000.5);
        played.rows.insert("levels".into(), vec![typed]);
        assert!(
            played
                .rows_fit(&m)
                .unwrap_err()
                .contains("column `spot` is not a decimal")
        );

        played.rows.insert("levels".into(), Vec::new());
        assert!(
            played
                .rows_fit(&m)
                .unwrap_err()
                .contains("levels pushed no row")
        );

        played.rows.insert("levels".into(), vec![row()]);
        assert_eq!(played.rows_fit(&m), Ok(()));
        played.refused.push((
            "get bars?symbols=x".into(),
            Refusal::new(403, "not_granted", "from no fixture"),
        ));
        assert!(
            played
                .rows_fit(&m)
                .unwrap_err()
                .contains("`get bars?symbols=x` was refused 403 not_granted")
        );
    }

    fn played(rows: Vec<Value>) -> Played {
        Played {
            rows: BTreeMap::from([("levels".to_string(), rows)]),
            ..Played::default()
        }
    }

    #[test]
    fn plugin_check_fails_a_non_deterministic_row_and_a_prefix_that_differs() {
        let m = toy();
        let first = played(vec![row(), row()]);
        let mut changed = row();
        changed["size"] = json!([0.5, 2.0]);
        let line = compared(&m, &first, Ok(played(vec![row(), changed.clone()])), None);
        assert!(
            line.starts_with(
                "FAIL determinism: levels row 1 column `size` differs on a second run — "
            ),
            "{line}"
        );
        assert_eq!(
            compared(&m, &first, Ok(played(vec![row(), row()])), None),
            "PASS determinism"
        );
        let fewer = compared(&m, &first, Ok(played(vec![row()])), None);
        assert!(
            fewer.contains("(one run has 2 rows, the other 1)"),
            "{fewer}"
        );
    }

    fn at(ts: i64) -> Value {
        let mut row = row();
        row["ts_utc"] = json!(ts);
        row
    }

    /// `toy` with a second product `b`, and a run's rows of `levels` and `b`.
    fn pair(levels: &[i64], b: &[i64]) -> (Manifest, Played) {
        let text = format!(
            "{TOY}\n[[products]]\nname = \"b\"\ndescription = \"B.\"\nshape = \"values\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"spot\", type = \"decimal\", unit = \"price\" }}]\n"
        );
        let rows = |at: &[i64]| {
            (at.iter())
                .map(|&t| json!({ "ts_utc": t, "spot": "6000.5" }))
                .collect()
        };
        let mut played = played(levels.iter().map(|&t| self::at(t)).collect());
        played.rows.insert("b".into(), rows(b));
        (Manifest::try_parse(&text).unwrap(), played)
    }

    #[test]
    fn plugin_check_prefix_holds_the_half_to_the_full_runs_rows_up_to_its_last_instant() {
        let m = toy();
        let first = played(vec![at(1), at(2), at(3), at(4)]);
        let prefix = |half: Vec<Value>| compared(&m, &first, Ok(played(half)), Some(2));
        assert_eq!(prefix(vec![at(1), at(2)]), "PASS prefix");
        let mut changed = at(2);
        changed["size"] = json!([0.5, 2.0]);
        let line = prefix(vec![at(1), changed]);
        assert!(
            line.starts_with("FAIL prefix: levels row 1 column `size` differs on the first half of the batches — "),
            "{line}"
        );
    }

    #[test]
    fn plugin_check_prefix_fails_a_back_filled_product_alone_or_beside_an_honest_one() {
        let first = played(vec![at(1), at(2), at(3), at(4)]);
        let back = compared(&toy(), &first, Ok(played(Vec::new())), Some(2));
        assert!(back.starts_with("FAIL prefix: levels row 0 "), "{back}");
        let (m, first) = pair(&[1, 2, 3, 4], &[1, 2, 3, 4]);
        let (_, half) = pair(&[1, 2], &[]);
        let line = compared(&m, &first, Ok(half), Some(2));
        assert!(line.starts_with("FAIL prefix: b row 0 "), "{line}");
    }

    /// `levels` rows at `at`, each pushed once the batch at `after(t)` was handed.
    fn pushed(at: &[i64], after: impl Fn(i64) -> i64) -> Played {
        let mut played = played(at.iter().map(|&t| self::at(t)).collect());
        let handed = at.iter().map(|&t| Some(after(t))).collect();
        played.handed.insert("levels".into(), handed);
        played
    }

    #[test]
    fn plugin_check_prefix_holds_a_row_knowable_at_the_newest_batch_handed_before_it() {
        let m = toy();
        // Each second's row is pushed once the next second's batch closes it.
        let first = pushed(&[1, 2, 3, 4], |t| t + 1);
        assert_eq!(
            compared(&m, &first, Ok(pushed(&[1], |t| t + 1)), Some(2)),
            "PASS prefix"
        );
        // A row pushed as its own second's batch was handed holds on the half.
        let first = pushed(&[1, 2, 3, 4], |t| t);
        let missing = compared(&m, &first, Ok(pushed(&[1], |t| t)), Some(2));
        assert!(
            missing.starts_with("FAIL prefix: levels row 1 "),
            "{missing}"
        );
        let mut changed = pushed(&[1, 2], |t| t);
        changed.rows.get_mut("levels").unwrap()[1]["size"] = json!([0.5, 2.0]);
        let line = compared(&m, &first, Ok(changed), Some(2));
        assert!(
            line.starts_with("FAIL prefix: levels row 1 column `size` differs "),
            "{line}"
        );
    }

    #[test]
    fn plugin_check_prefix_skips_a_warm_up_past_the_half_unless_another_product_compares() {
        let m = toy();
        let first = played(vec![at(3), at(4)]);
        assert_eq!(
            compared(&m, &first, Ok(played(Vec::new())), Some(2)),
            "SKIP prefix: nothing compared: no row at or before the half's last instant; widen the fixture"
        );
        let (m, first) = pair(&[1, 2, 3, 4], &[3, 4]);
        let (_, half) = pair(&[1, 2], &[]);
        assert_eq!(compared(&m, &first, Ok(half), Some(2)), "PASS prefix");
    }

    #[test]
    fn plugin_check_prefix_passes_a_product_of_one_fixture_beside_a_denser_one() {
        let fixture = |item: &str, at: &[i64]| {
            let lines = at
                .iter()
                .map(|t| format!("{{\"knowable_utc\":{t},\"rows\":[]}}\n"));
            parse(
                "x",
                &format!("{{\"item\":\"{item}\"}}\n{}", lines.collect::<String>()),
            )
            .unwrap()
        };
        let full = Fixtures(BTreeMap::from([
            (
                "chains".to_string(),
                fixture("index:$SPX", &[800, 860, 920, 980]),
            ),
            (
                "trades".to_string(),
                fixture("index:$SPX", &[801, 802, 802, 804, 805]),
            ),
        ]));
        let (half, last) = full.halved().unwrap();
        // `levels` pushes a row at each chains batch, from chains alone.
        let levels = |f: &Fixtures| {
            played(
                f.0["chains"]
                    .batches
                    .iter()
                    .map(|b| at(b.knowable_utc))
                    .collect(),
            )
        };
        assert_eq!(
            compared(&toy(), &levels(&full), Ok(levels(&half)), Some(last)),
            "PASS prefix"
        );
    }

    #[test]
    fn plugin_check_parses_a_fixture_and_answers_a_get_as_of_its_at() {
        let text = concat!(
            "{\"item\":\"index:$SPX\"}\n",
            "{\"knowable_utc\":100,\"spot\":\"6000.5\",\"rows\":[{\"a\":1}]}\n",
            "{\"knowable_utc\":160,\"rows\":[{\"a\":2}]}\n",
        );
        let fixture = parse("chains", text).unwrap();
        assert_eq!(fixture.item, "index:$SPX");
        assert_eq!(fixture.batches.len(), 2);
        assert_eq!(fixture.batches[0].spot.as_deref(), Some("6000.5"));

        let fixtures = Fixtures(BTreeMap::from([("chains".to_string(), fixture)]));
        let m = toy();
        let get = |query: &str| {
            answer(
                &m,
                &fixtures,
                &json!({ "product": "chains", "query": query }),
            )
        };
        assert_eq!(
            get("symbols=index:%24SPX&at=159"),
            Some(json!({ "rows": [{ "a": 1 }], "knowable_utc": 159, "spot": "6000.5" }))
        );
        assert_eq!(
            get("symbols=index:%24SPX&at=99"),
            Some(json!({ "rows": [], "knowable_utc": 99 }))
        );
        assert_eq!(
            get("symbols=index:%24SPX"),
            Some(json!({ "rows": [{ "a": 2 }], "knowable_utc": 160 }))
        );
        assert_eq!(get("symbols=index:%24NDX"), None);
        assert_eq!(fixtures.halved().unwrap().0.0["chains"].batches.len(), 1);

        for (bad, why) in [
            ("", "line 1: the file is empty"),
            (
                "{\"item\":\"SPX\"}",
                "line 1: item `SPX` is not `<class>:<symbol>`",
            ),
            (
                "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":5,\"rows\":[]}\n{\"knowable_utc\":4,\"rows\":[]}",
                "line 3: knowable_utc 4 is before 5",
            ),
            (
                "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":5,\"spot\":\"x\",\"rows\":[]}",
                "line 2: spot `x` is not a decimal string",
            ),
        ] {
            assert_eq!(parse("chains", bad).unwrap_err(), why);
        }
        assert!(
            parse("chains", "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":5}")
                .unwrap_err()
                .starts_with("line 2: missing field `rows`")
        );
    }

    #[test]
    fn plugin_check_reads_a_batchs_depth_scope_and_answers_a_get_with_it() {
        let text = concat!(
            "{\"item\":\"equity:SPY\"}\n",
            "{\"knowable_utc\":100,\"scope\":{\"levels\":10,\"venues\":[\"XNAS\"]},\"rows\":[]}\n",
            "{\"knowable_utc\":101,\"scope\":{\"levels\":null,\"venues\":null},\"rows\":[]}\n",
        );
        let fixture = parse("depth", text).unwrap();
        let fixtures = Fixtures(BTreeMap::from([("depth".to_string(), fixture)]));
        let m = Manifest::try_parse(&TOY.replace("\"chains\"", "\"depth\"")).unwrap();
        let get = |at: i64| {
            let query = format!("symbols=equity:SPY&at={at}");
            answer(
                &m,
                &fixtures,
                &json!({ "product": "depth", "query": query }),
            )
            .unwrap()
        };
        assert_eq!(
            get(100)["scope"],
            json!({ "levels": 10, "venues": ["XNAS"] })
        );
        assert_eq!(get(101)["scope"], json!({ "levels": null, "venues": null }));
        assert!(get(99).get("scope").is_none());
        for bad in [r#"{"levels":"ten"}"#, r#"{"levels":10,"depth":1}"#] {
            let text = format!(
                "{{\"item\":\"equity:SPY\"}}\n{{\"knowable_utc\":5,\"scope\":{bad},\"rows\":[]}}"
            );
            assert!(parse("depth", &text).unwrap_err().starts_with("line 2: "));
        }
    }

    #[test]
    fn plugin_check_takes_batches_at_one_instant_and_halves_between_instants() {
        let text = concat!(
            "{\"item\":\"equity:TOY\"}\n",
            "{\"knowable_utc\":100,\"rows\":[{\"a\":1}]}\n",
            "{\"knowable_utc\":101,\"rows\":[{\"a\":2}]}\n",
            "{\"knowable_utc\":101,\"rows\":[{\"a\":3}]}\n",
            "{\"knowable_utc\":102,\"rows\":[{\"a\":4}]}\n",
        );
        let fixture = parse("trades", text).unwrap();
        assert_eq!(fixture.batches.len(), 4);
        let (half, last) = Fixtures(BTreeMap::from([("trades".to_string(), fixture)]))
            .halved()
            .unwrap();
        assert_eq!(last, 101);
        let half = &half.0["trades"];
        assert_eq!(half.batches.len(), 3);
        assert_eq!(
            half.entries,
            [Entry::Batch(0), Entry::Batch(1), Entry::Batch(2)]
        );
    }

    #[test]
    fn plugin_check_skips_prefix_where_halving_leaves_no_batch_or_every_batch() {
        let fixtures = |text: &str| {
            Fixtures(BTreeMap::from([(
                "chains".to_string(),
                parse("chains", text).unwrap(),
            )]))
        };
        let one = fixtures("{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":100,\"rows\":[]}\n");
        assert_eq!(one.halved().err(), Some("half of the batches holds none"));
        let same = fixtures(concat!(
            "{\"item\":\"index:$SPX\"}\n",
            "{\"knowable_utc\":100,\"rows\":[]}\n",
            "{\"knowable_utc\":100,\"rows\":[]}\n",
        ));
        assert_eq!(
            same.halved().err(),
            Some("every batch is at one knowable_utc")
        );
        let two = fixtures(concat!(
            "{\"item\":\"index:$SPX\"}\n",
            "{\"knowable_utc\":100,\"rows\":[]}\n",
            "{\"knowable_utc\":160,\"rows\":[]}\n",
        ));
        assert_eq!(two.halved().map(|(_, last)| last), Ok(100));
    }

    #[test]
    fn plugin_check_fails_a_second_row_at_one_instant_as_the_kernel_drops_it() {
        let m = toy();
        let mut played = played(vec![row(), row()]);
        played
            .ended
            .insert("levels".into(), json!({ "error": "lapsed" }));
        let line = played.rows_fit(&m).unwrap_err();
        assert!(
            line.starts_with(
                "FAIL rows: a second toy.levels row at ts_utc 1, dropped: one row an instant — "
            ),
            "{line}"
        );
        let mut later = row();
        later["ts_utc"] = json!(2);
        played.rows.insert("levels".into(), vec![row(), later]);
        assert_eq!(played.rows_fit(&m), Ok(()));
    }

    #[test]
    fn plugin_check_finds_run0_under_cargos_newer_build() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, target) = (tmp.path().join("plugin"), tmp.path().join("target"));
        let run0 = "toy-check-nowhere";
        let built = |profile: &str, age: u64| {
            let path = target.join(profile).join(run0);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age))
                .unwrap();
            path
        };
        std::fs::create_dir_all(&dir).unwrap();
        let why = program(&dir, run0, &target).unwrap_err();
        for place in [
            dir.display().to_string(),
            target.join("debug").display().to_string(),
            target.join("release").display().to_string(),
            "PATH".into(),
        ] {
            assert!(why.contains(&place), "{why}");
        }

        let release = built("release", 60);
        assert_eq!(program(&dir, run0, &target), Ok(release.clone()));
        let debug = built("debug", 3_600);
        assert_eq!(program(&dir, run0, &target), Ok(release));
        built("release", 7_200);
        assert_eq!(program(&dir, run0, &target), Ok(debug.clone()));

        // Only the deps cargo's dep-info lists judge the binary stale: a
        // newer stray, test module or second binary is not its build's.
        std::fs::create_dir_all(dir.join("src/bin")).unwrap();
        let source = dir.join("src/my main.rs");
        let old = std::fs::File::create(&source).unwrap();
        old.set_modified(std::time::SystemTime::now() - Duration::from_secs(7_200))
            .unwrap();
        for stray in [
            "Cargo.toml",
            "src/.DS_Store",
            "src/tests.rs",
            "src/bin/tool.rs",
        ] {
            std::fs::write(dir.join(stray), "").unwrap();
        }
        assert_eq!(
            program(&dir, run0, &target),
            Ok(debug.clone()),
            "no dep-info: not judged"
        );
        let escaped = |p: &Path| p.display().to_string().replace(' ', "\\ ");
        std::fs::write(
            target.join("debug").join(format!("{run0}.d")),
            format!(
                "{}: {}\n\n{}:\n",
                escaped(&debug),
                escaped(&source),
                escaped(&source)
            ),
        )
        .unwrap();
        assert_eq!(program(&dir, run0, &target), Ok(debug.clone()));
        std::fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(std::time::SystemTime::now())
            .unwrap();
        let why = program(&dir, run0, &target).unwrap_err();
        assert_eq!(
            why,
            format!(
                "{} is newer than {}, so that binary is not its build",
                source.display(),
                debug.display()
            )
        );
        let local = dir.join(run0);
        std::fs::write(&local, "").unwrap();
        assert_eq!(program(&dir, run0, &target), Ok(local));
    }

    #[test]
    fn plugin_check_names_each_skipped_step_once_by_its_reason() {
        let said = |lines: &[&str]| unproven(lines.iter().map(|l| (*l).to_string()));
        assert_eq!(said(&["PASS hello", "FAIL rows: x — y"]), None);
        assert_eq!(
            said(&[
                "PASS scripts",
                "SKIP draw: no WebGPU adapter",
                "SKIP budget: no WebGPU adapter",
                "SKIP prefix: nothing compared: no row; widen the fixture",
            ])
            .as_deref(),
            Some(
                "not proven: draw, budget (no WebGPU adapter), prefix (nothing compared: no row; widen the fixture)"
            )
        );
    }

    #[cfg(unix)]
    fn write_script(dir: &Path, name: &str, body: &str) {
        taji_plugin::script::write_script(&dir.join(name), body);
    }

    #[test]
    fn plugin_check_fails_a_lost_line_in_a_snapshot_fixture() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/chains.jsonl"),
            concat!(
                "{\"item\":\"index:$SPX\"}\n",
                "{\"knowable_utc\":100,\"rows\":[]}\n",
                "{\"lost\":2}\n",
                "{\"knowable_utc\":160,\"rows\":[]}\n",
            ),
        )
        .unwrap();
        let line = fixtures(tmp.path(), &toy()).unwrap_err();
        assert!(
            line.contains("a `lost` line is for `trades`: `chains` keeps only its newest state"),
            "{line}"
        );
    }

    /// A toy plugin over a `trades` fixture that streams `query`, answers each `gap` with a row of it, and ends, also where its ask is refused.
    #[cfg(unix)]
    fn trades_toy(dir: &Path, query: &str) -> Manifest {
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"trades\"]\n",
            "[[products]]\n",
            "name = \"tape\"\n",
            "description = \"A toy.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"from_seq\", type = \"int\" },\n",
            "  { name = \"to_seq\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(dir.join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(dir.join("fixtures")).unwrap();
        std::fs::write(
            dir.join("fixtures/trades.jsonl"),
            concat!(
                "{\"item\":\"equity:TOY\"}\n",
                "{\"knowable_utc\":100,\"rows\":[{\"price\":\"10.0\",\"size\":\"1\"}]}\n",
                "{\"lost\":2}\n",
                "{\"knowable_utc\":101,\"rows\":[{\"price\":\"10.5\",\"size\":\"2\"}]}\n",
            ),
        )
        .unwrap();
        write_script(
            dir,
            "toy.sh",
            &concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      printf '{\"ask\":1,\"stream\":{\"product\":\"trades\",\"query\":\"QUERY\"}}\\n'\n",
                "      ;;\n",
                "    *'\"refusal\":{'*)\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":400,\"error\":\"bad_ask\",\"reason\":\"refused\"}}\\n'\n",
                "      ;;\n",
                "    *'\"gap\":{'*)\n",
                "      from=$(printf '%s' \"$line\" | sed -n 's/.*\"from_seq\":\\([0-9]*\\).*/\\1/p')\n",
                "      to=$(printf '%s' \"$line\" | sed -n 's/.*\"to_seq\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":101,\"from_seq\":%s,\"to_seq\":%s}]}}\\n' \"$from\" \"$to\"\n",
                "      ;;\n",
                "    *'\"end\":{'*)\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            )
            .replace("QUERY", query),
        );
        Manifest::try_parse(manifest_text).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_replays_a_lost_line_in_a_trades_fixture_as_a_gap() {
        let tmp = tempfile::tempdir().unwrap();
        let m = trades_toy(tmp.path(), "symbols=equity:TOY");
        let mut said = Vec::new();
        let played = crate::block_on(run(tmp.path(), &m, &mut |l| said.push(l)));
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let played = played.expect("run passed rows");
        assert_eq!(
            played.rows["tape"],
            vec![json!({ "ts_utc": 101, "from_seq": 2, "to_seq": 3 })]
        );
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_fails_a_stream_ask_the_kernel_refuses() {
        let tmp = tempfile::tempdir().unwrap();
        let m = trades_toy(tmp.path(), "symbols=equity:TOY&session=lunch");
        let mut said = Vec::new();
        crate::block_on(run(tmp.path(), &m, &mut |l| said.push(l)));
        assert!(
            said.iter()
                .any(|l| l.starts_with("FAIL rows") && l.contains("session lunch: one of")),
            "{said:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_frames_a_batchs_depth_scope_for_the_plugin_to_branch_on() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"depth\"]\n",
            "[[products]]\n",
            "name = \"book\"\n",
            "description = \"A toy.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"levels\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/depth.jsonl"),
            concat!(
                "{\"item\":\"equity:TOY\"}\n",
                "{\"knowable_utc\":100,\"scope\":{\"levels\":10,\"venues\":[\"XNAS\"]},\"rows\":[]}\n",
                "{\"knowable_utc\":101,\"rows\":[]}\n",
            ),
        )
        .unwrap();
        // A frame naming `"levels":10` pushes 10, any other 0.
        write_script(
            tmp.path(),
            "toy.sh",
            concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      printf '{\"ask\":1,\"stream\":{\"product\":\"depth\",\"query\":\"symbols=equity:TOY\"}}\\n'\n",
                "      ;;\n",
                "    *'\"end\":{'*)\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "    *'\"seq\":'*)\n",
                "      at=$(printf '%s' \"$line\" | sed -n 's/.*\"knowable_utc\":\\([0-9]*\\).*/\\1/p')\n",
                "      n=0; case \"$line\" in *'\"levels\":10'*) n=10;; esac\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":%s,\"levels\":%s}]}}\\n' \"$at\" \"$n\"\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let m = Manifest::try_parse(manifest_text).unwrap();
        let mut said = Vec::new();
        let played = crate::block_on(run(tmp.path(), &m, &mut |l| said.push(l)));
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let played = played.expect("run passed rows");
        assert_eq!(
            played.rows["book"],
            vec![
                json!({ "ts_utc": 100, "levels": 10 }),
                json!({ "ts_utc": 101, "levels": 0 })
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_waits_for_the_end_from_the_last_batch_handed_not_from_subscribe() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"depth\"]\n",
            "[[products]]\n",
            "name = \"book\"\n",
            "description = \"A toy.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"levels\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        // Each frame is wider than a pipe, so a batch is handed only as the plugin reads.
        let pad = "x".repeat(100_000);
        let mut fixture = String::from("{\"item\":\"equity:TOY\"}\n");
        for at in 100..140 {
            fixture += &format!("{{\"knowable_utc\":{at},\"rows\":[{{\"pad\":\"{pad}\"}}]}}\n");
        }
        std::fs::write(tmp.path().join("fixtures/depth.jsonl"), fixture).unwrap();
        // 40 frames at 0.1 s each play longer than `LIVE_WAIT`; its end is prompt.
        write_script(
            tmp.path(),
            "toy.sh",
            concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      printf '{\"ask\":1,\"stream\":{\"product\":\"depth\",\"query\":\"symbols=equity:TOY\"}}\\n'\n",
                "      ;;\n",
                "    *'\"end\":{'*)\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "    *'\"seq\":'*)\n",
                "      at=$(printf '%s' \"$line\" | sed -n 's/.*\"knowable_utc\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":%s,\"levels\":0}]}}\\n' \"$at\"\n",
                "      sleep 0.1\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let m = Manifest::try_parse(manifest_text).unwrap();
        let mut said = Vec::new();
        let started = std::time::Instant::now();
        let played = crate::block_on(run(tmp.path(), &m, &mut |l| said.push(l)));
        assert!(
            started.elapsed() > LIVE_WAIT,
            "the feed must outlast LIVE_WAIT"
        );
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        assert_eq!(played.expect("run passed rows").rows["book"].len(), 40);
    }

    #[test]
    fn plugin_check_parses_a_shut_batch_and_refuses_one_with_rows() {
        let text = concat!(
            "{\"item\":\"equity:TOY\"}\n",
            "{\"knowable_utc\":101,\"shut\":\"halt\",\"rows\":[]}\n",
        );
        let fixture = parse("depth", text).unwrap();
        assert_eq!(fixture.batches[0].shut.as_deref(), Some("halt"));
        let text =
            "{\"item\":\"equity:TOY\"}\n{\"knowable_utc\":1,\"shut\":\"halt\",\"rows\":[{}]}";
        assert!(parse("depth", text).unwrap_err().starts_with("line 2: "));
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_frames_a_shut_batch_for_the_plugin_to_branch_on() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"depth\"]\n",
            "[[products]]\n",
            "name = \"book\"\n",
            "description = \"A toy.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"shut\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/depth.jsonl"),
            concat!(
                "{\"item\":\"equity:TOY\"}\n",
                "{\"knowable_utc\":100,\"rows\":[]}\n",
                "{\"knowable_utc\":101,\"shut\":\"halt\",\"rows\":[]}\n",
            ),
        )
        .unwrap();
        // A frame naming the shut `halt` of `equity:TOY` pushes 1, any other 0.
        write_script(
            tmp.path(),
            "toy.sh",
            concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      printf '{\"ask\":1,\"stream\":{\"product\":\"depth\",\"query\":\"symbols=equity:TOY\"}}\\n'\n",
                "      ;;\n",
                "    *'\"end\":{'*)\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "    *'\"knowable_utc\":'*)\n",
                "      at=$(printf '%s' \"$line\" | sed -n 's/.*\"knowable_utc\":\\([0-9]*\\).*/\\1/p')\n",
                "      n=0; case \"$line\" in *'\"shut\":{'*'\"reason\":\"halt\"'*'\"symbol\":\"equity:TOY\"'*) n=1;; esac\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":%s,\"shut\":%s}]}}\\n' \"$at\" \"$n\"\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let m = Manifest::try_parse(manifest_text).unwrap();
        let mut said = Vec::new();
        let played = crate::block_on(run(tmp.path(), &m, &mut |l| said.push(l)));
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let played = played.expect("run passed rows");
        assert_eq!(
            played.rows["book"],
            vec![
                json!({ "ts_utc": 100, "shut": 0 }),
                json!({ "ts_utc": 101, "shut": 1 })
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_writes_stamped_rows_json_for_each_product() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"chains\"]\n",
            "[[products]]\n",
            "name = \"levels\"\n",
            "description = \"Levels.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"v\", type = \"int\" },\n",
            "]\n",
            "[[products]]\n",
            "name = \"summary\"\n",
            "description = \"Summary.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"n\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/chains.jsonl"),
            concat!(
                "{\"item\":\"index:$SPX\"}\n",
                "{\"knowable_utc\":100,\"spot\":\"6000.5\",\"rows\":[]}\n",
                "{\"knowable_utc\":160,\"spot\":\"6001.0\",\"rows\":[]}\n",
            ),
        )
        .unwrap();
        write_script(
            tmp.path(),
            "toy.sh",
            concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":100,\"v\":7}]}}\\n'\n",
                "      printf '{\"push\":{\"sub\":2,\"rows\":[{\"ts_utc\":160,\"n\":2}]}}\\n'\n",
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      printf '{\"end\":{\"sub\":2,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let said = lines(tmp.path());
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let raw = std::fs::read_to_string(tmp.path().join("target/check/rows.json"))
            .expect("target/check/rows.json written");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            parsed,
            json!({
                "toy.levels": [{ "ts_utc": 100, "v": 7, "knowable_utc": 100, "recorded": false, "version": "0.1.0" }],
                "toy.summary": [{ "ts_utc": 160, "n": 2, "knowable_utc": 160, "recorded": false, "version": "0.1.0" }],
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn plugin_check_subscribes_each_product_on_its_own_fixtures_item() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.1, <0.2\"\n",
            "[process]\n",
            "run = [\"toy.sh\"]\n",
            "[grants]\n",
            "reads = [\"chains\", \"trades\"]\n",
            "[[sources]]\n",
            "id = \"toy\"\n",
            "reads = [\n",
            "  { class = \"index\", product = \"toy.levels\", span = \"live\", delay_s = 0 },\n",
            "  { class = \"equity\", product = \"toy.tape\", span = \"live\", delay_s = 0 },\n",
            "]\n",
            "[[products]]\n",
            "name = \"levels\"\n",
            "description = \"Levels.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"v\", type = \"int\" },\n",
            "]\n",
            "[[products]]\n",
            "name = \"tape\"\n",
            "description = \"Tape.\"\n",
            "shape = \"values\"\n",
            "columns = [\n",
            "  { name = \"ts_utc\", type = \"int\" },\n",
            "  { name = \"n\", type = \"int\" },\n",
            "]\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/chains.jsonl"),
            "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":100,\"rows\":[]}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("fixtures/trades.jsonl"),
            "{\"item\":\"equity:TOY\"}\n{\"knowable_utc\":100,\"rows\":[]}\n",
        )
        .unwrap();
        // Each product asks its fixture's product on the class and item it was subscribed on,
        // and pushes only once that ask is answered.
        write_script(
            tmp.path(),
            "toy.sh",
            concat!(
                "#!/bin/sh\n",
                "printf '{\"hello\":\"taji-plugin/1\",\"id\":\"toy\"}\\n'\n",
                "while IFS= read -r line; do\n",
                "  case \"$line\" in\n",
                "    *'\"subscribe\":'*)\n",
                "      id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n",
                "      printf '{\"id\":%s,\"ok\":{}}\\n' \"$id\"\n",
                "      for n in 1 2; do\n",
                "        c=$(printf '%s' \"$line\" | grep -o '\"class\":\"[^\"]*\"' | sed -n \"${n}s/.*:\\\"\\(.*\\)\\\"/\\1/p\")\n",
                "        a=$(printf '%s' \"$line\" | grep -o '\"asked\":\"[^\"]*\"' | sed -n \"${n}s/.*:\\\"\\(.*\\)\\\"/\\1/p\")\n",
                "        p=chains; [ \"$n\" = 2 ] && p=trades\n",
                "        printf '{\"ask\":%s,\"get\":{\"product\":\"%s\",\"query\":\"symbols=%s:%s\"}}\\n' \"$n\" \"$p\" \"$c\" \"$a\"\n",
                "        read -r reply\n",
                "        printf '{\"push\":{\"sub\":%s,\"rows\":[{\"ts_utc\":100,\"%s\":7}]}}\\n' \"$n\" \"$([ \"$n\" = 1 ] && echo v || echo n)\"\n",
                "        printf '{\"end\":{\"sub\":%s,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n' \"$n\"\n",
                "      done\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let said = lines(tmp.path());
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
    }
}
