//! `pane`: packs `<dir>/ui/plugin.tsx` into `<dir>/target/check/pane/ui`, writes
//! the manifest's panes and grants and the rows each pane reads to
//! `<dir>/target/check/pane/input.json`, draws each `[[ui.panes]]` alone
//! through `ui/mock/app/check.ts` in headless Chrome and compares
//! `<dir>/target/check/pane/<word>.png` against `<dir>/golden/pane.<word>.png`
//! (or writes the golden under `--bless`). The rows are the first run's
//! stamped rows for the plugin's own products and, for each other product of
//! `[grants] reads`, the newest batch of `fixtures/<product>.jsonl`, as
//! `GET /get/<product>` answers them. The harness answers what it saw of each
//! pane as a `PANE <json>` line, and this file judges it: the host took its
//! frame's hello, no uncaught error, a `Chart` that states at least one rect,
//! and the golden.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use taji_plugin::Manifest;

use super::draw::{bun, last_line, products_row, source_root};
use super::{Played, fail};

/// What the harness saw of one pane: its `PANE <json>` line.
#[derive(Debug, Deserialize)]
struct Drew {
    word: String,
    /// The `Chart`'s `data-chart-shapes`, null where none drew.
    shapes: Option<Shapes>,
    /// The host's sentence where it refused the frame at its hello.
    hello: Option<String>,
    /// An uncaught exception, or the `Chart`'s own refusal.
    error: Option<String>,
    /// How the capture differs from its golden past the tolerance, or that it has none.
    diff: Option<String>,
    /// Why its pixels were not compared: its goldens were blessed on another renderer.
    golden: Option<String>,
    blessed: bool,
}

#[derive(Debug, Deserialize)]
struct Shapes {
    rects: u64,
}

/// The `pane` step's line, none for a plugin with no `[[ui.panes]]`.
pub(super) fn step(
    dir: &Path,
    m: &Manifest,
    played: Option<&Played>,
    bless: bool,
) -> Option<String> {
    if m.ui.as_ref().is_none_or(|ui| ui.panes.is_empty()) {
        return None;
    }
    Some(pane(dir, m, played, bless).unwrap_or_else(|line| line))
}

fn pane(dir: &Path, m: &Manifest, played: Option<&Played>, bless: bool) -> Result<String, String> {
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let Some(root) = source_root(&canon) else {
        return Err(format!(
            "SKIP pane: it packs and renders through Taji's source tree (ui/pack.ts, ui/mock/app/check.ts), none above {} or the working directory: run check from inside a Taji checkout",
            dir.display()
        ));
    };
    if played.is_none() && !m.products.is_empty() {
        return Err("SKIP pane: rows failed".into());
    }
    let rows = rows(&canon, m, played)?;

    let out_dir = canon.join("target/check/pane");
    let packed = out_dir.join("ui");
    let writable = |why: String| fail("pane", &why, "make target/check/pane writable");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| writable(format!("{}: {e}", out_dir.display())))?;

    let argv: Vec<String> = vec![
        "run".into(),
        "ui/pack.ts".into(),
        canon.to_string_lossy().into_owned(),
        "--out".into(),
        packed.to_string_lossy().into_owned(),
    ];
    let command = format!("bun {}", argv.join(" "));
    let output = crate::block_on(bun("pane", &root, &argv, &command))?;
    if !output.status.success() {
        return Err(fail(
            "pane",
            &format!(
                "packing ui/plugin.tsx failed: {}",
                last_line(&String::from_utf8_lossy(&output.stderr))
            ),
            &format!("run it by hand from Taji's source tree: {command}"),
        ));
    }

    let input_path = out_dir.join("input.json");
    let bytes = serde_json::to_vec_pretty(&input(m, &rows, &packed))
        .map_err(|e| fail("pane", &format!("input.json: {e}"), "fix the plugin input"))?;
    std::fs::write(&input_path, bytes)
        .map_err(|e| writable(format!("{}: {e}", input_path.display())))?;

    let golden_dir = canon.join("golden");
    let mut argv: Vec<String> = vec![
        "run".into(),
        "mock/app/check.ts".into(),
        input_path.to_string_lossy().into_owned(),
        out_dir.to_string_lossy().into_owned(),
        golden_dir.to_string_lossy().into_owned(),
    ];
    if bless {
        argv.push("--bless".into());
    }
    let command = format!("bun {}", argv.join(" "));
    let output = crate::block_on(bun("pane", &root.join("ui"), &argv, &command))?;
    parse_output(
        dir,
        &golden_dir,
        &command,
        output.status.success(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

/// The rows by product the panes read: the plugin's own products' stamped rows from the first run, then the newest batch's
/// `rows` of the fixture of each other product it is granted.
fn rows(
    dir: &Path,
    m: &Manifest,
    played: Option<&Played>,
) -> Result<BTreeMap<String, Vec<Value>>, String> {
    let mut rows: BTreeMap<String, Vec<Value>> = played
        .map(|p| p.stamped(m))
        .into_iter()
        .flatten()
        .map(|(name, rows)| (format!("{}.{name}", m.id), rows))
        .collect();
    for product in &m.grants.reads {
        if rows.contains_key(product) {
            continue;
        }
        let named = format!("fixtures/{product}.jsonl");
        let text = std::fs::read_to_string(dir.join(&named)).map_err(|e| {
            fail(
                "pane",
                &format!("{named}: {e}"),
                &format!(
                    "write {named}: line 1 {{\"item\": \"<class>:<symbol>\"}}, then a batch {{\"knowable_utc\", \"rows\"}} a line, the rows GET /get/{product} answers"
                ),
            )
        })?;
        let fixture = super::parse(product, &text).map_err(|why| {
            fail(
                "pane",
                &format!("{named} {why}"),
                "write it as check's fixture: line 1 {\"item\"}, then one batch {\"knowable_utc\", \"rows\"} a line, ascending",
            )
        })?;
        let newest = fixture.batches.last().map(|b| b.rows.clone());
        rows.insert(product.clone(), newest.unwrap_or_default());
    }
    Ok(rows)
}

/// The harness's `PaneInput` (`ui/mock/app/scenes.ts`).
fn input(m: &Manifest, rows: &BTreeMap<String, Vec<Value>>, packed: &Path) -> Value {
    let panes = m.ui.as_ref().map_or(&[][..], |ui| ui.panes.as_slice());
    json!({
        "plugin": {
            "id": m.id,
            "version": m.version,
            "name": m.name,
            "panes": panes,
            "reads": m.ui_reads(),
            "products": products_row(m),
        },
        "rows": rows,
        "packed": packed.to_string_lossy(),
    })
}

fn parse_output(
    dir: &Path,
    golden_dir: &Path,
    command: &str,
    ok: bool,
    stdout: &str,
    stderr: &str,
) -> Result<String, String> {
    let mut drew = Vec::new();
    for line in stdout.lines().map(str::trim) {
        if let Some(why) = line.strip_prefix("SKIP ") {
            return Ok(format!("SKIP pane: {why}"));
        }
        if let Some(seen) = line.strip_prefix("PANE ") {
            match serde_json::from_str::<Drew>(seen) {
                Ok(d) => drew.push(d),
                Err(e) => {
                    let why = format!("the pane harness answered {seen}: {e}");
                    return Err(fail("pane", &why, &format!("run it by hand: {command}")));
                }
            }
        }
    }
    if !ok {
        let why = format!("the pane harness failed: {}", last_line(stderr));
        return Err(fail("pane", &why, &format!("run it by hand: {command}")));
    }
    if drew.is_empty() {
        let why = "the pane harness produced no result";
        return Err(fail("pane", why, &format!("run it by hand: {command}")));
    }
    if let Some(line) = drew.iter().find_map(|d| judged(dir, golden_dir, d)) {
        return Err(line);
    }
    let blessed: Vec<&str> = (drew.iter())
        .filter(|d| d.blessed)
        .map(|d| d.word.as_str())
        .collect();
    Ok(super::passed(
        "pane",
        &blessed,
        drew.iter().find_map(|d| d.golden.as_deref()),
    ))
}

/// The FAIL line for one drawn pane, if it is held to something it misses.
fn judged(dir: &Path, golden_dir: &Path, d: &Drew) -> Option<String> {
    let word = &d.word;
    if let Some(sentence) = &d.hello {
        return Some(fail(
            "pane",
            &format!("{word}: the host refused its frame: {sentence}"),
            "make definePlugin's id, panes and items say what [ui] of taji-plugin.toml says, and pack it again",
        ));
    }
    if let Some(error) = &d.error {
        return Some(fail(
            "pane",
            &format!("{word}: {error}"),
            "fix what the pane throws or the Chart refuses, then run check again",
        ));
    }
    if d.shapes.as_ref().is_some_and(|s| s.rects == 0) {
        return Some(fail(
            "pane",
            &format!("{word}'s Chart states \"rects\": 0"),
            "serve rows its shapes function draws: fixtures/<product>.jsonl rows with a positive size column",
        ));
    }
    let diff = d.diff.as_ref()?;
    let bless = format!(
        "if the picture is meant, run taji plugin check {} --bless and commit golden/",
        dir.display()
    );
    let golden = format!("golden/pane.{word}.png");
    Some(if golden_dir.join(format!("pane.{word}.png")).is_file() {
        fail(
            "pane",
            &format!("{word}: {diff}"),
            &format!("compare target/check/pane/{word}.png with {golden}; {bless}"),
        )
    } else {
        fail("pane", &format!("{word} has no {golden}"), &bless)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "plugins/taji-sectors";
    const CMD: &str = "bun run mock/app/check.ts a b c";

    const TOY: &str = r#"
id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.1, <0.2"

[grants]
reads = ["screener"]

[[ui.panes]]
kind = "toy.map"
label = "Map"
reads = ["/get/screener"]
"#;

    fn toy() -> Manifest {
        Manifest::try_parse(TOY).unwrap()
    }

    /// A `PANE` answer of a pane drawn as wanted, `fields` over it.
    fn drew(word: &str, fields: &str) -> String {
        let mut seen = json!({
            "word": word, "shapes": { "rects": 12, "labels": 12 }, "hello": null,
            "error": null, "diff": null, "blessed": false, "viewport": "960x600",
        });
        let fields: serde_json::Map<String, Value> =
            serde_json::from_str(&format!("{{{fields}}}")).unwrap();
        seen.as_object_mut().unwrap().extend(fields);
        format!("PANE {seen}\n")
    }

    fn parsed(golden: &Path, stdout: &str) -> Result<String, String> {
        parse_output(Path::new(DIR), golden, CMD, true, stdout, "")
    }

    #[test]
    fn plugin_check_pane_passes_blesses_and_skips_what_the_harness_says() {
        let none = Path::new("/nonexistent");
        assert_eq!(parsed(none, &drew("map", "")), Ok("PASS pane".into()));
        // A pane with no Chart is held to nothing but its hello and its golden.
        assert_eq!(
            parsed(none, &drew("hello", "\"shapes\":null")),
            Ok("PASS pane".into())
        );
        let blessed = drew("map", "\"blessed\":true") + &drew("hello", "\"blessed\":true");
        assert_eq!(
            parsed(none, &blessed),
            Ok("PASS pane (blessed map, hello)".into())
        );
        assert_eq!(
            parsed(none, "SKIP Chrome did not start: no binary\n"),
            Ok("SKIP pane: Chrome did not start: no binary".into())
        );
        assert_eq!(
            parse_output(Path::new(DIR), none, CMD, false, "", "line 1\nboom\n\n"),
            Err("FAIL pane: the pane harness failed: boom — run it by hand: bun run mock/app/check.ts a b c".into())
        );
        assert_eq!(
            parsed(none, ""),
            Err("FAIL pane: the pane harness produced no result — run it by hand: bun run mock/app/check.ts a b c".into())
        );
    }

    #[test]
    fn plugin_check_pane_fails_a_refused_hello_an_error_and_zero_rects() {
        let none = Path::new("/nonexistent");
        let hello = "\"hello\":\"Toy's bundle and its taji-plugin.toml disagree on panes toy.mpa\"";
        assert_eq!(
            parsed(none, &drew("map", hello)),
            Err("FAIL pane: map: the host refused its frame: Toy's bundle and its taji-plugin.toml disagree on panes toy.mpa — make definePlugin's id, panes and items say what [ui] of taji-plugin.toml says, and pack it again".into())
        );
        assert_eq!(
            parsed(none, &drew("map", "\"error\":\"x is not defined\"")),
            Err("FAIL pane: map: x is not defined — fix what the pane throws or the Chart refuses, then run check again".into())
        );
        assert_eq!(
            parsed(none, &drew("map", "\"shapes\":{\"rects\":0,\"labels\":0}")),
            Err("FAIL pane: map's Chart states \"rects\": 0 — serve rows its shapes function draws: fixtures/<product>.jsonl rows with a positive size column".into())
        );
        // The first pane that misses is the line.
        assert!(
            parsed(none, &(drew("a", "") + &drew("b", hello)))
                .unwrap_err()
                .starts_with("FAIL pane: b: the host refused")
        );
    }

    #[test]
    fn plugin_check_pane_fails_a_golden_that_is_missing_or_differs() {
        let held = tempfile::tempdir().unwrap();
        let diff = "\"diff\":\"100 of 1000 pixels differ (10.00%), over 0.5%\"";
        assert_eq!(
            parsed(held.path(), &drew("map", "\"diff\":\"no golden/pane.map.png; run with --bless and commit it\"")),
            Err("FAIL pane: map has no golden/pane.map.png — if the picture is meant, run taji plugin check plugins/taji-sectors --bless and commit golden/".into())
        );
        std::fs::write(held.path().join("pane.map.png"), b"").unwrap();
        assert_eq!(
            parsed(held.path(), &drew("map", diff)),
            Err("FAIL pane: map: 100 of 1000 pixels differ (10.00%), over 0.5% — compare target/check/pane/map.png with golden/pane.map.png; if the picture is meant, run taji plugin check plugins/taji-sectors --bless and commit golden/".into())
        );
    }

    #[test]
    fn plugin_check_pane_writes_the_newest_batch_of_a_granted_fixture_and_names_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let m = toy();
        let missing = rows(dir.path(), &m, None).unwrap_err();
        assert!(
            missing.starts_with("FAIL pane: fixtures/screener.jsonl: ")
                && missing.contains("write fixtures/screener.jsonl: line 1"),
            "{missing}"
        );
        std::fs::create_dir(dir.path().join("fixtures")).unwrap();
        std::fs::write(
            dir.path().join("fixtures/screener.jsonl"),
            concat!(
                "{\"item\": \"equity:SPY\"}\n",
                "{\"knowable_utc\": 1, \"rows\": [{\"symbol\": \"OLD\"}]}\n",
                "{\"knowable_utc\": 2, \"rows\": [{\"symbol\": \"A\", \"change_pct\": 1.5}, {\"symbol\": \"B\", \"change_pct\": null}]}\n",
            ),
        )
        .unwrap();
        let held = rows(dir.path(), &m, None).unwrap();
        assert_eq!(
            input(&m, &held, Path::new("/p/ui")),
            json!({
                "plugin": {
                    "id": "toy", "version": "0.1.0", "name": "Toy",
                    "panes": [{ "kind": "toy.map", "label": "Map", "reads": ["/get/screener"] }],
                    "reads": ["screener"], "products": [],
                },
                "rows": { "screener": [
                    { "symbol": "A", "change_pct": 1.5 },
                    { "symbol": "B", "change_pct": null },
                ] },
                "packed": "/p/ui",
            })
        );
        std::fs::write(
            dir.path().join("fixtures/screener.jsonl"),
            "{\"item\": \"x\"}\n",
        )
        .unwrap();
        assert!(
            rows(dir.path(), &m, None)
                .unwrap_err()
                .starts_with("FAIL pane: fixtures/screener.jsonl line 1: item `x` is not")
        );
    }

    #[test]
    fn plugin_check_pane_is_no_step_of_a_plugin_with_no_panes() {
        let m = Manifest::try_parse(
            "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n[process]\nrun = [\"toy\"]\n",
        )
        .unwrap();
        assert_eq!(step(Path::new("."), &m, None, false), None);
    }

    #[test]
    fn plugin_check_manifest_takes_no_process_with_panes_alone() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| std::fs::write(dir.path().join("taji-plugin.toml"), text).unwrap();
        write(TOY);
        assert!(super::super::manifest(dir.path()).is_ok());
        write("id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n");
        assert_eq!(
            super::super::manifest(dir.path()).unwrap_err(),
            "FAIL manifest: taji-plugin.toml has no [process] table and no [[ui.panes]] — add [process] run = [\"<its binary>\"], or [[ui.panes]] for a window-only plugin"
        );
    }
}
