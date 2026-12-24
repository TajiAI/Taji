//! `pane`: packs `<dir>/ui/plugin.tsx` into `pane/ui` where the check writes
//! ([`super::With`]'s `out`, `<dir>/target/check` by default), writes
//! the manifest's panes and grants and the rows each pane reads to
//! `pane/input.json` there, draws each `[[ui.panes]]` alone
//! through `ui/mock/app/check.ts` in headless Chrome, each shot written to
//! `pane/<word>.png` there. The rows are the first run's
//! stamped rows for the plugin's own products and, for each other product of
//! `[grants] reads`, the newest batch of `fixtures/<product>.jsonl`, as
//! `GET /get/<product>` answers them. The harness answers what it saw of each
//! pane as a `PANE <json>` line, and this file judges it: the host took its
//! frame's hello, no uncaught error and a `Chart` that states at least one rect.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use taji_plugin::Manifest;

use super::draw::{bun, last_line, products_row, source_root, unpacked};
use super::{Played, With, fail};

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
}

#[derive(Debug, Deserialize)]
struct Shapes {
    rects: u64,
    #[serde(default)]
    marks: u64,
}

/// The `pane` step's line, none for a plugin with no `[[ui.panes]]`.
pub(super) fn step(
    dir: &Path,
    m: &Manifest,
    with: &With,
    played: Option<&Played>,
) -> Option<String> {
    if m.ui.as_ref().is_none_or(|ui| ui.panes.is_empty()) {
        return None;
    }
    Some(pane(dir, m, with, played).unwrap_or_else(|line| line))
}

fn pane(dir: &Path, m: &Manifest, with: &With, played: Option<&Played>) -> Result<String, String> {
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

    let (out_dir, shown) = with.out(&canon, "pane");
    let packed = out_dir.join("ui");
    let writable = |why: String| fail("pane", &why, &format!("make {shown} writable"));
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
        return Err(unpacked(
            "pane",
            "ui/plugin.tsx",
            &String::from_utf8_lossy(&output.stderr),
        ));
    }

    let input_path = out_dir.join("input.json");
    let bytes = serde_json::to_vec_pretty(&input(m, &rows, &packed))
        .map_err(|e| fail("pane", &format!("input.json: {e}"), "fix the plugin input"))?;
    std::fs::write(&input_path, bytes)
        .map_err(|e| writable(format!("{}: {e}", input_path.display())))?;

    let argv: Vec<String> = vec![
        "run".into(),
        "mock/app/check.ts".into(),
        input_path.to_string_lossy().into_owned(),
        out_dir.to_string_lossy().into_owned(),
    ];
    let command = format!("bun {}", argv.join(" "));
    let output = crate::block_on(bun("pane", &root.join("ui"), &argv, &command))?;
    parse_output(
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

fn parse_output(command: &str, ok: bool, stdout: &str, stderr: &str) -> Result<String, String> {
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
    if let Some(line) = drew.iter().find_map(judged) {
        return Err(line);
    }
    Ok("PASS pane".into())
}

/// The FAIL line for one drawn pane, if it is held to something it misses.
fn judged(d: &Drew) -> Option<String> {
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
    d.shapes
        .as_ref()
        .filter(|s| s.rects == 0 && s.marks == 0)
        .map(|_| {
            fail(
                "pane",
                &format!("{word}'s Chart states \"rects\": 0"),
                "serve rows its shapes function draws: fixtures/<product>.jsonl rows with a positive size column",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "bun run mock/app/check.ts a b c";

    const TOY: &str = r#"
id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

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
            "error": null, "viewport": "960x600",
        });
        let fields: serde_json::Map<String, Value> =
            serde_json::from_str(&format!("{{{fields}}}")).unwrap();
        seen.as_object_mut().unwrap().extend(fields);
        format!("PANE {seen}\n")
    }

    #[test]
    fn plugin_check_pane_says_what_the_harness_saw() {
        let hello = "\"hello\":\"Toy's bundle and its taji-plugin.toml disagree on panes\"";
        for (case, ok, stdout, stderr, line) in [
            ("as wanted", true, drew("map", ""), "", Ok("PASS pane")),
            (
                "a pane with no Chart, held to nothing but its hello",
                true,
                drew("hello", "\"shapes\":null"),
                "",
                Ok("PASS pane"),
            ),
            (
                "no Chrome",
                true,
                "SKIP Chrome did not start: no binary\n".into(),
                "",
                Ok("SKIP pane: Chrome did not start: no binary"),
            ),
            (
                "a harness that failed",
                false,
                String::new(),
                "line 1\nboom\n\n",
                Err(
                    "FAIL pane: the pane harness failed: boom — run it by hand: bun run mock/app/check.ts a b c",
                ),
            ),
            (
                "a harness that said nothing",
                true,
                String::new(),
                "",
                Err(
                    "FAIL pane: the pane harness produced no result — run it by hand: bun run mock/app/check.ts a b c",
                ),
            ),
            (
                "a refused hello",
                true,
                drew("map", hello),
                "",
                Err(
                    "FAIL pane: map: the host refused its frame: Toy's bundle and its taji-plugin.toml disagree on panes — make definePlugin's id, panes and items say what [ui] of taji-plugin.toml says, and pack it again",
                ),
            ),
            (
                "an uncaught error",
                true,
                drew("map", "\"error\":\"x is not defined\""),
                "",
                Err(
                    "FAIL pane: map: x is not defined — fix what the pane throws or the Chart refuses, then run check again",
                ),
            ),
            (
                "a Chart of no rect",
                true,
                drew("map", "\"shapes\":{\"rects\":0,\"labels\":0}"),
                "",
                Err(
                    "FAIL pane: map's Chart states \"rects\": 0 — serve rows its shapes function draws: fixtures/<product>.jsonl rows with a positive size column",
                ),
            ),
            (
                "the first pane that misses, after one that does not",
                true,
                drew("a", "") + &drew("b", hello),
                "",
                Err(
                    "FAIL pane: b: the host refused its frame: Toy's bundle and its taji-plugin.toml disagree on panes — make definePlugin's id, panes and items say what [ui] of taji-plugin.toml says, and pack it again",
                ),
            ),
        ] {
            assert_eq!(
                parse_output(CMD, ok, &stdout, stderr),
                line.map(String::from).map_err(String::from),
                "{case}"
            );
        }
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

    /// A plugin is a `[process]`, `[[ui.panes]]` or both: the pane step is none
    /// of one with no pane, a manifest with neither fails, and panes alone
    /// compute nothing an expected answer could hold.
    #[test]
    fn plugin_check_needs_no_pane_beside_a_process_nor_a_process_beside_panes() {
        let m = Manifest::try_parse(
            "id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n[process]\nrun = [\"toy\"]\n",
        )
        .unwrap();
        assert_eq!(step(Path::new("."), &m, &With::default(), None), None);

        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| std::fs::write(dir.path().join("taji-plugin.toml"), text).unwrap();
        write(TOY);
        assert!(super::super::manifest(dir.path(), taji_host::Kind::Dev).is_ok());

        let case = dir.path().join("expected/bad");
        std::fs::create_dir_all(&case).unwrap();
        let answer = json!({
            "product": "none",
            "by": "hand",
            "said": "not valid on pane",
            "rows": [{"ts_utc": 1_769_731_200}]
        });
        std::fs::write(case.join("answer.json"), answer.to_string()).unwrap();
        let with = With {
            strict: true,
            upto: super::super::Upto::Read,
            kind: taji_host::Kind::Written { version: 0 },
            ..With::default()
        };
        let said = super::super::report(dir.path(), &with).printed();
        assert!(
            said.iter().any(
                |l| l == "FAIL expected: a pane computes nothing — put the case on its backend"
            ),
            "{said:?}"
        );

        write("id = \"toy\"\nname = \"Toy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n");
        assert_eq!(
            super::super::manifest(dir.path(), taji_host::Kind::Dev).unwrap_err(),
            "FAIL manifest: taji-plugin.toml has no [process] table and no [[ui.panes]] — add [process] run = [\"<its binary>\"], or [[ui.panes]] for a window-only plugin"
        );
    }
}
