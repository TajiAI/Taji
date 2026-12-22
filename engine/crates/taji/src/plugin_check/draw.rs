//! `draw`: writes the first run's stamped rows, the first fixture's item and
//! spots, the manifest's layers and products, and each shader layer's
//! validated module and `MARK` module to `draw/input.json` where the check
//! writes ([`super::With`]'s `out`, `<dir>/target/check` by default);
//! packs a custom layer's `ui/<name>.ts` into `draw/ui` there;
//! renders every layer alone through `ui/mock/app/check.ts` in headless
//! Chrome, each shot written to `draw/<layer>.png` there. The
//! harness answers what it saw of each layer as a `LAYER <json>` line, and
//! this file judges it: a shader layer drew on `webgpu`, timed its frames into
//! `data-shader-ms` and differs from itself drawn with no shader inside the
//! box `MARK` drawn as its shader changes; a `taji.levels` layer labels each
//! level of the newest row; a `taji.heatmap` layer draws a raster, as the
//! canvas's `data-layer-shapes` states it, that changes `VISIBLE` of the plot's
//! pixels against the pane shot without the layer, a `taji.bubbles` layer
//! a circle, and a `taji.footprint` layer changes `VISIBLE` of the plot and
//! draws a number (its box texts). After 100 redraws (one-pixel pans) a
//! shader layer's `data-shader-ms` is its `budget` line, which names the page
//! it was timed in; a heatmap, bubbles or footprint layer's frame p95 over
//! those pans is printed as its `budget` line, not judged, or a `SKIP` where
//! none was timed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};
use taji_plugin::{ColumnType, Manifest, UiLayer, Unit};

use super::{Played, With, fail};

const DRAW_WAIT: Duration = Duration::from_secs(600);
/// A shade that paints every rect it is given one colour: drawn in place of a layer's own, the pixels it changes are
/// where the shader draws, the only pixels `unshadedSame` compares.
const MARK: &str = "fn shade(in: ShadeIn) -> vec4f { return vec4f(1.0, 0.0, 1.0, 1.0); }";
/// The renderers whose layers `budget` pans and prints a frame p95 for: the raster's, the circles' and the cells'.
const PANNED: [&str; 4] = [
    "taji.heatmap",
    "taji.bubbles",
    "taji.footprint",
    "taji.volume_profile",
];

/// What the harness saw of one layer: its `LAYER <json>` line.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drew {
    layer: String,
    /// The indicator the scene binds it as: `data-shader-ms`'s key.
    binding: String,
    backend: String,
    /// The canvas's `data-shader-ms` after 100 redraws, a shader layer's alone.
    shader_ms: Option<String>,
    /// Each `.layer-label`'s text.
    labels: Vec<String>,
    /// A shader layer's capture matches its capture with `shader: null` inside its `MARK` box.
    unshaded_same: bool,
    /// The legend `!`'s reason.
    fault: Option<String>,
    timestamp_query: bool,
    /// `BUDGET_MS` of `packages/plugin/layer/budget.ts`.
    budget_ms: f64,
    /// The page the frames were timed in, `<w>x<h>@<scale>` CSS px.
    viewport: String,
    /// The raster it drew, if any.
    raster: Option<IgnoredAny>,
    /// The share of the plot's pixels that differ from the pane drawn without the layer.
    visible: f64,
    /// How many circles it drew, if any.
    circles: Option<u64>,
    /// How many box texts it drew, if it says.
    texts: Option<u64>,
    /// A `PANNED` layer's frame p95 in ms over 100 one-pixel pans.
    pan_p95: Option<f64>,
}

/// The least share of the plot a `taji.heatmap` or `taji.footprint` layer must change.
const VISIBLE: f64 = 0.02;

/// What a layer is held to beyond drawing.
#[derive(Debug, Default)]
struct Want {
    shader: bool,
    /// The price columns the newest row holds, each a `taji.levels` label.
    levels: Vec<String>,
    /// A `taji.heatmap` layer: a raster changing `VISIBLE` of the plot.
    raster: bool,
    /// A `taji.bubbles` layer: a circle drawn.
    circles: bool,
    /// A `taji.footprint` layer: cells changing `VISIBLE` of the plot and a number drawn.
    footprint: bool,
}

/// The `draw` step's line, then the `budget` step's lines.
pub(super) fn step(dir: &Path, m: &Manifest, with: &With, played: Option<&Played>) -> Vec<String> {
    let layers = || m.ui.iter().flat_map(|u| &u.layers);
    let shaded = layers().any(|l| l.shader.is_some());
    let panned = layers().any(|l| PANNED.contains(&l.renderer.as_str()));
    let (line, budget) = draw(dir, m, with, played).unwrap_or_else(|line| (line, None));
    let budget = if shaded || panned {
        budget.unwrap_or_else(|| {
            let how = if line.starts_with("FAIL ") {
                "failed"
            } else {
                "skipped"
            };
            vec![format!("SKIP budget: draw {how}")]
        })
    } else {
        vec!["SKIP budget: it declares no shader".into()]
    };
    std::iter::once(line).chain(budget).collect()
}

type Lines = (String, Option<Vec<String>>);

fn draw(dir: &Path, m: &Manifest, with: &With, played: Option<&Played>) -> Result<Lines, String> {
    let layers = m.ui.as_ref().map_or(&[][..], |u| u.layers.as_slice());
    if layers.is_empty() {
        return Err("SKIP draw: it declares no [[ui.layers]]".into());
    }
    let Some(played) = played else {
        return Err("SKIP draw: rows failed".into());
    };

    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let Some(root) = source_root(&canon) else {
        return Err(format!(
            "SKIP draw: it renders through Taji's source tree (ui/mock/app/check.ts), none above {} or the working directory: run check from inside a Taji checkout",
            dir.display()
        ));
    };

    let fixtures = super::fixtures(&canon, m).map_err(|line| {
        fail(
            "draw",
            line.strip_prefix("FAIL rows: ").unwrap_or(&line),
            "fix the fixture so rows pass",
        )
    })?;
    let Some(first) = fixtures.0.values().next() else {
        return Err(fail(
            "draw",
            "no fixture found",
            "write fixtures/<product>.jsonl for a product its manifest reads",
        ));
    };
    let spots: Vec<(i64, f64)> = (first.batches.iter())
        .filter_map(|b| {
            let spot = b.spot.as_deref()?.parse::<f64>().ok()?;
            Some((b.knowable_utc, spot))
        })
        .collect();
    if spots.is_empty() {
        return Err(fail(
            "draw",
            "the first fixture carries no spot",
            "add a spot to the fixture's batches",
        ));
    }

    let rows: BTreeMap<String, Vec<Value>> = (played.stamped(m).into_iter())
        .map(|(name, rows)| (format!("{}.{name}", m.id), rows))
        .collect();

    let mut shaders = serde_json::Map::new();
    let mut marks = serde_json::Map::new();
    let mut wants = BTreeMap::new();
    for layer in layers {
        if let Some(module) = crate::plugin::layer_shader(m, layer, &canon) {
            let module = module.map_err(|why| {
                fail(
                    "draw",
                    &format!("{}'s shader does not validate: {why}", layer.id),
                    "fix the shader step's FAIL first",
                )
            })?;
            shaders.insert(layer.id.clone(), json!(module));
            let product = (m.products.iter())
                .find(|p| format!("{}.{}", m.id, p.name) == layer.product)
                .expect("a layer's product is one of its plugin's: UiDecl::checked");
            let mark = crate::plugin::shader::module(layer, product, MARK)
                .expect("MARK validates against any prelude");
            marks.insert(layer.id.clone(), json!(mark));
        }
        let want = Want {
            shader: layer.shader.is_some(),
            levels: levels_wanted(
                m,
                layer,
                rows.get(&layer.product).map_or(&[], Vec::as_slice),
            ),
            raster: layer.renderer == "taji.heatmap",
            circles: layer.renderer == "taji.bubbles",
            footprint: layer.renderer == "taji.footprint",
        };
        wants.insert(layer.id.clone(), want);
    }

    let (out_dir, shown) = with.out(&canon, "draw");
    let writable = format!("make {shown} writable");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| fail("draw", &format!("{}: {e}", out_dir.display()), &writable))?;

    let custom = layers.iter().any(|l| l.renderer.starts_with("ui/"));
    let packed = out_dir.join("ui");
    if custom {
        let argv: Vec<String> = vec![
            "run".into(),
            "ui/pack.ts".into(),
            canon.to_string_lossy().into_owned(),
            "--out".into(),
            packed.to_string_lossy().into_owned(),
        ];
        let command = format!("bun {}", argv.join(" "));
        let output = crate::block_on(bun("draw", &root, &argv, &command))?;
        if !output.status.success() {
            return Err(unpacked(
                "draw",
                "its custom layers",
                &String::from_utf8_lossy(&output.stderr),
            ));
        }
    }

    let input_path = out_dir.join("input.json");
    let ids: Vec<&str> = layers.iter().map(|l| l.id.as_str()).collect();
    let products = products_row(m);
    let input = json!({
        "plugin": {
            "id": m.id,
            "version": m.version,
            "name": m.name,
            "layers": crate::plugin::layers_of(m, &crate::plugin::readiness::World::default()),
            "products": products,
        },
        "item": first.item,
        "spots": spots,
        "rows": rows,
        "layers": ids,
        "shaders": shaders,
        "marks": marks,
        "packed": custom.then(|| packed.to_string_lossy().into_owned()),
    });
    let bytes = serde_json::to_vec_pretty(&input)
        .map_err(|e| fail("draw", &format!("input.json: {e}"), "fix the plugin input"))?;
    std::fs::write(&input_path, bytes)
        .map_err(|e| fail("draw", &format!("{}: {e}", input_path.display()), &writable))?;

    let argv: Vec<String> = vec![
        "run".into(),
        "mock/app/check.ts".into(),
        input_path.to_string_lossy().into_owned(),
        out_dir.to_string_lossy().into_owned(),
    ];
    let command = format!("bun {}", argv.join(" "));
    let output = crate::block_on(bun("draw", &root.join("ui"), &argv, &command))?;
    Ok(parse_output(
        &command,
        output.status.success(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
        &wants,
    ))
}

/// `m`'s products as the harness's scenes state them. The mock kernel folds `every` only over a stored cells product, as the
/// kernel does, and `/read/plugins` states no `store`.
pub(super) fn products_row(m: &Manifest) -> Vec<Value> {
    (crate::plugin::products(m).into_iter().zip(&m.products))
        .map(|(row, decl)| {
            let mut row = json!(row);
            row["store"] = json!(decl.store);
            row
        })
        .collect()
}

/// A `taji.levels` layer's labels from the newest row: each scalar price
/// column it holds a value in, of the layer's default `columns` where it names
/// some. A list column draws unlabelled.
fn levels_wanted(m: &Manifest, layer: &UiLayer, rows: &[Value]) -> Vec<String> {
    if layer.renderer != "taji.levels" {
        return Vec::new();
    }
    let Some(newest) = rows.last() else {
        return Vec::new();
    };
    let named: Vec<&str> = (layer.style.iter())
        .find(|w| w.name == "columns")
        .and_then(|w| w.default.as_str())
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let product = (m.products.iter()).find(|p| format!("{}.{}", m.id, p.name) == layer.product);
    (product.iter().flat_map(|p| &p.columns))
        .filter(|c| c.unit == Some(Unit::Price))
        .filter(|c| {
            !matches!(
                c.r#type,
                ColumnType::ListFloat | ColumnType::ListDecimal | ColumnType::ListInt
            )
        })
        .filter(|c| named.is_empty() || named.contains(&c.name.as_str()))
        .filter(|c| newest.get(&c.name).is_some_and(|v| !v.is_null()))
        .map(|c| c.name.clone())
        .collect()
}

/// A column's name as a label says it (`wordsOf` in `packages/plugin/layer/tip.ts`).
pub(crate) fn words_of(column: &str) -> String {
    let mut chars = column.chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>());
    first.unwrap_or_default() + &chars.as_str().replace('_', " ")
}

/// The level names on the drawn labels: `Call wall · Magnet $6,000.00` names `Call wall` and `Magnet`.
fn label_names(labels: &[String]) -> BTreeSet<&str> {
    (labels.iter())
        .flat_map(|text| {
            text.rsplit_once(' ')
                .map_or(text.as_str(), |(names, _)| names)
                .split(" · ")
        })
        .collect()
}

/// `binding`'s figure in a `data-shader-ms` of `<binding>:<ms>` pairs.
fn shader_ms<'a>(attr: Option<&'a str>, binding: &str) -> Option<&'a str> {
    (attr?.split_whitespace()).find_map(|pair| pair.strip_prefix(binding)?.strip_prefix(':'))
}

/// The `draw` FAIL line for one drawn layer, if it is held to something it misses.
fn judged(d: &Drew, want: &Want) -> Option<String> {
    let legend = d
        .fault
        .as_ref()
        .map(|f| format!("; its legend says {f}"))
        .unwrap_or_default();
    if want.shader {
        if d.backend != "webgpu" {
            return Some(fail(
                "draw",
                &format!(
                    "{} drew on {}, where no shader runs, so its capture proves only the fallback",
                    d.layer, d.backend
                ),
                "run check where Chrome gives a WebGPU adapter (chrome://gpu)",
            ));
        }
        if d.timestamp_query && shader_ms(d.shader_ms.as_deref(), &d.binding).is_none() {
            return Some(fail(
                "draw",
                &format!(
                    "{} timed no shader frame (data-shader-ms holds no {}){legend}",
                    d.layer, d.binding
                ),
                "fix what stops its shader pass, then run check again",
            ));
        }
        if d.unshaded_same {
            return Some(fail(
                "draw",
                &format!(
                    "{} draws the same pixels with its shader as without it{legend}",
                    d.layer
                ),
                "make shade change the colour it is given (in.base), or drop the layer's shader",
            ));
        }
    }
    if want.raster {
        if d.raster.is_none() {
            return Some(fail(
                "draw",
                &format!("{} drew no raster{legend}", d.layer),
                "serve cells rows inside the fixture's bars, a `price` and a `value` list of one length each",
            ));
        }
        if d.visible < VISIBLE {
            return Some(fail(
                "draw",
                &format!(
                    "{} drew a raster on {:.1}% of the plot{legend}",
                    d.layer,
                    d.visible * 100.0
                ),
                "serve cells rows across the fixture's bars, at prices near its spots and sizes above 0",
            ));
        }
    }
    if want.circles && d.circles.unwrap_or(0) == 0 {
        return Some(fail(
            "draw",
            &format!("{} drew no circle{legend}", d.layer),
            "serve marks rows with a price and a size inside the fixture's bars, or lower its min_size style",
        ));
    }
    if want.footprint {
        if d.visible < VISIBLE {
            return Some(fail(
                "draw",
                &format!(
                    "{} drew cells on {:.1}% of the plot{legend}",
                    d.layer,
                    d.visible * 100.0
                ),
                "serve rows across the fixture's bars, at prices inside their range, and sizes above 0",
            ));
        }
        if d.texts.unwrap_or(0) == 0 {
            return Some(fail(
                "draw",
                &format!("{} drew no number{legend}", d.layer),
                "serve sizes in the cells, and prices few enough that a row has room for its text at 960x600",
            ));
        }
    }
    let names = label_names(&d.labels);
    (want.levels.iter())
        .find(|c| !names.contains(words_of(c).as_str()))
        .map(|column| {
            fail(
                "draw",
                &format!("{} draws no label for its {column} level", d.layer),
                "label each level the newest row holds, at its price",
            )
        })
}

/// A `PANNED` layer's `budget` line: printed, not judged.
fn panned(d: &Drew) -> String {
    match d.pan_p95 {
        Some(p95) => format!(
            "budget {}: pan p95 {p95:.1} ms over 100 frames ({})",
            d.layer, d.viewport
        ),
        None => format!("SKIP budget: {} timed none of its pan frames", d.layer),
    }
}

/// The `budget` lines: each shader layer's median GPU ms a frame against `BUDGET_MS`.
fn budget(drew: &[&Drew]) -> Vec<String> {
    if drew.iter().any(|d| !d.timestamp_query) {
        return vec!["SKIP budget: no timestamp-query".into()];
    }
    (drew.iter())
        .map(|d| {
            let ms = shader_ms(d.shader_ms.as_deref(), &d.binding).unwrap_or_default();
            let said = format!(
                "{} {ms} ms a frame at {} (budget {} ms)",
                d.layer, d.viewport, d.budget_ms
            );
            if ms.parse::<f64>().is_ok_and(|ms| ms <= d.budget_ms) {
                format!("PASS budget: {said}")
            } else {
                fail(
                    "budget",
                    &said,
                    "make shade cheaper (fewer expressions), or compute the value in the backend and serve it as a column",
                )
            }
        })
        .collect()
}

fn parse_output(
    command: &str,
    ok: bool,
    stdout: &str,
    stderr: &str,
    wants: &BTreeMap<String, Want>,
) -> Lines {
    let mut drew = Vec::new();
    for line in stdout.lines().map(str::trim) {
        if let Some(why) = line.strip_prefix("SKIP ") {
            return (format!("SKIP draw: {why}"), None);
        }
        if let Some(seen) = line.strip_prefix("LAYER ") {
            match serde_json::from_str::<Drew>(seen) {
                Ok(d) => drew.push(d),
                Err(e) => {
                    let why = format!("the draw harness answered {seen}: {e}");
                    return (
                        fail("draw", &why, &format!("run it by hand: {command}")),
                        None,
                    );
                }
            }
        }
    }
    if !ok {
        let why = format!("the draw harness failed: {}", last_line(stderr));
        return (
            fail("draw", &why, &format!("run it by hand: {command}")),
            None,
        );
    }
    if drew.is_empty() {
        let why = "the draw harness produced no result";
        return (
            fail("draw", why, &format!("run it by hand: {command}")),
            None,
        );
    }
    let none = Want::default();
    let want = |d: &Drew| wants.get(&d.layer).unwrap_or(&none);
    if let Some(line) = drew.iter().find_map(|d| judged(d, want(d))) {
        return (line, None);
    }
    let shaded: Vec<&Drew> = drew.iter().filter(|d| want(d).shader).collect();
    let pans = (drew.iter())
        .filter(|d| want(d).raster || want(d).circles || want(d).footprint)
        .map(panned);
    (
        "PASS draw".into(),
        Some(budget(&shaded).into_iter().chain(pans).collect()),
    )
}

/// The `step` line of a pack of `what` that failed.
pub(super) fn unpacked(step: &str, what: &str, stderr: &str) -> String {
    fail(
        step,
        &format!("packing {what} failed: {}", packer_said(stderr)),
        "fix what it names",
    )
}

/// The packer's own text after its `Build failed with` line: each error's
/// reason, file and line; [`last_line`] where it never built.
fn packer_said(stderr: &str) -> &str {
    (stderr.split_once("Build failed with"))
        .and_then(|(_, rest)| rest.split_once('\n'))
        .map(|(_, said)| said.trim())
        .filter(|said| !said.is_empty())
        .unwrap_or_else(|| last_line(stderr))
}

/// The error a run's stderr ends on: Bun closes a throw with its stack and its own version line, so the last line naming
/// an error, else the last line.
pub(super) fn last_line(text: &str) -> &str {
    let lines = || text.lines().rev().map(str::trim).filter(|l| !l.is_empty());
    (lines().find(|l| {
        l.starts_with("error:") || l.split(':').next().is_some_and(|w| w.ends_with("Error"))
    }))
    .or_else(|| lines().next())
    .unwrap_or("exited non-zero")
}

/// The first ancestor of `canon`, else of cwd, that holds `ui/mock/app/check.ts`.
pub(super) fn source_root(canon: &Path) -> Option<PathBuf> {
    let find = |start: &Path| {
        (start.ancestors())
            .find(|a| a.join("ui/mock/app/check.ts").is_file())
            .map(Path::to_path_buf)
    };
    find(canon).or_else(|| std::env::current_dir().ok().and_then(|cwd| find(&cwd)))
}

/// `bun <argv>` in `cwd`; Err the `step` line where it does not run.
pub(super) async fn bun(
    step: &str,
    cwd: &Path,
    argv: &[String],
    command: &str,
) -> Result<std::process::Output, String> {
    let child = match tokio::process::Command::new("bun")
        .args(argv)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("SKIP {step}: bun is not on PATH"));
        }
        Err(e) => {
            return Err(fail(
                step,
                &format!("{command} failed: {e}"),
                "run it by hand",
            ));
        }
    };
    match tokio::time::timeout(DRAW_WAIT, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(e)) => Err(fail(
            step,
            &format!("{command} failed: {e}"),
            "run it by hand",
        )),
        Err(_) => Err(fail(
            step,
            &format!("{command} ran past {} s", DRAW_WAIT.as_secs()),
            "run it by hand",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toy(extra: &str) -> Manifest {
        Manifest::try_parse(&format!(
            "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n[process]\nrun = [\"toy\"]\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn plugin_check_draw_skips_no_layers_and_failed_rows_and_budget_no_shader() {
        let none = toy("");
        assert_eq!(
            step(Path::new("."), &none, &With::default(), None),
            [
                "SKIP draw: it declares no [[ui.layers]]",
                "SKIP budget: it declares no shader"
            ]
        );
        let stock = toy(concat!(
            "[[products]]\nname = \"p\"\ndescription = \"d\"\nshape = \"values\"\n",
            "columns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"decimal\", unit = \"price\" }]\n",
            "[[ui.layers]]\nid = \"toy.l\"\nlabel = \"L\"\nproduct = \"toy.p\"\nrenderer = \"taji.levels\"\n",
        ));
        assert_eq!(
            step(Path::new("."), &stock, &With::default(), None),
            [
                "SKIP draw: rows failed",
                "SKIP budget: it declares no shader"
            ]
        );
        let shaded = toy(concat!(
            "[[products]]\nname = \"p\"\ndescription = \"d\"\nshape = \"profile\"\n",
            "columns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"list<decimal>\", unit = \"price\" }, { name = \"value\", type = \"list<float>\" }]\n",
            "[[ui.layers]]\nid = \"toy.s\"\nlabel = \"S\"\nproduct = \"toy.p\"\nrenderer = \"taji.profile\"\nshader = \"ui/s.wgsl\"\n",
        ));
        assert_eq!(
            step(Path::new("."), &shaded, &With::default(), None),
            ["SKIP draw: rows failed", "SKIP budget: draw skipped"]
        );
        let heat = toy(concat!(
            "[[products]]\nname = \"p\"\ndescription = \"d\"\nshape = \"cells\"\nstore = true\n",
            "columns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"span_ms\", type = \"int\" }, { name = \"step\", type = \"decimal\" }, { name = \"price\", type = \"list<decimal>\", unit = \"price\" }, { name = \"value\", type = \"list<float>\" }]\n",
            "[[ui.layers]]\nid = \"toy.h\"\nlabel = \"H\"\nproduct = \"toy.p\"\nrenderer = \"taji.heatmap\"\n",
        ));
        assert_eq!(
            step(Path::new("."), &heat, &With::default(), None),
            ["SKIP draw: rows failed", "SKIP budget: draw skipped"]
        );
    }

    #[test]
    fn plugin_check_draw_wants_each_level_the_newest_row_holds_of_its_columns() {
        let m = toy(concat!(
            "[[products]]\nname = \"p\"\ndescription = \"d\"\nshape = \"values\"\n",
            "columns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"call_wall\", type = \"decimal\", unit = \"price\", nullable = true }, { name = \"flip\", type = \"decimal\", unit = \"price\", nullable = true }, { name = \"max_pain\", type = \"decimal\", unit = \"price\" }, { name = \"net\", type = \"float\" }]\n",
            "[[ui.layers]]\nid = \"toy.l\"\nlabel = \"L\"\nproduct = \"toy.p\"\nrenderer = \"taji.levels\"\n",
            "style = [{ name = \"columns\", type = \"string\", default = \"flip,call_wall\" }]\n",
        ));
        let layer = &m.ui.as_ref().unwrap().layers[0];
        let rows = [
            json!({ "ts_utc": 1, "call_wall": null, "flip": "1", "max_pain": "2", "net": 1.0 }),
            json!({ "ts_utc": 2, "call_wall": "3", "flip": null, "max_pain": "2", "net": 1.0 }),
        ];
        assert_eq!(levels_wanted(&m, layer, &rows), ["call_wall"]);
        assert_eq!(words_of("call_wall"), "Call wall");
        assert_eq!(
            label_names(&[
                "Call wall · Magnet · Max pain $6,000.00".into(),
                "Flip 5,990".into()
            ]),
            BTreeSet::from(["Call wall", "Magnet", "Max pain", "Flip"])
        );
    }

    #[test]
    fn plugin_check_draw_wants_no_label_for_a_list_column() {
        let toml = |columns: &str| {
            toy(&format!(
                concat!(
                    "[[products]]\nname = \"p\"\ndescription = \"d\"\nshape = \"values\"\n",
                    "columns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"lines\", type = \"list<float>\", unit = \"price\" }}, {{ name = \"p50\", type = \"float\", unit = \"price\" }}]\n",
                    "[[ui.layers]]\nid = \"toy.l\"\nlabel = \"L\"\nproduct = \"toy.p\"\nrenderer = \"taji.levels\"\n",
                    "style = [{{ name = \"columns\", type = \"string\", default = \"{}\" }}]\n",
                ),
                columns
            ))
        };
        let rows = [json!({ "ts_utc": 1, "lines": [1.0, 2.0], "p50": 1.5 })];
        for (columns, wanted) in [("", &["p50"][..]), ("lines", &[][..])] {
            let m = toml(columns);
            let layer = &m.ui.as_ref().unwrap().layers[0];
            assert_eq!(
                levels_wanted(&m, layer, &rows),
                wanted,
                "columns {columns:?}"
            );
        }
    }

    #[test]
    fn plugin_check_draw_reads_its_binding_in_shader_ms() {
        assert_eq!(shader_ms(Some("a:0.4 b:12.0"), "b"), Some("12.0"));
        assert_eq!(shader_ms(Some("ab:0.4"), "a"), None);
        assert_eq!(shader_ms(None, "a"), None);
    }

    const CMD: &str = "bun run mock/app/check.ts a b c";

    /// A `LAYER` answer of a layer drawn as wanted, `fields` over it.
    fn layer(name: &str, fields: &str) -> String {
        let mut seen = json!({
            "layer": format!("taji-gex.{name}"), "binding": "b1", "backend": "webgpu",
            "shaderMs": "b1:0.4", "labels": [],
            "unshadedSame": false, "fault": null, "timestampQuery": true, "budgetMs": 2,
            "viewport": "960x600", "visible": 0.5,
        });
        let fields: serde_json::Map<String, Value> =
            serde_json::from_str(&format!("{{{fields}}}")).unwrap();
        seen.as_object_mut().unwrap().extend(fields);
        format!("LAYER {seen}\n")
    }

    fn wants(shaded: &[&str], levels: &[(&str, &str)]) -> BTreeMap<String, Want> {
        let mut wants: BTreeMap<String, Want> = BTreeMap::new();
        for name in shaded {
            wants.entry(format!("taji-gex.{name}")).or_default().shader = true;
        }
        for (name, column) in levels {
            let want = wants.entry(format!("taji-gex.{name}")).or_default();
            want.levels.push((*column).into());
        }
        wants
    }

    fn parsed(stdout: &str, wants: &BTreeMap<String, Want>) -> Lines {
        parse_output(CMD, true, stdout, "", wants)
    }

    /// A failed pack's line holds the packer's reason, file and line, not the
    /// box corner it ends on; a packer that never built, its last line.
    #[test]
    fn plugin_check_draw_says_why_a_pack_failed() {
        let said = "[builtin:vite-transform] Unexpected token\n    ╭─[ plugin.tsx:10:11 ]\n    │\n 10 │ const x = ;\n    │           ┬  \n    │           ╰── \n────╯";
        assert_eq!(
            unpacked(
                "pane",
                "ui/plugin.tsx",
                &format!("✗ Build failed in 101ms\nBuild failed with 1 error:\n\n{said}\n\n")
            ),
            format!("FAIL pane: packing ui/plugin.tsx failed: {said} — fix what it names")
        );
        assert_eq!(
            unpacked(
                "draw",
                "its custom layers",
                "error: Cannot find module 'vite'\n\nBun v1.4.4\n"
            ),
            "FAIL draw: packing its custom layers failed: error: Cannot find module 'vite' — fix what it names"
        );
    }

    #[test]
    fn plugin_check_draw_parses_harness_skips_and_failures() {
        let none = wants(&[], &[]);
        assert_eq!(
            parsed("SKIP Chrome did not start: no binary\n", &none),
            ("SKIP draw: Chrome did not start: no binary".into(), None)
        );
        assert_eq!(
            parse_output(CMD, false, "", "line 1\nboom\n\n", &none).0,
            "FAIL draw: the draw harness failed: boom — run it by hand: bun run mock/app/check.ts a b c"
        );
        // Bun's own trace: the source excerpt, the error, its stack, then the runtime's version.
        let thrown = "111 |   await page.waitForLoadState(\"networkidle\");\n                   ^\nTimeoutError: waitForLoadState: Timeout 30000ms exceeded.\n  log: [],\n      at play (/x/play.ts:111:14)\n\nBun v1.4.4 (macOS arm64)\n";
        assert_eq!(
            parse_output(CMD, false, "", thrown, &none).0,
            "FAIL draw: the draw harness failed: TimeoutError: waitForLoadState: Timeout 30000ms exceeded. — run it by hand: bun run mock/app/check.ts a b c"
        );
        assert_eq!(
            parsed("", &none).0,
            "FAIL draw: the draw harness produced no result — run it by hand: bun run mock/app/check.ts a b c"
        );
        assert_eq!(
            parsed(&layer("walls", ""), &none),
            ("PASS draw".into(), Some(vec![]))
        );
    }

    #[test]
    fn plugin_check_draw_fails_a_shader_layer_on_its_backend_its_timing_or_no_change() {
        let shaded = wants(&["profile"], &[]);
        assert_eq!(
            parsed(&layer("profile", "\"backend\":\"webgl2\""), &shaded).0,
            "FAIL draw: taji-gex.profile drew on webgl2, where no shader runs, so its capture proves only the fallback — run check where Chrome gives a WebGPU adapter (chrome://gpu)"
        );
        assert_eq!(
            parsed(
                &layer(
                    "profile",
                    "\"shaderMs\":null,\"fault\":\"Shader off: invalid\""
                ),
                &shaded
            )
            .0,
            "FAIL draw: taji-gex.profile timed no shader frame (data-shader-ms holds no b1); its legend says Shader off: invalid — fix what stops its shader pass, then run check again"
        );
        assert_eq!(
            parsed(&layer("profile", "\"unshadedSame\":true"), &shaded).0,
            "FAIL draw: taji-gex.profile draws the same pixels with its shader as without it — make shade change the colour it is given (in.base), or drop the layer's shader"
        );
        // The same answers from a layer with no shader pass.
        let stock = wants(&[], &[]);
        let answer = layer(
            "profile",
            "\"backend\":\"webgl2\",\"shaderMs\":null,\"unshadedSame\":true",
        );
        assert_eq!(parsed(&answer, &stock).0, "PASS draw");
    }

    #[test]
    fn plugin_check_draw_fails_a_level_with_no_label_in_the_dom() {
        let levels = wants(&[], &[("walls", "call_wall"), ("walls", "max_pain")]);
        let labels = "\"labels\":[\"Call wall · Flip $6,000.00\"]";
        assert_eq!(
            parsed(&layer("walls", labels), &levels).0,
            "FAIL draw: taji-gex.walls draws no label for its max_pain level — label each level the newest row holds, at its price"
        );
        let labels = "\"labels\":[\"Call wall · Flip $6,000.00\",\"Max pain $5,990.00\"]";
        assert_eq!(parsed(&layer("walls", labels), &levels).0, "PASS draw");
    }

    #[test]
    fn plugin_check_budget_passes_under_fails_over_and_skips_with_no_timestamp_query() {
        let shaded = wants(&["profile"], &[]);
        assert_eq!(
            parsed(&layer("profile", ""), &shaded),
            (
                "PASS draw".into(),
                Some(vec![
                    "PASS budget: taji-gex.profile 0.4 ms a frame at 960x600 (budget 2 ms)".into()
                ])
            )
        );
        assert_eq!(
            parsed(&layer("profile", "\"shaderMs\":\"b1:3.4\""), &shaded).1,
            Some(vec![
                "FAIL budget: taji-gex.profile 3.4 ms a frame at 960x600 (budget 2 ms) — make shade cheaper (fewer expressions), or compute the value in the backend and serve it as a column".into()
            ])
        );
        assert_eq!(
            parsed(
                &layer("profile", "\"shaderMs\":null,\"timestampQuery\":false"),
                &shaded
            )
            .1,
            Some(vec!["SKIP budget: no timestamp-query".into()])
        );
    }

    #[test]
    fn plugin_check_draw_wants_a_raster_on_2_percent_of_the_plot_and_a_circle() {
        let mut want = wants(&[], &[]);
        want.entry("taji-gex.heat".into()).or_default().raster = true;
        want.entry("taji-gex.dots".into()).or_default().circles = true;
        let heat = |fields: &str| layer("heat", fields);
        assert_eq!(
            parsed(
                &heat("\"raster\":{\"w\":120,\"h\":300},\"visible\":0.02,\"panP95\":4.2"),
                &want
            )
            .0,
            "PASS draw"
        );
        assert_eq!(
            parsed(
                &heat("\"raster\":{\"w\":120,\"h\":300},\"visible\":0.0042"),
                &want
            )
            .0,
            "FAIL draw: taji-gex.heat drew a raster on 0.4% of the plot — serve cells rows across the fixture's bars, at prices near its spots and sizes above 0"
        );
        assert_eq!(
            parsed(
                &heat("\"fault\":\"taji.heatmap needs a `step` column\""),
                &want
            )
            .0,
            "FAIL draw: taji-gex.heat drew no raster; its legend says taji.heatmap needs a `step` column — serve cells rows inside the fixture's bars, a `price` and a `value` list of one length each"
        );
        assert_eq!(
            parsed(&layer("dots", "\"circles\":12"), &want).0,
            "PASS draw"
        );
        assert_eq!(
            parsed(&layer("dots", "\"circles\":0"), &want).0,
            "FAIL draw: taji-gex.dots drew no circle — serve marks rows with a price and a size inside the fixture's bars, or lower its min_size style"
        );
    }

    #[test]
    fn plugin_check_draw_wants_a_footprint_on_2_percent_of_the_plot_and_a_number() {
        let mut want = wants(&[], &[]);
        want.entry("taji-gex.foot".into()).or_default().footprint = true;
        let foot = |fields: &str| layer("foot", fields);
        assert_eq!(
            parsed(
                &foot("\"visible\":0.02,\"texts\":604,\"panP95\":4.2"),
                &want
            ),
            (
                "PASS draw".into(),
                Some(vec![
                    "budget taji-gex.foot: pan p95 4.2 ms over 100 frames (960x600)".into()
                ])
            )
        );
        assert_eq!(
            parsed(&foot("\"visible\":0.0042,\"texts\":604"), &want).0,
            "FAIL draw: taji-gex.foot drew cells on 0.4% of the plot — serve rows across the fixture's bars, at prices inside their range, and sizes above 0"
        );
        assert_eq!(
            parsed(&foot("\"texts\":0"), &want).0,
            "FAIL draw: taji-gex.foot drew no number — serve sizes in the cells, and prices few enough that a row has room for its text at 960x600"
        );
        assert_eq!(
            parsed(&foot("\"fault\":\"Layer off: boom\""), &want).0,
            "FAIL draw: taji-gex.foot drew no number; its legend says Layer off: boom — serve sizes in the cells, and prices few enough that a row has room for its text at 960x600"
        );
    }

    #[test]
    fn plugin_check_budget_prints_a_pan_line_for_every_raster_or_circles_layer() {
        let mut want = wants(&[], &[]);
        want.entry("taji-gex.heat".into()).or_default().raster = true;
        want.entry("taji-gex.dots".into()).or_default().circles = true;
        let drawn = layer("heat", "\"raster\":{},\"panP95\":4.2")
            + &layer("dots", "\"circles\":3,\"panP95\":null")
            + &layer("walls", "");
        assert_eq!(
            parsed(&drawn, &want),
            (
                "PASS draw".into(),
                Some(vec![
                    "budget taji-gex.heat: pan p95 4.2 ms over 100 frames (960x600)".into(),
                    "SKIP budget: taji-gex.dots timed none of its pan frames".into(),
                ])
            )
        );
    }
}
