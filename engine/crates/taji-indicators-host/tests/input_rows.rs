//! The Inputs rows derived from what Taji serves: `settings::schema(def)` (`x-order`,
//! `title`, `x-titles`, `x-group`, `x-inline`, `x-tooltip`, `x-active`, `default`, a
//! `format: color` its kind). A row's `active` is the inline id of the checkbox that
//! greys it (served: its `x-active` property's `x-inline`); an object `x-active` is
//! `{"by": the controlling select's id, "in": the titles of the options that enable it}`.
//! An absent `calc` default is "Chart".

use serde_json::{Map, Value, json};
use taji_indicators::defs;
use taji_indicators_host::settings;

/// One Inputs row per `x-order` key of the served schema.
fn inputs(schema: &Value) -> Vec<Value> {
    let order = schema["x-order"].as_array().cloned().unwrap_or_default();
    order
        .iter()
        .filter_map(Value::as_str)
        .map(|key| {
            let p = &schema["properties"][key];
            let source = p["format"] == "source";
            // A source's field words are its `oneOf`'s string branch.
            let words: Vec<&str> = if source {
                &p["oneOf"][0]["enum"]
            } else {
                &p["enum"]
            }
            .as_array()
            .map(|e| e.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
            let titles: Option<Vec<&str>> = p["x-titles"]
                .as_array()
                .map(|t| t.iter().filter_map(Value::as_str).collect());
            let label = |word: &str| -> Value {
                let at = words.iter().position(|w| *w == word);
                match (&titles, at) {
                    (Some(t), Some(i)) => json!(t[i]),
                    _ => json!(word),
                }
            };
            let kind = if source {
                "source"
            } else if p["format"] == "color" {
                "color"
            } else if key == "calc" {
                "timeframe"
            } else if !words.is_empty() {
                "select"
            } else {
                match p["type"].as_str() {
                    Some("boolean") => "checkbox",
                    Some("integer") => "int",
                    Some("number") => "float",
                    other => other.unwrap_or("unknown"),
                }
            };
            let mut row = Map::new();
            row.insert("label".into(), json!(p["title"].as_str().unwrap_or("")));
            row.insert("kind".into(), json!(kind));
            let default = match p["default"].as_str() {
                Some(word) if !words.is_empty() => label(word),
                None if kind == "timeframe" => json!("Chart"),
                _ => p["default"].clone(),
            };
            row.insert("default".into(), default);
            if !words.is_empty() {
                let options: Vec<Value> = words.iter().map(|w| label(w)).collect();
                row.insert("options".into(), json!(options));
            }
            for (from, to) in [
                ("x-group", "group"),
                ("x-inline", "inline"),
                ("x-tooltip", "tooltip"),
            ] {
                if let Some(v) = p.get(from) {
                    row.insert(to.into(), v.clone());
                }
            }
            // The controlling property's inline id, else its key.
            let controller = |by: &str| {
                let at = &schema["properties"][by]["x-inline"];
                if at.is_null() { json!(by) } else { at.clone() }
            };
            match &p["x-active"] {
                Value::String(by) => {
                    row.insert("active".into(), controller(by));
                }
                Value::Object(on) => {
                    for (by, words) in on {
                        let titles: Vec<Value> = words
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(|word| {
                                let options = schema["properties"][by]["enum"].as_array();
                                let at = options.and_then(|o| o.iter().position(|w| w == word));
                                match (at, schema["properties"][by]["x-titles"].as_array()) {
                                    (Some(i), Some(t)) => t[i].clone(),
                                    _ => json!(word),
                                }
                            })
                            .collect();
                        row.insert("active".into(), json!({"by": controller(by), "in": titles}));
                    }
                }
                _ => {}
            }
            Value::Object(row)
        })
        .collect()
}

#[test]
fn an_object_x_active_derives_the_controlling_select_and_its_enabling_titles() {
    let rows = inputs(&settings::schema(defs::by_name("obv").expect("obv")));
    let row = |label: &str| rows.iter().find(|r| r["label"] == label).expect(label);
    assert_eq!(
        row("Length")["active"],
        json!({"by": "ma_type", "in": ["SMA", "SMA + Bollinger Bands", "EMA", "SMMA (RMA)", "WMA", "VWMA"]})
    );
    assert_eq!(
        row("BB StdDev")["active"],
        json!({"by": "ma_type", "in": ["SMA + Bollinger Bands"]})
    );
    assert!(row("Type").get("active").is_none());
}
