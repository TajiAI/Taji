//! The tools each release left, in `tests/fixtures/made`: a folder a version,
//! frozen, and `next/`, the only one edited, which the next version freezes.
//! Every later build opens them all, each kind through the check Taji holds it
//! to.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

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
