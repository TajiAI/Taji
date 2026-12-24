//! `taji plugin check <dir>`: a process plugin held to its manifest with no
//! kernel state, key or network, but that a `[process] python` row's `lock`
//! Taji's Python carries no environment of is laid from PyPI into
//! `<dir>/target/python/envs` on its first check. It builds nothing: it runs `[process] run`
//! from `<dir>` (`run[0]` a file there, else the newer of `debug/<run0>` and
//! `release/<run0>` in cargo's target directory as `cargo metadata` in
//! `<dir>` names it, `hello` failing it when a dep its cargo dep-info file
//! `<run0>.d` lists is newer, else a program on `PATH`; a `[process] python`
//! or `[process.bun]` row's a script inside `<dir>` alone, by `taji_host::program`
//! as the kernel takes it, run on Taji's Python or Bun), under the `Spec` `taji_host::spec` builds
//! by its [`With`]'s `kind` with no host and no relay, and prints one line a step, `PASS <step>`,
//! `FAIL <step>: <why> — <fix>` or `SKIP <step>: <why>`, then, if a step
//! skipped, `not proven: <steps> (<why>)`; the exit code is the FAIL count.
//! [`report`] answers those lines as a [`Report`] on a thread of its own, on
//! the fixtures and rules its [`With`] names. What a check writes goes where
//! its `With` says, `<out>` below (`<dir>/target/check` by default), each
//! run's process home `<out>/<run>`; a lock's environment is laid under its
//! `state` (`<dir>/target`).
//!
//! Its `get` and `stream` asks are answered from `<dir>/fixtures/<product>.jsonl`
//! alone (or the fixtures its `With` names: [`with`] lays the kernel's own
//! `bars` and `chains`, `kernel.rs`, over a written version's), any other refused `403 not_granted`; each ask is first read as the
//! kernel reads a plugin's, and its refusal is the kernel's. A fixture's line 1 is
//! `{"item": "<class>:<symbol>"}`, each later one a batch `{"knowable_utc",
//! "spot"?, "scope"?, "shut"?, "orders"?, "rows"}` (`scope` a depth book's `{"levels", "venues"}`,
//! as `GET /get/depth` states it, framed and answered as the kernel's is; `shut`
//! a reason the item's book is gone, with no rows, framed as a live shut is;
//! `orders` a depth book's order events from the previous batch's book to its
//! `rows`, on every batch but a `shut` one, the first opening with `clear`,
//! played by `plugin dev` and here ignored for `rows`),
//! ascending (batches may share a `knowable_utc`, as the
//! kernel's feed sends each print of a second alone), or `{"lost": n}` for an
//! events product: a `stream` of its item plays each entry as `Fed::Json` or
//! `Fed::Lost(n)` through the host's framing; a `get` with `at=t` answers the
//! newest batch knowable at `t`, in the form the kernel answers its `rows` with:
//! `rows: true` the batch's rows, else the batch encoded as `GET /get/<product>`'s
//! Arrow IPC stream on that product's schema (`reply.rs`), a product with none or
//! a row off it refused `500 bad_fixture`. Each of its products is subscribed `live` on the
//! item of the first fixture (by product name) whose item's class a `[[sources]]`
//! row of that product names, else the first fixture's, at default words until its
//! feed ends; the rows it pushes are held to their columns and, a shaped product's but `marks`, to one row an
//! instant (the kernel keeps the first and drops the rest), written stamped to
//! `<out>/rows.json` (`{"<id>.<name>": [rows]}`), then held to a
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
//! default words, and fails one those rows do not change the drawing of..
//!
//! `shader` puts each layer's `shader` through `plugin::shader::module` and
//! writes the validated text (wrapper, prelude, source) to
//! `<out>/shader/<word>.wgsl`.
//!
//! `draw` (`draw.rs`) renders every layer alone, stock, stock with a shader
//! or custom, through `ui/mock/app/check.ts` in headless Chrome and compares
//! `<out>/draw/<layer>.png`: pixels differ by OS, Chrome build and
//! GPU, so the shots are for a person to look at and none is compared. A shader layer must draw on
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
//! alone from `fixtures/` through the same harness, each shot written to
//! `<out>/pane/<word>.png`. A plugin
//! with no `[process]` runs `manifest` and `pane` alone.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::read::{Part, Rows, Source};
use taji_host::process::Life;
use taji_host::{FED_DEPTH, Fed, Kind, Process, RowKind, Runtime, Scanned, Spec};
use taji_plugin::{ColumnType, Manifest, ProductDecl, Refusal, Shape};
use tokio::sync::{Notify, mpsc};

const HELLO_WAIT: Duration = Duration::from_secs(10);
const SAY_HELLO: &str = "make its first line {\"hello\": \"taji-plugin/1\", \"id\": \"<its id>\"}";
const BUILD: &str = "build it with cargo build";
const SCRIPT: &str = "put the script run[0] names in the plugin's directory";
const SPEC: &str = "change what it names";
/// How long a run waits for every product's `live` to end once its feeds have handed their last
/// batch: a long fixture takes as long as it takes to play.
const LIVE_WAIT: Duration = Duration::from_secs(60);

mod draw;
mod expected;
mod kernel;
mod pane;
mod read;
mod reply;
mod scripts;

pub use kernel::{kernel, with};

/// Prints [`report`]'s lines on `<dir>`'s own fixtures, then its `not proven`
/// line; answers the FAIL count.
#[must_use]
pub fn check(dir: &Path) -> usize {
    let report = report(dir, &With::default());
    for line in report.printed() {
        println!("{line}");
    }
    report.fails()
}

/// What [`report`] checks a plugin on.
#[derive(Debug, Clone)]
pub struct With {
    /// What its asks are answered from; none, `<dir>/fixtures`.
    pub fixtures: Option<Fixtures>,
    /// A `SKIP` of `determinism` or `prefix` is a `FAIL`.
    pub strict: bool,
    /// The last step it runs.
    pub upto: Upto,
    /// The rules its process runs under, as [`taji_host::load`]'s: a
    /// `[process.python]` row's `packages` run under `Kind::Written` alone,
    /// on the `requirements.lock` beside them.
    pub kind: Kind,
    /// Where the check writes, so a directory checked in place holds what it
    /// held: each run's home `<out>/<run>`, `rows.json`, `shader/`, `draw/`
    /// and `pane/`; none, `<dir>/target/check`.
    pub out: Option<PathBuf>,
    /// The state dir a `[process.python]` lock's environment is found or laid
    /// under, `<state>/python/envs`; none, `<dir>/target`.
    pub state: Option<PathBuf>,
}

impl With {
    /// `rel` under where the check writes, and how its lines name it.
    fn out(&self, dir: &Path, rel: &str) -> (PathBuf, String) {
        let (root, shown) = match &self.out {
            Some(out) => (out.clone(), out.display().to_string()),
            None => (dir.join("target/check"), "target/check".to_string()),
        };
        if rel.is_empty() {
            (root, shown)
        } else {
            (root.join(rel), format!("{shown}/{rel}"))
        }
    }

    /// The state dir its environment is found or laid under.
    fn state(&self, dir: &Path) -> PathBuf {
        (self.state.clone()).unwrap_or_else(|| dir.join("target"))
    }
}

impl Default for With {
    fn default() -> Self {
        Self {
            fixtures: None,
            strict: false,
            upto: Upto::Every,
            kind: Kind::Dev,
            out: None,
            state: None,
        }
    }
}

/// Where [`report`] stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upto {
    /// `manifest` and `hello`: no row is played.
    Hello,
    /// `manifest`, then `hello` through `read`: no shader, script, draw or pane.
    Read,
    /// Every step.
    Every,
}

/// Each step's line, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<Line>,
}

impl Report {
    #[must_use]
    pub fn fails(&self) -> usize {
        (self.lines.iter())
            .filter(|l| l.state == State::Fail)
            .count()
    }

    /// Each line as `taji plugin check` prints it, then `not proven: <steps> (<why>)`
    /// where a step skipped.
    #[must_use]
    pub fn printed(&self) -> Vec<String> {
        let lines = self.lines.iter().map(ToString::to_string);
        lines.chain(unproven(&self.lines)).collect()
    }
}

/// One step's line: `PASS <step>[: <text>]`, `FAIL <step>: <why> — <fix>`,
/// `SKIP <step>: <why>`, or a figure, `<step> <text>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub step: String,
    pub state: State,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pass,
    Fail,
    Skip,
    /// Printed, not judged: `budget <layer>: pan p95 …`.
    Figure,
}

impl Line {
    /// A line a step said, in [`Line`]'s forms.
    pub(crate) fn said(line: &str) -> Self {
        let judged = [
            ("PASS ", State::Pass),
            ("FAIL ", State::Fail),
            ("SKIP ", State::Skip),
        ];
        let (state, (step, text)) = (judged.into_iter())
            .find_map(|(word, state)| {
                let rest = line.strip_prefix(word)?;
                Some((state, rest.split_once(": ").unwrap_or((rest, ""))))
            })
            .unwrap_or_else(|| (State::Figure, line.split_once(' ').unwrap_or((line, ""))));
        Self {
            step: step.into(),
            state,
            text: text.into(),
        }
    }
}

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (step, text) = (&self.step, &self.text);
        let word = match self.state {
            State::Pass => "PASS",
            State::Fail => "FAIL",
            State::Skip => "SKIP",
            State::Figure => return write!(f, "{step} {text}"),
        };
        if text.is_empty() {
            write!(f, "{word} {step}")
        } else {
            write!(f, "{word} {step}: {text}")
        }
    }
}

/// `dir`'s plugin checked on `with`, on a thread of its own: its runs block on
/// a runtime of their own, which a caller on a runtime cannot.
#[must_use]
pub fn report(dir: &Path, with: &With) -> Report {
    let held = |l: Line| {
        let strict = matches!(l.step.as_str(), "determinism" | "prefix");
        if with.strict && strict && l.state == State::Skip {
            Line {
                state: State::Fail,
                ..l
            }
        } else {
            l
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut lines = Vec::new();
            each_step(dir, with, &mut |l| lines.push(held(Line::said(&l))));
            Report { lines }
        })
        .join()
    })
    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn fail(step: &str, why: &str, fix: &str) -> String {
    format!("FAIL {step}: {why} — {fix}")
}

fn skip(say: &mut dyn FnMut(String), steps: &[&str], why: &str) {
    for step in steps {
        say(format!("SKIP {step}: {why}"));
    }
}

/// `not proven: <step>, … (<why>), …` naming each SKIPped step, steps with
/// one reason in a row sharing it; none when no step SKIPped.
fn unproven(lines: &[Line]) -> Option<String> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in lines.iter().filter(|l| l.state == State::Skip) {
        match groups.last_mut() {
            Some((last, steps)) if *last == line.text => steps.push(&line.step),
            _ => groups.push((&line.text, vec![&line.step])),
        }
    }
    (!groups.is_empty()).then(|| {
        let said: Vec<String> = (groups.iter())
            .map(|(why, steps)| format!("{} ({why})", steps.join(", ")))
            .collect();
        format!("not proven: {}", said.join(", "))
    })
}

fn each_step(dir: &Path, with: &With, say: &mut dyn FnMut(String)) {
    let m = match manifest(dir, with.kind) {
        Ok(m) => m,
        Err(line) => {
            say(line);
            let steps: &[&str] = match with.upto {
                Upto::Hello => &["hello"],
                Upto::Read => &["hello", "rows", "determinism", "prefix", "read"],
                Upto::Every => &[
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
            };
            skip(say, steps, "manifest failed");
            return;
        }
    };
    say("PASS manifest".into());
    let python = crate::python::runtime();
    if with.upto != Upto::Every {
        if m.process.is_some() {
            crate::block_on(run(dir, &m, with, &python, say));
        } else {
            expected::pane_only(dir, say);
        }
        return;
    }
    let played = if m.process.is_some() {
        shader(dir, &m, with, say);
        let played = crate::block_on(run(dir, &m, with, &python, say));
        say(scripts::step(dir, &m, played.as_ref()));
        for line in draw::step(dir, &m, with, played.as_ref()) {
            say(line);
        }
        played
    } else {
        expected::pane_only(dir, say);
        None
    };
    if let Some(line) = pane::step(dir, &m, with, played.as_ref()) {
        say(line);
    }
}

/// `dir`'s manifest, its `taji` range one this kernel is in; a written version's write asked that.
pub(crate) fn manifest(dir: &Path, kind: Kind) -> Result<Manifest, String> {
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
    if !matches!(kind, Kind::Written { .. }) {
        m.runs_on(taji_plugin::API).map_err(|why| {
            fail(
                "manifest",
                &why,
                "give taji-plugin.toml a `taji` range this kernel is in",
            )
        })?;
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
fn shader(dir: &Path, m: &Manifest, with: &With, say: &mut dyn FnMut(String)) {
    let layers = m.ui.iter().flat_map(|u| &u.layers);
    let mut any = false;
    for layer in layers {
        let Some(shaded) = crate::plugin::layer_shader(m, layer, dir) else {
            continue;
        };
        any = true;
        let file = layer.shader.as_deref().unwrap_or_default();
        let word = layer.id.rsplit('.').next().unwrap_or_default();
        let (out, target) = with.out(dir, &format!("shader/{word}.wgsl"));
        let written = shaded.and_then(|shaded| {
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

/// The steps `hello` through `read` (`hello` alone where `with` stops there); the
/// first run's rows when `rows` passed.
async fn run(
    dir: &Path,
    manifest: &Manifest,
    with: &With,
    python: &Result<Runtime, String>,
    say: &mut dyn FnMut(String),
) -> Option<Played> {
    let later: &[&str] = if with.upto == Upto::Hello {
        &[]
    } else {
        &["rows", "determinism", "prefix", "read"]
    };
    let dir = match std::fs::canonicalize(dir) {
        Ok(dir) => dir,
        Err(e) => {
            say(fail(
                "hello",
                &format!("{}: {e}", dir.display()),
                "run check on a plugin's directory",
            ));
            skip(say, later, "hello failed");
            return None;
        }
    };
    if with.upto == Upto::Hello {
        match start(&dir, manifest, &Fixtures::default(), "hello", with, python).await {
            Ok((process, ..)) => {
                process.stop().await;
                say("PASS hello".into());
                expected::step(&dir, manifest, with, python, say).await;
            }
            Err(Failed::Hello { why, fix } | Failed::Rows { why, fix }) => {
                say(fail("hello", &why, &fix));
            }
        }
        return None;
    }
    let fixtures = (with.fixtures.clone()).map_or_else(|| fixtures(&dir, manifest), Ok);
    let full = fixtures.clone().unwrap_or_default();
    let first = match play(&dir, manifest, &full, "rows", with, python).await {
        Ok(played) => Ok(played),
        Err(Failed::Hello { why, fix }) => {
            say(fail("hello", &why, &fix));
            skip(say, later, "hello failed");
            return None;
        }
        Err(Failed::Rows { why, fix }) => Err(fail("rows", &why, &fix)),
    };
    say("PASS hello".into());
    // A fixture off its form is why a run broke, so it is said first.
    let first = match fixtures
        .and(first)
        .and_then(|p| p.rows_fit(manifest).map(|()| p))
        .and_then(|p| write_rows(&dir, manifest, with, &p).map(|()| p))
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
        play(&dir, manifest, &full, "determinism", with, python).await,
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
                play(&dir, manifest, &half, "prefix", with, python).await,
                Some(last),
            ),
        });
    } else {
        skip(say, &["prefix"], "determinism failed");
    }
    read::step(&dir, manifest, &full, &first, with, python, say).await;
    expected::step(&dir, manifest, with, python, say).await;
    Some(first)
}

/// Writes `played`'s stamped rows by `<id>.<name>` to `rows.json` where `with` writes.
fn write_rows(dir: &Path, manifest: &Manifest, with: &With, played: &Played) -> Result<(), String> {
    let rows: BTreeMap<String, Vec<Value>> = (played.stamped(manifest).into_iter())
        .map(|(name, rows)| (format!("{}.{name}", manifest.id), rows))
        .collect();
    let (path, shown) = with.out(dir, "rows.json");
    let bytes = serde_json::to_vec_pretty(&rows)
        .map_err(|e| fail("rows", &format!("{shown}: {e}"), "fix the rows"))?;
    std::fs::create_dir_all(path.parent().unwrap_or(dir))
        .and_then(|()| std::fs::write(&path, bytes))
        .map_err(|e| {
            fail(
                "rows",
                &format!("{}: {e}", path.display()),
                &format!("make {} writable", with.out(dir, "").1),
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
        let walk = matches!(&other, Ok(o) if o.asked) || first.asked;
        (
            "on the first half of the batches",
            if walk {
                "a row may depend only on the batches up to its own: a `get` answers one batch, \
                 the newest knowable at its `at` (no `at`, the newest), so read a history by \
                 walking back, each `get` asked `to` and `at` a second before the oldest row it \
                 holds, until an answer brings nothing older"
            } else {
                "a row may depend only on the batches up to its own"
            },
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
    Hello { why: String, fix: String },
    Rows { why: String, fix: String },
}

/// One run's pushes and ends, by product, and the asks it was refused.
#[derive(Default)]
struct Played {
    rows: BTreeMap<String, Vec<Value>>,
    /// Per row of `rows`, the newest batch knowable handed to the plugin before it came.
    handed: BTreeMap<String, Vec<Option<i64>>>,
    /// The newest batch knowable handed so far, by a stream or a `get`.
    newest: Option<i64>,
    /// A `get` was answered.
    asked: bool,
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
    /// refused ask, a `live` that ended other than 503 (the check takes 503
    /// alone as a played feed's end, though the protocol lapses a sub on any
    /// status but 400, 403 and 404), a shaped product with no row,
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
                } else if r.error == "bad_fixture" {
                    "write fixtures/<product>.jsonl for a product whose columns schema/wire.json states (x-taji.columns of /get/<product>), its rows in them"
                } else {
                    "ask it as the kernel takes it live (docs/plugins/protocol.md, get and stream)"
                },
            ));
        }
        for decl in &manifest.products {
            let name = &decl.name;
            if let Some(end) = self.ended.get(name)
                && end["status"] != 503
            {
                return Err(fail(
                    "rows",
                    &format!("{name}'s live ended {} {}", end["status"], end["reason"]),
                    "register live for each product it declares, and end it 503 once its feed ends (the Rust SDK's live returning Ok)",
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
    /// A depth book's order events that turn the previous batch's book into `rows`.
    pub(crate) orders: Option<Vec<Value>>,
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
pub struct Fixtures(pub(crate) BTreeMap<String, Fixture>);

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

/// `dir`'s fixtures, or the `rows` line that refuses one or their absence.
pub(crate) fn fixtures(dir: &Path, manifest: &Manifest) -> Result<Fixtures, String> {
    some(dir, own(dir, manifest, &Fixtures::default())?)
}

/// `fixtures`, or the `rows` line refusing a check on none.
fn some(dir: &Path, fixtures: Fixtures) -> Result<Fixtures, String> {
    if fixtures.0.is_empty() {
        return Err(fail(
            "rows",
            &format!("no fixture in {}", dir.join("fixtures").display()),
            "write fixtures/<product>.jsonl for a product its manifest reads",
        ));
    }
    Ok(fixtures)
}

/// Each fixture `dir` holds, with each of `laid`'s that `manifest` reads in
/// place of `dir`'s own, which is not read; none where neither holds one; or
/// the `rows` line that refuses one of `dir`'s.
fn own(dir: &Path, manifest: &Manifest, laid: &Fixtures) -> Result<Fixtures, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join("fixtures"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    paths.sort();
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
        if laid.0.contains_key(&product) {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| fail("rows", &format!("{named}: {e}"), "make it readable"))?;
        let fixture = parse(&product, &text).map_err(|why| fail("rows", &format!("{named} {why}"), "write it as check's fixture: line 1 {\"item\"}, then one batch {\"knowable_utc\", \"spot\"?, \"scope\"?, \"shut\"?, \"orders\"?, \"rows\"} a line, ascending"))?;
        out.0.insert(product, fixture);
    }
    for (product, fixture) in &laid.0 {
        if manifest.reads(product) {
            out.0.insert(product.clone(), fixture.clone());
        }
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
            if taji_host::kind(product) == Some(RowKind::Snapshot) {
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
        if batch.shut.is_none()
            && let Some(prior) = batches.iter().find(|b| b.shut.is_none())
            && prior.orders.is_some() != batch.orders.is_some()
        {
            return Err(at("a by-order fixture states every batch's orders".into()));
        }
        if let Some(orders) = &batch.orders {
            if product != "depth" {
                return Err(at(format!(
                    "`orders` are a `depth` fixture's, not `{product}`'"
                )));
            }
            if batch.shut.is_some() {
                return Err(at("a `shut` batch holds no orders".into()));
            }
            if !batches.iter().any(|b| b.orders.is_some()) {
                let first = orders.first().map_or("no event", |e| {
                    e["action"].as_str().unwrap_or("an event with no action")
                });
                if first != "clear" {
                    return Err(at(format!("a book opens with clear, not {first}")));
                }
            }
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

/// Where `cargo build` run in `dir` builds: [`cargo_target`] of this
/// process's `cargo`.
pub(crate) fn target_dir(dir: &Path) -> Result<Option<PathBuf>, String> {
    cargo_target(dir, std::process::Command::new("cargo"))
}

/// The `target_directory` `cargo metadata` run in `dir` answers, cargo's own
/// rule (`CARGO_TARGET_DIR`, `build.target-dir`, its workspace's); none where
/// `dir` holds no `Cargo.toml`, so nothing there is cargo's to build.
fn cargo_target(dir: &Path, mut cargo: std::process::Command) -> Result<Option<PathBuf>, String> {
    if !dir.join("Cargo.toml").is_file() {
        return Ok(None);
    }
    let failed =
        |why: &dyn std::fmt::Display| format!("cargo metadata in {}: {why}", dir.display());
    let out = cargo
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(dir)
        .output()
        .map_err(|e| failed(&e))?;
    if !out.status.success() {
        return Err(failed(&String::from_utf8_lossy(&out.stderr).trim()));
    }
    let said: Value = serde_json::from_slice(&out.stdout).map_err(|e| failed(&e))?;
    let target = said["target_directory"].as_str();
    target
        .map(|target| Some(PathBuf::from(target)))
        .ok_or_else(|| failed(&"no target_directory"))
}

/// `run[0]`: a file in `dir`, else the newer of its `debug` and `release`
/// builds under `target` (where one is), refused when older than a source of
/// `dir`, else a program on `PATH`.
pub(crate) fn program(dir: &Path, run0: &str, target: Option<&Path>) -> Result<PathBuf, String> {
    let names = [
        run0.to_string(),
        format!("{run0}{}", std::env::consts::EXE_SUFFIX),
    ];
    let local = names.iter().map(|n| dir.join(n)).find(|p| p.is_file());
    let built = || {
        (target.iter())
            .flat_map(|target| ["debug", "release"].map(|profile| target.join(profile)))
            .flat_map(|built| names.iter().map(move |n| built.join(n)))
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
        let built = target.map_or_else(String::new, |target| {
            format!(
                "built under {} or {}, nor ",
                target.join("debug").display(),
                target.join("release").display()
            )
        });
        format!(
            "[process] `run[0]` `{run0}` is neither a file in {}, nor {built}a program on PATH",
            dir.display()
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

/// One run of the plugin at `dir` on `fixtures`, its home `<name>` where `with` writes.
async fn play(
    dir: &Path,
    manifest: &Manifest,
    fixtures: &Fixtures,
    name: &str,
    with: &With,
    python: &Result<Runtime, String>,
) -> Result<Played, Failed> {
    let (process, played, moved) = start(dir, manifest, fixtures, name, with, python).await?;
    let log = with.out(dir, "").1;
    let played = subscribe(&process, manifest, fixtures, &played, &moved, &log).await;
    process.stop().await;
    played
}

/// The plugin at `dir` started under `with.kind`, its home `<name>` where
/// `with` writes, its asks answered from `fixtures` and its pushes, ends and
/// exit recorded.
async fn start(
    dir: &Path,
    manifest: &Manifest,
    fixtures: &Fixtures,
    name: &str,
    with: &With,
    python: &Result<Runtime, String>,
) -> Result<(Process, Arc<Mutex<Played>>, Arc<Notify>), Failed> {
    let decl = manifest
        .process
        .as_ref()
        .expect("manifest() held [process]");
    let program = if decl.python.is_some() || decl.bun.is_some() {
        taji_host::program(dir, &decl.run[0]).map_err(|why| Failed::Hello {
            why,
            fix: SCRIPT.into(),
        })?
    } else {
        target_dir(dir)
            .and_then(|target| program(dir, &decl.run[0], target.as_deref()))
            .map_err(|why| Failed::Hello {
                why,
                fix: BUILD.into(),
            })?
    };
    let (home, state) = (with.out(dir, name).0, with.state(dir));
    let spec = taji_host::spec(dir, &program, manifest, python, with.kind, &state, home).map_err(
        |why| Failed::Hello {
            why,
            fix: SPEC.into(),
        },
    )?;
    // No host or relay: the plugin reaches no network. A lock Taji's Python carries no environment
    // of is laid from PyPI, by the host, under `state`.
    let spec = Spec {
        hosts: Vec::new(),
        relay: None,
        read: vec![program],
        ..spec
    };
    let gate = taji_host::sandbox::probe(false);
    let process = Process::new(spec, &gate);
    process.greet(|| serde_json::Map::from_iter([("replay".to_owned(), true.into())]));
    let played = Arc::new(Mutex::new(Played::default()));
    let moved = Arc::new(Notify::new());
    let fixtures = Arc::new(fixtures.clone());
    let (m, f, p) = (manifest.clone(), fixtures.clone(), played.clone());
    process.on_ask(move |kind, body| {
        let answer = match (kind == "get").then(|| answer(&m, &f, &body)).flatten() {
            Some(Ok((ok, knowable_utc))) => {
                let mut held = lock(&p);
                held.newest = held.newest.max(Some(knowable_utc));
                held.asked = true;
                Ok(ok)
            }
            Some(Err(refusal)) => Err(refuse(&p, &kind, &body, Some(refusal))),
            None => Err(refuse(&p, &kind, &body, None)),
        };
        Box::pin(std::future::ready(answer))
    });
    let (m, f, p) = (manifest.clone(), fixtures.clone(), played.clone());
    process.on_scan(Arc::new(move |body| {
        let pages = match scan(&m, &f, &body) {
            Some(Ok((pages, at))) => {
                let mut held = lock(&p);
                held.newest = held.newest.max(Some(at));
                held.asked = true;
                Ok(pages)
            }
            Some(Err(refusal)) => Err(refuse(&p, "scan", &body, Some(refusal))),
            None => Err(refuse(&p, "scan", &body, None)),
        };
        Box::pin(async move {
            let (tx, rx) = mpsc::channel(FED_DEPTH);
            let pages = pages?;
            tokio::spawn(async move {
                for page in pages {
                    if tx.send(page.map(Scanned::Part)).await.is_err() {
                        return;
                    }
                }
            });
            Ok(rx)
        })
    }));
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
            .ok_or_else(|| refuse(&p, "stream", &body, None))?;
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
        let product = (body["sub"].as_u64())
            .and_then(|s| usize::try_from(s).ok()?.checked_sub(1))
            .and_then(|i| n.get(i))?;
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
        None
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
            fix: SAY_HELLO.into(),
        }),
        Err(_) => Err(Failed::Hello {
            why: format!("no hello in {} s", HELLO_WAIT.as_secs()),
            fix: SAY_HELLO.into(),
        }),
    };
    if let Err(failed) = started {
        process.stop().await;
        return Err(failed);
    }
    Ok((process, played, moved))
}

/// When a run gives up on the ends: `LIVE_WAIT` after the last batch handed, or after subscribing.
fn live_due(
    last_handed: Option<tokio::time::Instant>,
    subscribed: tokio::time::Instant,
) -> tokio::time::Instant {
    last_handed.unwrap_or(subscribed).max(subscribed) + LIVE_WAIT
}

/// Subscribes each product `live` on its own fixture's item (`Fixtures::item_of`), then waits for every end.
async fn subscribe(
    process: &Process,
    manifest: &Manifest,
    fixtures: &Fixtures,
    played: &Arc<Mutex<Played>>,
    moved: &Notify,
    log: &str,
) -> Result<Played, Failed> {
    let rows_fail = |why: String, fix: &str| Failed::Rows {
        why,
        fix: fix.into(),
    };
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
    let due = |held: &Played| live_due(held.last_handed, subscribed);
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
                    &format!("see its log under {log}"),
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
                "end each sub 503 once its feed ends (the Rust SDK's live returning Ok)",
            ));
        }
    }
}

/// A `get`'s answer from its fixture, and the instant it was knowable at: the
/// newest batch knowable at its `at` (no `at`, the newest; none, no row), in
/// the form the kernel answers the ask's `rows` with
/// ([`taji_host::rows_asked`]): `{rows, knowable_utc, spot?, scope?}`, else
/// `{status, content_type, body_b64}`, the batch as `GET /get/<product>`'s
/// Arrow IPC stream ([`reply::ipc`]), refused `500 bad_fixture` where check
/// cannot encode it; an ask the hub refuses, in its words
/// ([`crate::wire::plugin_feed::get_refusal`]). None where no fixture answers the ask.
fn answer(
    manifest: &Manifest,
    fixtures: &Fixtures,
    body: &Value,
) -> Option<Result<(Value, i64), Refusal>> {
    use base64::Engine as _;
    let (product, query) = (body["product"].as_str()?, body["query"].as_str()?);
    let fixture = fixtures.of(manifest, product, query)?;
    let newest = fixture.batches.last().map_or(0, |batch| batch.knowable_utc);
    if let Some(refused) = crate::wire::plugin_feed::get_refusal(product, query, newest) {
        return Some(Err(refused));
    }
    let at = match word(query, "at") {
        Some(at) => Some(at.parse::<i64>().ok()?),
        None => None,
    };
    let newest = (fixture.batches.iter())
        .rev()
        .find(|b| at.is_none_or(|at| b.knowable_utc <= at));
    let knowable_utc = at.or(newest.map(|b| b.knowable_utc)).unwrap_or_default();
    match taji_host::rows_asked(body) {
        Ok(true) => {}
        Ok(false) => {
            let reply = reply::ipc(product, &fixture.item, newest).map(|ipc| {
                let body_b64 = base64::engine::general_purpose::STANDARD.encode(ipc);
                let ok = json!({ "status": 200, "content_type": crate::wire::data::ARROW, "body_b64": body_b64 });
                (ok, knowable_utc)
            });
            return Some(reply.map_err(|why| Refusal::new(500, "bad_fixture", why)));
        }
        Err(refusal) => return Some(Err(refusal)),
    }
    let mut ok = json!({ "rows": newest.map_or(&[][..], |b| b.rows.as_slice()), "knowable_utc": knowable_utc });
    if let Some(spot) = newest.and_then(|b| b.spot.as_ref()) {
        ok["spot"] = json!(spot);
    }
    if let Some(scope) = newest.and_then(|b| b.scope.as_ref()) {
        ok["scope"] = json!(scope);
    }
    Some(Ok((ok, knowable_utc)))
}

/// A `scan`'s pages from its fixture, and its `at`: each batch knowable from its
/// `from` through `at`, oldest first, in the kernel's columns; an ask the kernel
/// refuses, in its words. None where no fixture answers every symbol it names.
#[allow(clippy::type_complexity)]
fn scan(
    manifest: &Manifest,
    fixtures: &Fixtures,
    body: &Value,
) -> Option<Result<(Vec<Result<Box<Part>, Refusal>>, i64), Refusal>> {
    let ask = match crate::wire::plugin_feed::scan_ask(body) {
        Ok(ask) => ask,
        Err(refused) => return Some(Err(refused)),
    };
    let product = ask.product.wire();
    let fixture = fixtures
        .0
        .get(product)
        .filter(|_| manifest.reads(product))?;
    let [symbol] = &ask.symbols[..] else {
        return None;
    };
    if symbol.to_string() != fixture.item {
        return None;
    }
    let span = ask.from.unwrap_or(i64::MIN)..=ask.at;
    let pages = (fixture.batches.iter())
        .filter(|batch| span.contains(&batch.knowable_utc))
        .map(|batch| {
            let rows = reply::record(product, &fixture.item, Some(batch))
                .map_err(|why| Refusal::new(500, "bad_fixture", why))?;
            Ok(Box::new(Part {
                symbol: Some(symbol.clone()),
                class: symbol.class(),
                provider: None,
                source: Source::Store,
                fetched_at_utc: None,
                through_utc: None,
                count: rows.num_rows(),
                clamped: false,
                rows: Rows::Batch(rows),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
                tried: Vec::new(),
            }))
        })
        .collect();
    Some(Ok((pages, ask.at)))
}

/// Records the ask `kind` of `body` refused `refusal` (none, as no fixture
/// answers it), and refuses it.
fn refuse(played: &Mutex<Played>, kind: &str, body: &Value, refusal: Option<Refusal>) -> Refusal {
    let product = body["product"].as_str().unwrap_or_default();
    let query = body["query"].as_str().map_or_else(
        || {
            let symbols: Vec<_> = (body["symbols"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect();
            format!("symbols={}&at={}", symbols.join(","), body["at"])
        },
        ToOwned::to_owned,
    );
    let said = format!("{kind} {product}?{query}");
    let refusal = refusal.unwrap_or_else(|| {
        Refusal::new(
            403,
            "not_granted",
            format!("taji plugin check answers {said} from no fixture"),
        )
    });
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
taji = ">=0.4, <0.5"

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
        report(dir, &With::default()).printed()
    }

    /// `run`'s lines and rows on `dir`'s own fixtures.
    #[cfg(unix)]
    fn ran(dir: &Path, m: &Manifest) -> (Vec<String>, Option<Played>) {
        let mut said = Vec::new();
        let python = crate::python::runtime();
        let played = crate::block_on(run(dir, m, &With::default(), &python, &mut |l| {
            said.push(l)
        }));
        (said, played)
    }

    /// A `taji` range that excludes this kernel, or none, is a plugin no
    /// kernel of this API seats. A manifest that fails skips every later step,
    /// one that parses and draws a class it reads live alone among them.
    #[test]
    fn plugin_check_fails_a_bad_manifest_and_skips_every_later_step() {
        let tmp = tempfile::tempdir().unwrap();
        let toml = tmp.path().join("taji-plugin.toml");
        for (range, said) in [
            ("", "has no `taji` range"),
            ("taji = \">=9.0\"\n", "asks for taji `>=9.0`"),
        ] {
            std::fs::write(&toml, TOY.replace("taji = \">=0.4, <0.5\"\n", range)).unwrap();
            let why = manifest(tmp.path(), Kind::Dev).unwrap_err();
            assert!(
                why.starts_with("FAIL manifest: ") && why.contains(said),
                "{why}"
            );
        }
        std::fs::write(&toml, TOY).unwrap();
        manifest(tmp.path(), Kind::Dev).expect("this kernel is in its range");

        let failed = |said: &[String]| said.iter().filter(|l| l.starts_with("FAIL ")).count();
        std::fs::write(&toml, TOY.replace("type = \"int\"", "type = \"integer\"")).unwrap();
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
        assert_eq!(failed(&said), 1);

        let text = format!(
            "{TOY}\n[[sources]]\nid = \"toy\"\nreads = [\n  {{ class = [\"equity\", \"crypto\"], product = \"toy.levels\", span = \"live\", delay_s = 0 }},\n  {{ class = \"equity\", product = \"toy.levels\", span = \"history\" }},\n]\n\n[[ui.layers]]\nid = \"toy.walls\"\nlabel = \"Walls\"\nproduct = \"toy.levels\"\nrenderer = \"taji.levels\"\n"
        );
        std::fs::write(&toml, &text).unwrap();
        let said = lines(tmp.path());
        assert_eq!(
            said[0],
            "FAIL manifest: `toy.walls` draws `toy.levels` over the view, a history read, and crypto reads it live alone — add `{ class = \"crypto\", product = \"toy.levels\", span = \"history\" }` to [reads], or store the product (`store = true`)",
            "{said:?}"
        );
        assert_eq!(failed(&said), 1);
        let stored = text.replace("shape = \"values\"", "shape = \"values\"\nstore = true");
        std::fs::write(&toml, stored).unwrap();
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
        shader(
            dir,
            &Manifest::try_parse(&text).unwrap(),
            &With::default(),
            &mut |l| said.push(l),
        );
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
    fn plugin_check_rows_names_the_first_row_end_or_ask_that_does_not_fit() {
        let m = toy();
        let ended = |status: u16, rows: Vec<Value>| {
            let mut run = played(rows);
            run.ended.insert(
                "levels".into(),
                json!({ "sub": 1, "status": status, "reason": "done" }),
            );
            run
        };
        let with = |column: &str, value: Value| {
            let mut row = row();
            row[column] = value;
            row
        };
        for (case, rows) in [
            ("one row", vec![row()]),
            ("a row at each of two instants", vec![row(), at(2)]),
        ] {
            assert_eq!(ended(503, rows).rows_fit(&m), Ok(()), "{case}");
        }

        let mut missing = row();
        missing.as_object_mut().unwrap().remove("spot");
        let mut refused = ended(503, vec![row()]);
        refused.refused.push((
            "get bars?symbols=x".into(),
            Refusal::new(403, "not_granted", "from no fixture"),
        ));
        for (case, run, said) in [
            (
                "a column missing",
                ended(503, vec![row(), missing]),
                "FAIL rows: levels row 1 column `spot` is missing or null — ",
            ),
            (
                "lists of two lengths",
                ended(503, vec![with("size", json!([0.5]))]),
                "FAIL rows: levels row 0 column `size` holds 1 items, `price` 2",
            ),
            (
                "a number for a decimal",
                ended(503, vec![with("spot", json!(6000.5))]),
                "FAIL rows: levels row 0 column `spot` is not a decimal",
            ),
            (
                "no row",
                ended(503, Vec::new()),
                "FAIL rows: levels pushed no row",
            ),
            (
                "a second row at one instant, which the kernel drops",
                ended(503, vec![row(), row()]),
                "FAIL rows: a second toy.levels row at ts_utc 1, dropped: one row an instant — ",
            ),
            (
                "a live ended other than 503",
                ended(500, vec![row()]),
                "FAIL rows: levels's live ended 500 \"done\" — ",
            ),
            (
                "a refused ask",
                refused,
                "FAIL rows: its ask `get bars?symbols=x` was refused 403 not_granted",
            ),
        ] {
            let line = run.rows_fit(&m).unwrap_err();
            assert!(line.starts_with(said), "{case}: {line}");
        }
    }

    fn played(rows: Vec<Value>) -> Played {
        Played {
            rows: BTreeMap::from([("levels".to_string(), rows)]),
            ..Played::default()
        }
    }

    /// A second run or a prefix that differs is named by its first cell or
    /// count, with the fix. A backend that asked `get` once scored one batch,
    /// the newest: its fix names the walk back.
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

        let asked = |rows| Played {
            asked: true,
            ..played(rows)
        };
        let first = asked(vec![at(1), at(2), at(3), at(4)]);
        let line = compared(&m, &first, Ok(asked(vec![at(2)])), Some(2));
        assert!(
            line.ends_with(
                " — a row may depend only on the batches up to its own: a `get` answers one batch, \
                 the newest knowable at its `at` (no `at`, the newest), so read a history by \
                 walking back, each `get` asked `to` and `at` a second before the oldest row it \
                 holds, until an answer brings nothing older"
            ),
            "{line}"
        );
        let streamed = compared(
            &m,
            &played(vec![at(1), at(2)]),
            Ok(played(vec![at(2)])),
            Some(2),
        );
        assert!(
            streamed.ends_with(" — a row may depend only on the batches up to its own"),
            "{streamed}"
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

    /// `levels` rows at `at`, each pushed once the batch at `after(t)` was handed.
    fn pushed(at: &[i64], after: impl Fn(i64) -> i64) -> Played {
        let mut played = played(at.iter().map(|&t| self::at(t)).collect());
        let handed = at.iter().map(|&t| Some(after(t))).collect();
        played.handed.insert("levels".into(), handed);
        played
    }

    #[test]
    fn plugin_check_prefix_holds_the_half_to_the_full_runs_rows_knowable_by_its_last_instant() {
        let changed = || {
            let mut row = at(2);
            row["size"] = json!([0.5, 2.0]);
            row
        };
        let four = || played(vec![at(1), at(2), at(3), at(4)]);
        let two = || pair(&[1, 2], &[]).1;
        for (case, (m, first), half, said) in [
            (
                "the full run's own rows",
                (toy(), four()),
                played(vec![at(1), at(2)]),
                "PASS prefix",
            ),
            (
                "each second's row pushed once the next second's batch closes it",
                (toy(), pushed(&[1, 2, 3, 4], |t| t + 1)),
                pushed(&[1], |t| t + 1),
                "PASS prefix",
            ),
            (
                "a warm-up past the half",
                (toy(), played(vec![at(3), at(4)])),
                played(Vec::new()),
                "SKIP prefix: nothing compared: no row at or before the half's last instant; widen the fixture",
            ),
            (
                "a warm-up past the half beside a product that compares",
                pair(&[1, 2, 3, 4], &[3, 4]),
                two(),
                "PASS prefix",
            ),
        ] {
            assert_eq!(compared(&m, &first, Ok(half), Some(2)), said, "{case}");
        }

        let mut late = pushed(&[1, 2], |t| t);
        late.rows.get_mut("levels").unwrap()[1] = changed();
        for (case, (m, first), half, said) in [
            (
                "a row that differs",
                (toy(), four()),
                played(vec![at(1), changed()]),
                "FAIL prefix: levels row 1 column `size` differs on the first half of the batches — ",
            ),
            (
                "a back-filled product alone",
                (toy(), four()),
                played(Vec::new()),
                "FAIL prefix: levels row 0 ",
            ),
            (
                "a back-filled product beside an honest one",
                pair(&[1, 2, 3, 4], &[1, 2, 3, 4]),
                two(),
                "FAIL prefix: b row 0 ",
            ),
            (
                "no row of an instant whose own batch the half was handed",
                (toy(), pushed(&[1, 2, 3, 4], |t| t)),
                pushed(&[1], |t| t),
                "FAIL prefix: levels row 1 ",
            ),
            (
                "a row pushed at its own batch that differs",
                (toy(), pushed(&[1, 2, 3, 4], |t| t)),
                late,
                "FAIL prefix: levels row 1 column `size` differs ",
            ),
        ] {
            let line = compared(&m, &first, Ok(half), Some(2));
            assert!(line.starts_with(said), "{case}: {line}");
        }
    }

    /// A fixture's batches, and a `get` answered with the newest knowable at
    /// its `at`, its spot and depth scope with it; a line off its form is
    /// refused by its number.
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
            let body = json!({ "product": "chains", "query": query, "rows": true });
            answer(&m, &fixtures, &body).map(|a| a.unwrap().0)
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

        let text = concat!(
            "{\"item\":\"equity:SPY\"}\n",
            "{\"knowable_utc\":100,\"scope\":{\"levels\":10,\"venues\":[\"XNAS\"]},\"rows\":[]}\n",
            "{\"knowable_utc\":101,\"scope\":{\"levels\":null,\"venues\":null},\"rows\":[]}\n",
        );
        let fixture = parse("depth", text).unwrap();
        let fixtures = Fixtures(BTreeMap::from([("depth".to_string(), fixture)]));
        let m = Manifest::try_parse(&TOY.replace("\"chains\"", "\"depth\"")).unwrap();
        let get = |at: i64| {
            let query = format!("symbols=equity:SPY&from=1&at={at}");
            let body = json!({ "product": "depth", "query": query, "rows": true });
            answer(&m, &fixtures, &body).unwrap().unwrap().0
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
    fn plugin_check_answers_a_get_without_rows_as_the_kernels_arrow_reply() {
        use base64::Engine as _;
        let chains = include_str!("plugin/scaffold/chains.jsonl.tmpl");
        let fixtures = |text: &str| {
            Fixtures(BTreeMap::from([(
                "chains".to_string(),
                parse("chains", text).unwrap(),
            )]))
        };
        let m = toy();
        let get = |fixtures: &Fixtures, body: Value| answer(&m, fixtures, &body).unwrap();
        let query = "symbols=index:%24TOY&at=1796050800";
        let (ok, knowable) = get(
            &fixtures(chains),
            json!({ "product": "chains", "query": query }),
        )
        .unwrap();
        assert_eq!(
            (ok["status"].clone(), ok["content_type"].clone(), knowable),
            (json!(200), json!(crate::wire::data::ARROW), 1_796_050_800)
        );
        let ipc = (base64::engine::general_purpose::STANDARD)
            .decode(ok["body_b64"].as_str().unwrap())
            .unwrap();
        let decoded = taji_host::decode(&ipc).unwrap();
        assert_eq!(decoded.spot.as_deref(), Some("100.00"));
        let said = |column: &str| -> Vec<Value> {
            decoded.rows.iter().map(|r| r[column].clone()).collect()
        };
        assert_eq!(said("open_interest"), ["300", "200", "400", "600"]);
        assert_eq!(
            said("snapshot_dt"),
            vec![json!(1_796_050_800_000_000_i64); 4]
        );
        assert_eq!(said("expiry"), ["2026-12-18"; 4]);
        assert_eq!(said("computed"), vec![json!([]); 4]);

        let refused = |fixtures: &Fixtures, body: Value| get(fixtures, body).unwrap_err();
        let r = refused(
            &fixtures(chains),
            json!({ "product": "chains", "query": query, "rows": "yes" }),
        );
        assert_eq!((r.status, r.error.as_str()), (400, "bad_ask"));
        let r = refused(
            &fixtures(&chains.replace("\"iv\":", "\"ivy\":")),
            json!({ "product": "chains", "query": query }),
        );
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str()),
            (500, "bad_fixture", "row 0: `ivy` is no column of `chains`")
        );
        let r = refused(
            &fixtures(&chains.replace("\"strike\":\"95\"", "\"strike\":95")),
            json!({ "product": "chains", "query": query }),
        );
        assert_eq!(r.reason, "`strike` holds 95, not Decimal128(38, 10)");
    }

    /// A `scan` reads the fixture's batches from its `from` through its `at`,
    /// oldest first, and none past it; one the kernel refuses is refused.
    #[test]
    fn plugin_check_answers_a_scan_from_its_fixture_as_of_its_at() {
        let chains = include_str!("plugin/scaffold/chains.jsonl.tmpl");
        let chains = parse("chains", chains).unwrap();
        let knowable: Vec<i64> = chains.batches.iter().map(|b| b.knowable_utc).collect();
        let fixtures = Fixtures(BTreeMap::from([("chains".to_string(), chains)]));
        let scan = |symbol: &str, words: Value| {
            let mut body = json!({ "product": "chains", "symbols": [symbol] });
            let words = words.as_object().unwrap().clone();
            body.as_object_mut().unwrap().extend(words);
            scan(&toy(), &fixtures, &body)
        };
        let read = |words: Value| -> Vec<i64> {
            let (pages, _) = scan("index:$TOY", words).unwrap().unwrap();
            (pages.into_iter())
                .map(|page| match page.unwrap().rows {
                    Rows::Batch(batch) => {
                        let ipc = taji_brokerage::read::encode_ipc(&batch);
                        let decoded = taji_host::decode(&ipc).unwrap();
                        decoded.rows[0]["snapshot_dt"].as_i64().unwrap()
                    }
                    rows => panic!("chains are a batch: {rows:?}"),
                })
                .map(|us| us / 1_000_000)
                .collect()
        };
        for (case, words, said) in [
            (
                "all through its at",
                json!({ "at": knowable[2] }),
                &knowable[..3],
            ),
            (
                "from its from",
                json!({ "from": knowable[1], "at": knowable[2] }),
                &knowable[1..3],
            ),
            (
                "before the first",
                json!({ "at": knowable[0] - 1 }),
                &[][..],
            ),
        ] {
            assert_eq!(read(words), said, "{case}");
        }
        for (case, words, error) in [
            (
                "a to",
                json!({ "at": knowable[1], "to": knowable[1] }),
                "lookahead",
            ),
            ("no at", json!({}), "bad_ask"),
            (
                "no rows a page",
                json!({ "at": knowable[1], "limit": 0 }),
                "bad_ask",
            ),
        ] {
            let refused = scan("index:$TOY", words).unwrap().unwrap_err();
            assert_eq!(refused.error, error, "{case}: {}", refused.reason);
        }
        assert!(scan("index:$NDX", json!({ "at": knowable[1] })).is_none());
    }

    /// An ask the hub refuses before it reads is refused in its words, though a
    /// fixture holds the item: a plugin that passed on it would fail its every
    /// live read.
    #[test]
    fn plugin_check_refuses_a_get_the_hub_refuses() {
        let text = "{\"item\":\"equity:SPY\"}\n{\"knowable_utc\":100,\"rows\":[]}\n";
        let fixtures = Fixtures(BTreeMap::from([(
            "bars".to_string(),
            parse("bars", text).unwrap(),
        )]));
        let m = Manifest::try_parse(&TOY.replace("\"chains\"", "\"bars\"")).unwrap();
        let get = |words: &str| {
            let query = format!("symbols=equity:SPY&{words}");
            let body = json!({ "product": "bars", "query": query, "rows": true });
            answer(&m, &fixtures, &body).expect("a fixture answers it")
        };
        for (words, why) in [
            ("timeframe=D", "get/bars needs from"),
            ("timeframe=D&to=90", "get/bars needs from"),
            ("timeframe=D&from=noon", "from is"),
        ] {
            let refused = get(words).expect_err(words);
            assert_eq!((refused.status, refused.error.as_str()), (400, "bad_ask"));
            assert!(refused.reason.contains(why), "{words}: {}", refused.reason);
        }
        get("timeframe=D&from=1").expect("the hub reads it");
        // A walk back passes its own `from` here alone, where a fixture answers
        // whatever span is asked.
        get("timeframe=D&from=200&to=99&at=99").expect("a walk back's last ask");
        let refusal = |product: &str, words: &str, newest: i64| {
            let query = format!("symbols=equity:SPY&{words}");
            crate::wire::plugin_feed::get_refusal(product, &query, newest).map(|r| r.reason)
        };
        // A chain takes `from` off the store alone, as the host asks a plugin's.
        assert_eq!(refusal("chains", "from=1", 100), None);
        // An open span ends at the fixture's newest batch, not today.
        assert_eq!(refusal("trades", "from=1", 100), None);
        assert_eq!(refusal("trades", "from=200&to=99&at=99", 100), None);
        let long = refusal("trades", "from=1", 9_999).expect("over an hour");
        assert!(long.contains("an hour at most"), "{long}");
    }

    /// The half ends between two instants, never at no batch or every batch,
    /// and holds the prefix of a product of one fixture beside a denser one.
    #[test]
    fn plugin_check_halves_between_instants_and_not_into_no_batch_or_every_batch() {
        let fixtures = |product: &str, text: &str| {
            Fixtures(BTreeMap::from([(
                product.to_string(),
                parse(product, text).unwrap(),
            )]))
        };
        let full = fixtures(
            "trades",
            concat!(
                "{\"item\":\"equity:TOY\"}\n",
                "{\"knowable_utc\":100,\"rows\":[{\"a\":1}]}\n",
                "{\"knowable_utc\":101,\"rows\":[{\"a\":2}]}\n",
                "{\"knowable_utc\":101,\"rows\":[{\"a\":3}]}\n",
                "{\"knowable_utc\":102,\"rows\":[{\"a\":4}]}\n",
            ),
        );
        assert_eq!(full.0["trades"].batches.len(), 4);
        let (half, last) = full.halved().unwrap();
        assert_eq!(last, 101);
        let half = &half.0["trades"];
        assert_eq!(half.batches.len(), 3);
        assert_eq!(
            half.entries,
            [Entry::Batch(0), Entry::Batch(1), Entry::Batch(2)]
        );

        for (batches, last) in [
            (
                "{\"knowable_utc\":100,\"rows\":[]}\n",
                Err("half of the batches holds none"),
            ),
            (
                concat!(
                    "{\"knowable_utc\":100,\"rows\":[]}\n",
                    "{\"knowable_utc\":100,\"rows\":[]}\n",
                ),
                Err("every batch is at one knowable_utc"),
            ),
            (
                concat!(
                    "{\"knowable_utc\":100,\"rows\":[]}\n",
                    "{\"knowable_utc\":160,\"rows\":[]}\n",
                ),
                Ok(100),
            ),
        ] {
            let full = fixtures("chains", &format!("{{\"item\":\"index:$SPX\"}}\n{batches}"));
            assert_eq!(full.halved().map(|(_, last)| last), last, "{batches}");
        }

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

    /// A workspace member's plugin builds where its workspace builds.
    #[test]
    fn plugin_check_target_dir_is_cargos_own() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"toy\"]\nresolver = \"3\"\n",
        )
        .unwrap();
        let toy = root.join("toy");
        std::fs::create_dir_all(toy.join("src")).unwrap();
        std::fs::write(
            toy.join("Cargo.toml"),
            "[package]\nname = \"toy\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        std::fs::write(toy.join("src/main.rs"), "fn main() {}\n").unwrap();
        let cargo = |target: Option<&str>| {
            let mut cargo = std::process::Command::new("cargo");
            match target {
                Some(target) => cargo.env("CARGO_TARGET_DIR", target),
                None => cargo.env_remove("CARGO_TARGET_DIR"),
            };
            cargo_target(&toy, cargo)
        };
        assert_eq!(cargo(None), Ok(Some(root.join("target"))));
        // A relative one is taken under the directory cargo runs in.
        assert_eq!(cargo(Some("t")), Ok(Some(toy.join("t"))));
        assert_eq!(
            cargo_target(&root.join("src"), std::process::Command::new("cargo")),
            Ok(None)
        );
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
            file.set_modified(taji_types::clock::system_now() - Duration::from_secs(age))
                .unwrap();
            path
        };
        std::fs::create_dir_all(&dir).unwrap();
        let why = program(&dir, run0, Some(&target)).unwrap_err();
        for place in [
            dir.display().to_string(),
            target.join("debug").display().to_string(),
            target.join("release").display().to_string(),
            "PATH".into(),
        ] {
            assert!(why.contains(&place), "{why}");
        }

        let release = built("release", 60);
        assert_eq!(program(&dir, run0, Some(&target)), Ok(release.clone()));
        let debug = built("debug", 3_600);
        assert_eq!(program(&dir, run0, Some(&target)), Ok(release));
        built("release", 7_200);
        assert_eq!(program(&dir, run0, Some(&target)), Ok(debug.clone()));

        // Only the deps cargo's dep-info lists judge the binary stale: a
        // newer stray, test module or second binary is not its build's.
        std::fs::create_dir_all(dir.join("src/bin")).unwrap();
        let source = dir.join("src/my main.rs");
        let old = std::fs::File::create(&source).unwrap();
        old.set_modified(taji_types::clock::system_now() - Duration::from_secs(7_200))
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
            program(&dir, run0, Some(&target)),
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
        assert_eq!(program(&dir, run0, Some(&target)), Ok(debug.clone()));
        std::fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(taji_types::clock::system_now())
            .unwrap();
        let why = program(&dir, run0, Some(&target)).unwrap_err();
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
        assert_eq!(program(&dir, run0, Some(&target)), Ok(local));
    }

    /// The report's words: each line as its step said it, and each skipped
    /// step once, by its reason.
    #[test]
    fn plugin_check_prints_each_line_as_said_and_each_skipped_step_once() {
        for said in [
            "PASS hello",
            "PASS read: toy.levels: 3 rows, 2 equal to live",
            "FAIL rows: levels row 1 column `spot` is missing or null — push it",
            "SKIP draw: no WebGPU adapter",
            "budget toy.heat: pan p95 4.2 ms over 100 frames (960x600)",
        ] {
            assert_eq!(Line::said(said).to_string(), said);
        }
        assert_eq!(
            Line::said("FAIL read: toy.levels: at 160 — fix"),
            Line {
                step: "read".into(),
                state: State::Fail,
                text: "toy.levels: at 160 — fix".into()
            }
        );

        let said =
            |lines: &[&str]| unproven(&lines.iter().map(|l| Line::said(l)).collect::<Vec<_>>());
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

    /// A toy plugin over a `trades` fixture that streams `query`, answers each `gap` with a row of it, and ends, also where its ask is refused.
    #[cfg(unix)]
    fn trades_toy(dir: &Path, query: &str) -> Manifest {
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.4, <0.5\"\n",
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
    fn heavy_plugin_check_answers_a_trades_stream_with_its_gap_or_the_kernels_refusal() {
        let tmp = tempfile::tempdir().unwrap();
        let m = trades_toy(tmp.path(), "symbols=equity:TOY");
        let (said, played) = ran(tmp.path(), &m);
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let played = played.expect("run passed rows");
        assert_eq!(
            played.rows["tape"],
            vec![json!({ "ts_utc": 101, "from_seq": 2, "to_seq": 3 })],
            "its `lost` line, a gap"
        );

        let m = trades_toy(tmp.path(), "symbols=equity:TOY&session=lunch");
        let (said, _) = ran(tmp.path(), &m);
        assert!(
            said.iter()
                .any(|l| l.starts_with("FAIL rows") && l.contains("session lunch: one of")),
            "{said:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_frames_a_batchs_depth_scope_and_a_shut_for_the_plugin_to_branch_on() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.4, <0.5\"\n",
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
            "  { name = \"shut\", type = \"int\" },\n",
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
                "{\"knowable_utc\":102,\"shut\":\"halt\",\"rows\":[]}\n",
            ),
        )
        .unwrap();
        // A frame naming `"levels":10` pushes levels 10, one naming the shut `halt` of `equity:TOY` shut 1,
        // any other 0. A shut's frame has no `seq`.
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
                "    *'\"seq\":'*|*'\"shut\":{'*)\n",
                "      at=$(printf '%s' \"$line\" | sed -n 's/.*\"knowable_utc\":\\([0-9]*\\).*/\\1/p')\n",
                "      n=0; case \"$line\" in *'\"levels\":10'*) n=10;; esac\n",
                "      s=0; case \"$line\" in *'\"shut\":{'*'\"reason\":\"halt\"'*'\"symbol\":\"equity:TOY\"'*) s=1;; esac\n",
                "      printf '{\"push\":{\"sub\":1,\"rows\":[{\"ts_utc\":%s,\"levels\":%s,\"shut\":%s}]}}\\n' \"$at\" \"$n\" \"$s\"\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let m = Manifest::try_parse(manifest_text).unwrap();
        let (said, played) = ran(tmp.path(), &m);
        assert!(said.iter().any(|l| l == "PASS rows"), "{said:?}");
        let played = played.expect("run passed rows");
        assert_eq!(
            played.rows["book"],
            vec![
                json!({ "ts_utc": 100, "levels": 10, "shut": 0 }),
                json!({ "ts_utc": 101, "levels": 0, "shut": 0 }),
                json!({ "ts_utc": 102, "levels": 0, "shut": 1 })
            ]
        );
    }

    #[test]
    fn plugin_check_waits_for_the_end_from_the_last_batch_handed_not_from_subscribe() {
        let subscribed = tokio::time::Instant::now();
        assert_eq!(live_due(None, subscribed), subscribed + LIVE_WAIT);
        let handed = subscribed + LIVE_WAIT * 2;
        assert_eq!(live_due(Some(handed), subscribed), handed + LIVE_WAIT);
    }

    #[test]
    fn plugin_check_parses_a_shut_or_by_order_depth_batch_and_refuses_a_line_off_its_form() {
        let fixture =
            |batches: &[&str]| format!("{{\"item\":\"future:ES\"}}\n{}\n", batches.join("\n"));
        let clear = r#"{"knowable_utc":1,"orders":[{"action":"clear","ts_event":"1"}],"rows":[]}"#;
        let add = r#"{"knowable_utc":2,"orders":[{"action":"add","ts_event":"2","order_id":"7","side":"bid","price":"1.5","size":"3","last":true}],"rows":[{"side":"bid","level":0,"price":"1.5","size":"3"}]}"#;
        let shut = r#"{"knowable_utc":3,"shut":"halt","rows":[]}"#;
        let plain = r#"{"knowable_utc":4,"rows":[]}"#;
        let parsed = parse("depth", &fixture(&[clear, add, shut])).unwrap();
        assert_eq!(parsed.batches[1].orders.as_ref().map(Vec::len), Some(1));
        assert_eq!(parsed.batches[2].orders, None);
        let refused =
            |product: &str, batches: &[&str]| parse(product, &fixture(batches)).unwrap_err();
        assert_eq!(
            refused("trades", &[clear]),
            "line 2: `orders` are a `depth` fixture's, not `trades`'"
        );
        let shut_orders = r#"{"knowable_utc":3,"shut":"halt","orders":[],"rows":[]}"#;
        assert_eq!(
            refused("depth", &[clear, shut_orders]),
            "line 3: a `shut` batch holds no orders"
        );
        assert_eq!(
            refused("depth", &[clear, plain]),
            "line 3: a by-order fixture states every batch's orders"
        );
        assert_eq!(
            refused("depth", &[plain, add]),
            "line 3: a by-order fixture states every batch's orders"
        );
        assert_eq!(
            refused("depth", &[add]),
            "line 2: a book opens with clear, not add"
        );
        let none = r#"{"knowable_utc":1,"orders":[],"rows":[]}"#;
        assert_eq!(
            refused("depth", &[none]),
            "line 2: a book opens with clear, not no event"
        );

        let text = concat!(
            "{\"item\":\"equity:TOY\"}\n",
            "{\"knowable_utc\":101,\"shut\":\"halt\",\"rows\":[]}\n",
        );
        assert_eq!(
            parse("depth", text).unwrap().batches[0].shut.as_deref(),
            Some("halt")
        );
        let text =
            "{\"item\":\"equity:TOY\"}\n{\"knowable_utc\":1,\"shut\":\"halt\",\"rows\":[{}]}";
        assert_eq!(
            parse("depth", text).unwrap_err(),
            "line 2: a `shut` batch holds no rows"
        );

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

    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_writes_stamped_rows_json_for_each_product() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.4, <0.5\"\n",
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
                "toy.levels": [{ "ts_utc": 100, "v": 7, "knowable_utc": 100, "recorded": false, "version": "0.1.0", "stated": false }],
                "toy.summary": [{ "ts_utc": 160, "n": 2, "knowable_utc": 160, "recorded": false, "version": "0.1.0", "stated": false }],
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_subscribes_each_product_on_its_own_fixtures_item() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.4, <0.5\"\n",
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
                "        p=chains; from=; [ \"$n\" = 2 ] && p=trades from='&from=1'\n",
                "        printf '{\"ask\":%s,\"get\":{\"product\":\"%s\",\"query\":\"symbols=%s:%s%s\"}}\\n' \"$n\" \"$p\" \"$c\" \"$a\" \"$from\"\n",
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

    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_scripts_names_declared_fix_for_an_unwritten_plot() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest_text = concat!(
            "id = \"toy\"\n",
            "name = \"Toy\"\n",
            "version = \"0.1.0\"\n",
            "taji = \">=0.4, <0.5\"\n",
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
            "[[kernel.indicators]]\n",
            "name = \"unread\"\n",
            "source = \"unread.rs\"\n",
        );
        std::fs::write(tmp.path().join("taji-plugin.toml"), manifest_text).unwrap();
        std::fs::write(
            tmp.path().join("unread.rs"),
            concat!(
                "use taji::*;\n",
                "\n",
                "#[derive(Clone)]\n",
                "pub struct Unread {\n",
                "    v: Plot,\n",
                "}\n",
                "\n",
                "impl Indicator for Unread {\n",
                "    const NAME: &'static str = \"Unread\";\n",
                "    const PANE: Pane = Pane::Own;\n",
                "    fn new(d: &mut Declare) -> Self {\n",
                "        d.plot(\"unwritten\", Kind::Line);\n",
                "        Unread { v: d.plot(\"v\", Kind::Line) }\n",
                "    }\n",
                "    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {\n",
                "        out.set(self.v, bar.close);\n",
                "    }\n",
                "}\n",
                "\n",
                "taji::export!(Unread);\n",
            ),
        )
        .unwrap();
        std::fs::create_dir_all(tmp.path().join("fixtures")).unwrap();
        std::fs::write(
            tmp.path().join("fixtures/chains.jsonl"),
            "{\"item\":\"index:$SPX\"}\n{\"knowable_utc\":100,\"rows\":[]}\n",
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
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"error\":\"lapsed\",\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
        let said = lines(tmp.path());
        let scripts = said
            .iter()
            .find(|l| l.starts_with("FAIL scripts:"))
            .unwrap_or_else(|| panic!("expected FAIL scripts, got {said:?}"));
        assert!(
            scripts.contains("read every input and write every plot you declare, or drop them"),
            "{scripts}"
        );
    }

    /// A toy over a `chains` fixture of a batch at each of `at` that pushes one
    /// row at 100 and ends.
    #[cfg(unix)]
    fn pushes_one(dir: &Path, at: &[i64]) {
        std::fs::write(
            dir.join("taji-plugin.toml"),
            concat!(
                "id = \"toy\"\n",
                "name = \"Toy\"\n",
                "version = \"0.1.0\"\n",
                "taji = \">=0.4, <0.5\"\n",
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
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("fixtures")).unwrap();
        let batches: String = (at.iter())
            .map(|t| format!("{{\"knowable_utc\":{t},\"rows\":[]}}\n"))
            .collect();
        std::fs::write(
            dir.join("fixtures/chains.jsonl"),
            format!("{{\"item\":\"index:$SPX\"}}\n{batches}"),
        )
        .unwrap();
        write_script(
            dir,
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
                "      printf '{\"end\":{\"sub\":1,\"status\":503,\"reason\":\"done\"}}\\n'\n",
                "      ;;\n",
                "  esac\n",
                "done\n",
            ),
        );
    }

    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_skips_prefix_on_one_batch_and_fails_it_when_strict() {
        let tmp = tempfile::tempdir().unwrap();
        pushes_one(tmp.path(), &[100]);
        let prefix = |strict| {
            let with = With {
                strict,
                ..With::default()
            };
            let report = report(tmp.path(), &with);
            let line = report.lines.iter().find(|l| l.step == "prefix").cloned();
            (line.map(|l| l.to_string()), report.fails())
        };
        let why = "prefix: nothing compared: half of the batches holds none; widen the fixture";
        assert_eq!(prefix(false), (Some(format!("SKIP {why}")), 0));
        assert_eq!(prefix(true), (Some(format!("FAIL {why}")), 1));
    }

    /// Every path under `dir`, `/` between parts, sorted.
    fn tree(dir: &Path) -> Vec<String> {
        fn walk(dir: &Path, above: &str, into: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{above}{}", entry.file_name().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), into);
                }
                into.push(name);
            }
        }
        let mut paths = Vec::new();
        walk(dir, "", &mut paths);
        paths.sort();
        paths
    }

    /// Given `out`, `check` writes nothing into the directory it checks. Inside
    /// the kernel's runtime it reports, and tells the process its feeds are
    /// played, so a wait in real time is no part of its rows. Up to `hello`, it
    /// plays no row.
    #[cfg(unix)]
    #[test]
    fn heavy_plugin_check_writes_where_told_says_its_feeds_are_played_and_stops_at_hello() {
        let (tmp, scratch) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        pushes_one(tmp.path(), &[100, 160]);
        let before = tree(tmp.path());
        let with = With {
            out: Some(scratch.path().join("out")),
            state: Some(scratch.path().join("state")),
            ..With::default()
        };
        let apart = report(tmp.path(), &with);
        assert_eq!(apart.fails(), 0, "{:?}", apart.printed());
        assert_eq!(tree(tmp.path()), before);
        let out = scratch.path().join("out");
        assert!(out.join("rows.json").is_file());
        assert!(out.join("rows/log").is_file(), "{:?}", tree(&out));

        let script = std::fs::read_to_string(tmp.path().join("toy.sh")).unwrap();
        let read = "IFS= read -r answer\ncase \"$answer\" in *'\"replay\":true'*) ;; *) exit 1 ;; esac\nwhile IFS=";
        write_script(
            tmp.path(),
            "toy.sh",
            &script.replacen("while IFS=", read, 1),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let inside = runtime.block_on(async { report(tmp.path(), &With::default()) });
        let said = inside.printed();
        assert!(said.iter().any(|l| l == "PASS prefix"), "{said:?}");
        assert_eq!(inside.fails(), 0, "{said:?}");

        let with = With {
            upto: Upto::Hello,
            ..With::default()
        };
        assert_eq!(
            report(tmp.path(), &with).printed(),
            ["PASS manifest", "PASS hello"]
        );
        std::fs::write(tmp.path().join("toy.sh"), "#!/bin/sh\nexit 1\n").unwrap();
        let said = report(tmp.path(), &with).printed();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[1].starts_with("FAIL hello: "), "{said:?}");
    }

    /// A plugin `id` over the scaffold's `chains` fixture, its `[process]`
    /// table `process`: its one product, `<id>.levels`, is each snapshot's
    /// open interest, live and by `read`, with a column `t` its script fills.
    fn levels_toy(dir: &Path, id: &str, process: &str) {
        let manifest = format!(
            r#"id = "{id}"
name = "Levels"
version = "0.1.0"
taji = ">=0.4, <0.5"
{process}
[grants]
reads = ["chains"]
[[sources]]
id = "{id}"
reads = [
  {{ class = "index", product = "{id}.levels", span = "history" }},
  {{ class = "index", product = "{id}.levels", span = "live", delay_s = 0 }},
]
[[products]]
name = "levels"
description = "Open interest by snapshot."
shape = "values"
columns = [
  {{ name = "ts_utc", type = "int" }},
  {{ name = "spot", type = "decimal", unit = "price" }},
  {{ name = "oi", type = "float" }},
  {{ name = "t", type = "float" }},
]
"#
        );
        std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
        std::fs::create_dir_all(dir.join("fixtures")).unwrap();
        std::fs::write(
            dir.join("fixtures/chains.jsonl"),
            include_str!("plugin/scaffold/chains.jsonl.tmpl"),
        )
        .unwrap();
    }

    /// [`levels_toy`] in Python, `pyck`, on the first-party lock `.python`
    /// carries for `pyarrow`: each snapshot decoded from its `get`'s
    /// `body_b64`, its column `t` `clock` (Python) or 0.
    fn python_toy(dir: &Path, clock: Option<&str>) {
        let process = "[process]\nrun = [\"main.py\"]\npython = { lock = \"requirements.lock\" }";
        levels_toy(dir, "pyck", process);
        std::fs::copy(
            Path::new(env!("TAJI_CHECKOUT")).join("substrate/taji-python/requirements.lock"),
            dir.join("requirements.lock"),
        )
        .unwrap();
        let script = r#"import base64
import json
import time

import pyarrow as pa

import taji

p = taji.plugin()


async def snapshots(item, upto=None):
    """Each chains snapshot of `item` at or before `upto`, oldest first, walked back one `get` at a time."""
    held, at = [], "" if upto is None else f"&at={upto}"
    while True:
        answer = await p.get("chains", f"symbols={item}{at}")
        table = pa.ipc.open_stream(base64.b64decode(answer["body_b64"])).read_all()
        if table.num_rows == 0:
            return held[::-1]
        ts = table.column("snapshot_dt").cast(pa.int64())[0].as_py() // 1_000_000
        spot = json.loads(table.schema.metadata[b"spot"])[item]
        oi = sum(float(v) for v in table.column("open_interest").to_pylist())
        held.append({"ts_utc": ts, "spot": spot, "oi": oi, "t": CLOCK})
        at = f"&at={ts - 1}"


@p.stream
async def stream(sub):
    for row in await snapshots(f"{sub['class']}:{sub['asked']}"):
        p.push(sub["sub"], [row])
    p.end(sub["sub"], 503, "the fixtures are played")


@p.read("pyck.levels")
async def read(ask):
    rows = await snapshots(f"{ask['class']}:{ask['asked']}", ask["to"] - 1)
    return [row for row in rows if row["ts_utc"] >= ask["from"]]


p.run()
"#;
        std::fs::write(
            dir.join("main.py"),
            script.replace("CLOCK", clock.unwrap_or("0.0")),
        )
        .unwrap();
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn plugin_check_runs_a_python_plugin_from_hello_through_read() {
        let tmp = tempfile::tempdir().unwrap();
        python_toy(tmp.path(), None);
        let said = lines(tmp.path());
        for step in ["hello", "rows", "determinism", "prefix"] {
            assert!(said.contains(&format!("PASS {step}")), "{step}: {said:?}");
        }
        assert!(
            said.contains(&"PASS read: pyck.levels: 4 rows, 4 equal to live".to_string()),
            "{said:?}"
        );
    }

    /// A write checks its version where it lays it, under `Kind::Written`: the
    /// packages it declares run on the lock beside them (here the one `.python`
    /// carries an environment of), and what the run writes stays out of it.
    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn plugin_check_runs_a_written_plugin_on_its_packages_lock_outside_its_directory() {
        let (tmp, scratch) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        python_toy(tmp.path(), None);
        let toml = tmp.path().join("taji-plugin.toml");
        let manifest = std::fs::read_to_string(&toml).unwrap().replace(
            "python = { lock = \"requirements.lock\" }",
            "python = { packages = [\"pyarrow\"] }",
        );
        std::fs::write(&toml, manifest).unwrap();
        let main = tmp.path().join("main.py");
        let script = std::fs::read_to_string(&main).unwrap().replace(
            "p = taji.plugin()\n",
            "p = taji.plugin()\nimport os\nopen(os.path.join(os.environ[\"HOME\"], \"blob.bin\"), \"wb\").write(b\"\\xff\\xfe\")\n",
        );
        std::fs::write(&main, script).unwrap();
        let before = tree(tmp.path());
        let with = With {
            kind: Kind::Written { version: 1 },
            out: Some(scratch.path().join("out")),
            state: Some(scratch.path().join("state")),
            ..With::default()
        };
        let said = report(tmp.path(), &with).printed();
        for step in ["hello", "rows", "determinism", "prefix"] {
            assert!(said.contains(&format!("PASS {step}")), "{step}: {said:?}");
        }
        assert_eq!(tree(tmp.path()), before);
        assert!(scratch.path().join("out/rows/data/blob.bin").is_file());
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn plugin_check_fails_a_python_plugin_reading_the_clock_at_determinism() {
        let tmp = tempfile::tempdir().unwrap();
        python_toy(tmp.path(), Some("time.time()"));
        let said = lines(tmp.path());
        assert!(said.contains(&"PASS rows".to_string()), "{said:?}");
        assert!(
            said.iter().any(|l| l.starts_with(
                "FAIL determinism: levels row 0 column `t` differs on a second run — "
            )),
            "{said:?}"
        );
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn plugin_check_fails_a_python_plugin_reading_rows_its_get_is_never_answered() {
        let tmp = tempfile::tempdir().unwrap();
        python_toy(tmp.path(), None);
        let main = tmp.path().join("main.py");
        let script = std::fs::read_to_string(&main).unwrap().replace(
            r#"pa.ipc.open_stream(base64.b64decode(answer["body_b64"])).read_all()"#,
            r#"pa.Table.from_pylist(answer["rows"])"#,
        );
        std::fs::write(&main, script).unwrap();
        let said = lines(tmp.path());
        assert!(
            said.iter()
                .any(|l| l.starts_with("FAIL rows: levels's live ended 500 ")
                    && l.contains("KeyError: 'rows'")),
            "{said:?}"
        );
    }

    /// [`levels_toy`] in TypeScript, `tsck`, on `@taji/process` alone: each
    /// snapshot read off its `get`'s Arrow IPC stream by the script itself,
    /// its column `t` `clock` (TypeScript) or 0.
    fn bun_toy(dir: &Path, clock: Option<&str>) {
        levels_toy(dir, "tsck", "[process]\nrun = [\"main.ts\"]\n[process.bun]");
        let script = r#"import { plugin } from "@taji/process";

const p = plugin();

/** Field `i` of the flatbuffer table at `table`: where it is, or 0 where absent. */
function field(v: DataView, table: number, i: number): number {
  const vtable = table - v.getInt32(table, true);
  const slot = 4 + 2 * i;
  const at = slot < v.getUint16(vtable, true) ? v.getUint16(vtable + slot, true) : 0;
  return at && table + at;
}
const follow = (v: DataView, at: number) => at + v.getUint32(at, true);
/** Scalar field `i`, 0 where absent: a flatbuffer omits a scalar at its default. */
function scalar(v: DataView, table: number, i: number, read: (at: number) => number): number {
  const at = field(v, table, i);
  return at && read(at);
}
const long = (v: DataView, table: number, i: number) => scalar(v, table, i, (at) => Number(v.getBigInt64(at, true)));
/** The tables of field `i`'s vector. */
function tables(v: DataView, table: number, i: number): number[] {
  const at = field(v, table, i);
  if (!at) return [];
  const vector = follow(v, at);
  return Array.from({ length: v.getUint32(vector, true) }, (_, k) => follow(v, vector + 4 + 4 * k));
}
function text(v: DataView, table: number, i: number): string {
  const at = follow(v, field(v, table, i));
  return new TextDecoder().decode(new Uint8Array(v.buffer, at + 4, v.getUint32(at, true)));
}
/** The buffers an Arrow field's column takes: a validity bitmap, a list's or a string's offsets, its data or its children's. */
function buffers(v: DataView, f: number): number {
  const type = v.getUint8(field(v, f, 2));
  const children = tables(v, f, 5).reduce((n, child) => n + buffers(v, child), 0);
  if (type === 13) return 1 + children;
  if (type === 12) return 2 + children;
  return type === 5 ? 3 : 2;
}

/** A chains page off the Arrow IPC stream a `get` answers: its rows, their `snapshot_dt` in seconds, their summed open interest and the schema's `spot` for `item`. */
function page(b64: string, item: string) {
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  const v = new DataView(bytes.buffer);
  const out = { rows: 0, ts: 0, oi: 0, spot: "" };
  let fields: number[] = [];
  for (let at = 0; v.getInt32(at + 4, true) > 0; ) {
    const message = follow(v, at + 8);
    const body = at + 8 + v.getInt32(at + 4, true);
    const header = follow(v, field(v, message, 2));
    const kind = v.getUint8(field(v, message, 1));
    if (kind === 1) {
      fields = tables(v, header, 1);
      for (const pair of tables(v, header, 2)) {
        if (text(v, pair, 0) === "spot") out.spot = JSON.parse(text(v, pair, 1))[item];
      }
    }
    if (kind === 3) {
      out.rows = long(v, header, 0);
      const list = follow(v, field(v, header, 2));
      const data = (n: number) => body + Number(v.getBigInt64(list + 4 + 16 * n, true));
      let n = 0;
      for (const f of fields) {
        const name = text(v, f, 0);
        if (name === "snapshot_dt" && out.rows > 0) out.ts = Number(v.getBigInt64(data(n + 1), true) / 1_000_000n);
        if (name === "open_interest") {
          const scale = 10 ** scalar(v, follow(v, field(v, f, 3)), 1, (at) => v.getInt32(at, true));
          for (let r = 0; r < out.rows; r++) {
            const at = data(n + 1) + 16 * r;
            out.oi += Number((v.getBigInt64(at + 8, true) << 64n) + v.getBigUint64(at, true)) / scale;
          }
        }
        n += buffers(v, f);
      }
    }
    at = body + long(v, message, 3);
  }
  return out;
}

/** Each chains snapshot of `item` at or before `upto`, oldest first, walked back one `get` at a time. */
async function snapshots(item: string, upto?: number) {
  const held = [];
  let at = upto === undefined ? "" : `&at=${upto}`;
  for (;;) {
    const got = await p.get("chains", `symbols=${item}${at}`);
    const { rows, ts, oi, spot } = page(got.body_b64, item);
    if (rows === 0) return held.reverse();
    held.push({ ts_utc: ts, spot, oi, t: CLOCK });
    at = `&at=${ts - 1}`;
  }
}

p.stream(async (sub) => {
  for (const row of await snapshots(`${sub.class}:${sub.asked}`)) p.push(sub.sub, [row]);
  p.end(sub.sub, 503, "the fixtures are played");
});

p.read("tsck.levels", async (ask) => {
  const rows = await snapshots(`${ask.class}:${ask.asked}`, (ask.to ?? 0) - 1);
  return rows.filter((row) => row.ts_utc >= (ask.from ?? 0));
});

p.run();
"#;
        std::fs::write(
            dir.join("main.ts"),
            script.replace("CLOCK", clock.unwrap_or("0")),
        )
        .unwrap();
    }

    // Windows' container starts no Bun plugin (`sandbox::NO_BUN`), and with no container the sandbox gate is shut.
    #[cfg(not(windows))]
    #[test]
    fn heavy_plugin_check_runs_a_bun_plugin_from_hello_through_read() {
        let tmp = tempfile::tempdir().unwrap();
        bun_toy(tmp.path(), None);
        let said = lines(tmp.path());
        for step in ["hello", "rows", "determinism", "prefix"] {
            assert!(said.contains(&format!("PASS {step}")), "{step}: {said:?}");
        }
        assert!(
            said.contains(&"PASS read: tsck.levels: 4 rows, 4 equal to live".to_string()),
            "{said:?}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn heavy_plugin_check_fails_a_bun_plugin_reading_the_clock_at_determinism() {
        let tmp = tempfile::tempdir().unwrap();
        bun_toy(tmp.path(), Some("Date.now()"));
        let said = lines(tmp.path());
        assert!(said.contains(&"PASS rows".to_string()), "{said:?}");
        assert!(
            said.iter().any(|l| l.starts_with(
                "FAIL determinism: levels row 0 column `t` differs on a second run — "
            )),
            "{said:?}"
        );
    }

    /// Each release's backend `at`, checked as a write of it is.
    fn every_releases_backend(at: &str) {
        for (release, dir) in crate::made::releases() {
            let (dir, scratch) = (dir.join(at), tempfile::tempdir().unwrap());
            let kind = Kind::Written { version: 1 };
            let m = manifest(&dir, kind).unwrap_or_else(|why| panic!("made/{release}/{at}: {why}"));
            let with = With {
                fixtures: Some(super::with(&dir, &m).unwrap()),
                upto: Upto::Read,
                kind,
                out: Some(scratch.path().join("out")),
                state: Some(scratch.path().join("state")),
                ..With::default()
            };
            let report = report(&dir, &with);
            let said = report.printed();
            assert_eq!(report.fails(), 0, "made/{release}/{at}: {said:?}");
            for step in ["hello", "rows", "read", "expected"] {
                assert!(
                    said.iter().any(|l| l.starts_with(&format!("PASS {step}"))),
                    "made/{release}/{at}: {step}: {said:?}"
                );
            }
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn heavy_every_releases_typescript_backend_answers() {
        every_releases_backend("typescript");
    }

    #[test]
    #[ignore = "runs Python: python_gate.sh"]
    fn every_releases_python_backend_answers() {
        every_releases_backend("python");
    }

    #[test]
    fn plugin_check_takes_a_python_or_bun_plugins_script_from_its_directory_alone() {
        type Toy = fn(&Path, Option<&str>);
        let toys: [(Toy, &str); 2] = [(python_toy, "main.py"), (bun_toy, "main.ts")];
        for (toy, script) in toys {
            let tmp = tempfile::tempdir().unwrap();
            toy(tmp.path(), None);
            std::fs::remove_file(tmp.path().join(script)).unwrap();
            let said = lines(tmp.path());
            let hello = said.iter().find(|l| l.starts_with("FAIL hello: "));
            assert!(
                hello.is_some_and(|l| l.contains(&format!("[process] `run[0]` `{script}`"))
                    && l.ends_with(" — put the script run[0] names in the plugin's directory")),
                "{said:?}"
            );
        }
    }
}
