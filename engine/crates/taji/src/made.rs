//! The tools each release left, in `tests/fixtures/made`: a folder a version,
//! frozen, and `next/`, the only one edited, which the next version's
//! [`write_this_releases_tools`] freezes. Every later build opens them all,
//! each kind through the check Taji holds it to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const SUMS: &str = "SHA256SUMS";
/// A frozen pane as its own release bundled it, which no later one does again.
const BUNDLE: &str = "pane/.pane/plugin.js";

fn made() -> PathBuf {
    Path::new(crate::CRATE_DIR).join("tests/fixtures/made")
}

/// Each folder of tools by its name, `next` or a version.
pub(crate) fn releases() -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = (std::fs::read_dir(made()).unwrap())
        .map(|entry| entry.unwrap())
        .map(|entry| (entry.file_name().into_string().unwrap(), entry.path()))
        .collect();
    found.sort();
    found
}

/// Each property and each word of `schema` and its `$defs` that `value`, which
/// fits it, puts nothing in.
pub(crate) fn unused(schema: &Value, value: &Value) -> Vec<String> {
    let (mut all, mut used) = (BTreeSet::new(), BTreeSet::new());
    named(schema, "", &mut all);
    for (name, def) in schema["$defs"].as_object().unwrap() {
        named(def, name, &mut all);
    }
    fill(schema, "", value, &schema["$defs"], &mut used);
    all.difference(&used).cloned().collect()
}

/// Each property and word of `schema`, the def `name`, by its place there.
fn named(schema: &Value, name: &str, out: &mut BTreeSet<String>) {
    branches(schema).for_each(|branch| named(branch, name, out));
    out.extend(words(schema).map(|word| format!("{name} {word}")));
    let props = schema["properties"].as_object().into_iter().flatten();
    out.extend(props.map(|(prop, _)| format!("{name}{}.{prop}", tag(schema))));
}

/// The places of [`named`] that `value` puts something in.
fn fill(schema: &Value, name: &str, value: &Value, defs: &Value, out: &mut BTreeSet<String>) {
    if let Some(def) = (schema["$ref"].as_str()).and_then(|at| at.strip_prefix("#/$defs/")) {
        return fill(&defs[def], def, value, defs, out);
    }
    branches(schema).for_each(|branch| fill(branch, name, value, defs, out));
    let same = words(schema).filter(|word| *word == value);
    out.extend(same.map(|word| format!("{name} {word}")));
    for one in value.as_array().into_iter().flatten() {
        fill(&schema["items"], name, one, defs, out);
    }
    let kind = &schema["properties"]["type"]["const"];
    if !kind.is_null() && *kind != value["type"] {
        return;
    }
    for (prop, one) in value.as_object().into_iter().flatten() {
        let Some(inner) = schema["properties"].get(prop) else {
            fill(&schema["additionalProperties"], name, one, defs, out);
            continue;
        };
        if ![json!(null), json!(""), json!([]), json!({})].contains(one) {
            out.insert(format!("{name}{}.{prop}", tag(schema)));
            fill(inner, name, one, defs, out);
        }
    }
}

fn branches(schema: &Value) -> impl Iterator<Item = &Value> {
    let of = |key| schema[key].as_array().into_iter().flatten();
    ["oneOf", "anyOf"].into_iter().flat_map(of)
}

fn words(schema: &Value) -> impl Iterator<Item = &Value> {
    let several = schema["enum"].as_array().into_iter().flatten();
    several.chain(schema.get("const"))
}

/// The `type` a variant is told by.
fn tag(schema: &Value) -> String {
    let kind = &schema["properties"]["type"]["const"];
    kind.as_str()
        .map_or_else(String::new, |of| format!(" {of}"))
}

/// Each file under `dir` by its path there, and its text.
fn files(dir: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, above: &str, into: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap()) {
            let name = format!("{above}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &format!("{name}/"), into);
            } else {
                into.insert(name, std::fs::read_to_string(entry.path()).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, "", &mut found);
    found
}

/// `files` as `shasum -c` reads them.
fn sums(files: &BTreeMap<String, String>) -> String {
    (files.iter())
        .map(|(file, text)| format!("{}  {file}\n", crate::install::sha256(text.as_bytes())))
        .collect()
}

#[test]
fn this_version_left_its_tools() {
    let version = env!("CARGO_PKG_VERSION");
    // 0.6.0 is the first to leave any.
    if version.starts_with("0.5.") {
        return;
    }
    assert!(
        made().join(version).is_dir(),
        "{version} left no tools for later releases to open: run `cargo test -p taji --lib made::write_this_releases_tools -- --ignored` and commit made/{version}"
    );
}

#[test]
fn no_released_tool_was_edited() {
    for (release, dir) in releases() {
        if release == "next" {
            continue;
        }
        let mut found = files(&dir);
        let held = (found.remove(SUMS)).unwrap_or_else(|| panic!("made/{release} has no {SUMS}"));
        let found = sums(&found);
        let (held, found): (BTreeSet<&str>, BTreeSet<&str>) =
            (held.lines().collect(), found.lines().collect());
        let moved: BTreeSet<&str> = (held.symmetric_difference(&found))
            .filter_map(|line| Some(line.split_once("  ")?.1))
            .collect();
        assert!(
            moved.is_empty(),
            "made/{release}: {moved:?} is not as {release} left it: put it back; the kernel must open it as it was"
        );
    }
}

/// A sum is a free word of a read and a case is a file: no schema tells `next/` to hold them.
#[test]
fn the_next_tools_ask_sums_and_keep_expected_answers() {
    let (_, dir) = (releases().into_iter())
        .find(|(release, _)| release == "next")
        .unwrap();
    let text = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
    let mut missing = Vec::new();
    let mut held = |holds: bool, what: &str| {
        if !holds {
            missing.push(what.to_owned());
        }
    };
    let view = text("view.json");
    held(view.contains("\"calc\": \""), "view.json: a sum");
    held(
        view.contains("\"product\": \"calc\""),
        "view.json: get/calc",
    );
    held(
        text("pane/ui/plugin.tsx").contains("useRows(\"calc\""),
        "pane: a sum",
    );
    let answers = crate::expected::load_indicator_file(&dir.join("indicator.expected.json"));
    held(
        answers.is_ok_and(|a| !a.is_empty()),
        "indicator.expected.json",
    );
    for backend in ["python", "typescript"] {
        let answers = crate::expected::load_plugin_dir(&dir.join(backend));
        held(
            answers.is_ok_and(|a| !a.is_empty()),
            &format!("{backend}: an expected answer"),
        );
        let manifest = taji_plugin::Manifest::parse(&text(&format!("{backend}/taji-plugin.toml")));
        held(
            !manifest.products[0].words.is_empty(),
            &format!("{backend}: a word of its own"),
        );
    }
    assert_eq!(missing, Vec::<String>::new(), "add each to made/next/");
}

/// ```text
/// cargo test -p taji --lib made::write_this_releases_tools -- --ignored
/// ```
#[test]
#[ignore = "dev tool: writes tests/fixtures/made/<version>/"]
fn write_this_releases_tools() {
    let to = made().join(env!("CARGO_PKG_VERSION"));
    assert!(!to.exists(), "{} is frozen", to.display());
    let mut tools = files(&made().join("next"));
    let sources: Vec<(String, String)> = (tools.iter())
        .filter_map(|(file, text)| Some((file.strip_prefix("pane/")?, text)))
        .filter(|(file, _)| file.starts_with("ui/"))
        .map(|(file, text)| (file.to_owned(), text.clone()))
        .collect();
    let scratch = tempfile::tempdir().unwrap();
    let log = taji_host::supervise::Log::new(scratch.path().join("log"));
    let runs = taji_host::registry::Runs::new(log.into(), scratch.path().join("run"));
    let gate = taji_host::sandbox::probe(false);
    let done = taji_host::pane::transform(&sources, None, &gate, &runs).unwrap();
    let bundle = (done.bundle).unwrap_or_else(|| panic!("made/next/pane: {:?}", done.errors));
    tools.insert(BUNDLE.to_owned(), bundle.code);
    tools.insert(SUMS.to_owned(), sums(&tools));
    for (file, text) in tools {
        let at = to.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    println!("wrote {}", to.display());
}
