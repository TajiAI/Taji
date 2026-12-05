//! `build.rs` codegen: [`products`] writes `$OUT_DIR/taji_products.rs` from
//! `taji-plugin.toml`, included by [`crate::products!`].

use std::fmt::Write as _;
use std::path::Path;

use crate::manifest::{ColumnType, Manifest, Word, WordType};

/// Writes `$OUT_DIR/taji_products.rs` from `CARGO_MANIFEST_DIR/taji-plugin.toml`,
/// emitting one row struct (`impl Row`) and one words struct (`impl Words`) per
/// `[[products]]` row.
pub fn products() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .expect("taji_sdk::build::products: CARGO_MANIFEST_DIR is not set");
    let out_dir = std::env::var("OUT_DIR").expect("taji_sdk::build::products: OUT_DIR is not set");
    let manifest_path = Path::new(&manifest_dir).join("taji-plugin.toml");
    println!("cargo:rerun-if-changed=taji-plugin.toml");
    let text = std::fs::read_to_string(&manifest_path).unwrap_or_else(|e| {
        panic!(
            "taji_sdk::build::products: cannot read {}: {e}",
            manifest_path.display()
        )
    });
    let code = generate(&text).unwrap_or_else(|e| panic!("taji_sdk::build::products: {e}"));
    let out_path = Path::new(&out_dir).join("taji_products.rs");
    std::fs::write(&out_path, code).unwrap_or_else(|e| {
        panic!(
            "taji_sdk::build::products: cannot write {}: {e}",
            out_path.display()
        )
    });
}

fn generate(manifest_toml: &str) -> Result<String, String> {
    let manifest = Manifest::parse(manifest_toml)?;
    let mut out = String::new();
    for p in &manifest.products {
        let row_name = pascal(&p.name);
        let words_name = format!("{row_name}Words");

        writeln!(
            out,
            "#[derive(::taji_sdk::__serde::Serialize, ::taji_sdk::__serde::Deserialize, Clone, Debug, PartialEq)]"
        )
        .unwrap();
        writeln!(out, "#[serde(crate = \"::taji_sdk::__serde\")]").unwrap();
        writeln!(out, "pub struct {row_name} {{").unwrap();
        for col in &p.columns {
            writeln!(
                out,
                "    pub {}: {},",
                ident(&col.name),
                col_type(col.r#type, col.nullable)
            )
            .unwrap();
        }
        writeln!(out, "}}").unwrap();
        writeln!(out).unwrap();
        writeln!(out, "impl ::taji_sdk::Row for {row_name} {{").unwrap();
        writeln!(out, "    const NAME: &'static str = {:?};", p.name).unwrap();
        writeln!(out, "    type Words = {words_name};").unwrap();
        writeln!(out, "}}").unwrap();
        writeln!(out).unwrap();

        if p.words.is_empty() {
            writeln!(out, "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]").unwrap();
            writeln!(out, "pub struct {words_name};").unwrap();
            writeln!(out).unwrap();
            writeln!(out, "impl ::taji_sdk::Words for {words_name} {{").unwrap();
            writeln!(
                out,
                "    fn parse(_words: &::taji_sdk::Map<String, ::taji_sdk::Value>) -> Result<Self, ::taji_sdk::Refusal> {{"
            )
            .unwrap();
            writeln!(out, "        Ok(Self)").unwrap();
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}").unwrap();
            writeln!(out).unwrap();
        } else {
            writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
            writeln!(out, "pub struct {words_name} {{").unwrap();
            for w in &p.words {
                writeln!(out, "    pub {}: {},", ident(&w.name), word_type(w.r#type)).unwrap();
            }
            writeln!(out, "}}").unwrap();
            writeln!(out).unwrap();
            writeln!(out, "impl ::taji_sdk::Words for {words_name} {{").unwrap();
            writeln!(
                out,
                "    fn parse(words: &::taji_sdk::Map<String, ::taji_sdk::Value>) -> Result<Self, ::taji_sdk::Refusal> {{"
            )
            .unwrap();
            writeln!(out, "        Ok(Self {{").unwrap();
            for w in &p.words {
                let expr = word_parse_expr(&p.name, w)?;
                writeln!(out, "            {}: {expr},", ident(&w.name)).unwrap();
            }
            writeln!(out, "        }})").unwrap();
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}").unwrap();
            writeln!(out).unwrap();
        }
    }
    Ok(out)
}

fn pascal(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for part in name.split(['_', '-']).filter(|s| !s.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn ident(name: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
        "trait", "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box",
        "do", "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
    ];
    if KEYWORDS.contains(&name) {
        format!("r#{name}")
    } else {
        name.to_owned()
    }
}

fn col_type(ty: ColumnType, nullable: bool) -> String {
    let base = match ty {
        ColumnType::Int => "i64",
        ColumnType::Float => "f64",
        ColumnType::Decimal => "::taji_sdk::Decimal",
        ColumnType::String | ColumnType::Date => "String",
        ColumnType::Bool => "bool",
        ColumnType::ListFloat => "Vec<f64>",
        ColumnType::ListDecimal => "Vec<::taji_sdk::Decimal>",
        ColumnType::ListInt => "Vec<i64>",
    };
    if nullable {
        format!("Option<{base}>")
    } else {
        base.to_owned()
    }
}

fn word_type(ty: WordType) -> &'static str {
    match ty {
        WordType::Int => "i64",
        WordType::Float => "f64",
        WordType::Bool => "bool",
        WordType::String => "String",
    }
}

fn word_parse_expr(product: &str, w: &Word) -> Result<String, String> {
    let name = &w.name;
    match w.r#type {
        WordType::Int => {
            let default = w
                .default
                .as_i64()
                .ok_or_else(|| format!("product {product}: word {name}: default is not an int"))?;
            let min = match &w.min {
                None => "None".to_owned(),
                Some(n) => {
                    let v = n.as_i64().ok_or_else(|| {
                        format!("product {product}: word {name}: min is not an int")
                    })?;
                    format!("Some({v}_i64)")
                }
            };
            let max = match &w.max {
                None => "None".to_owned(),
                Some(n) => {
                    let v = n.as_i64().ok_or_else(|| {
                        format!("product {product}: word {name}: max is not an int")
                    })?;
                    format!("Some({v}_i64)")
                }
            };
            Ok(format!(
                "::taji_sdk::build::words::int(words, {name:?}, {default}_i64, {min}, {max})?"
            ))
        }
        WordType::Float => {
            let default = w
                .default
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("product {product}: word {name}: default is not a float"))?;
            let min = match &w.min {
                None => "None".to_owned(),
                Some(n) => {
                    let v = n.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                        format!("product {product}: word {name}: min is not a float")
                    })?;
                    format!("Some({v:?}_f64)")
                }
            };
            let max = match &w.max {
                None => "None".to_owned(),
                Some(n) => {
                    let v = n.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                        format!("product {product}: word {name}: max is not a float")
                    })?;
                    format!("Some({v:?}_f64)")
                }
            };
            Ok(format!(
                "::taji_sdk::build::words::float(words, {name:?}, {default:?}_f64, {min}, {max})?"
            ))
        }
        WordType::Bool => {
            let default = w
                .default
                .as_bool()
                .ok_or_else(|| format!("product {product}: word {name}: default is not a bool"))?;
            Ok(format!(
                "::taji_sdk::build::words::bool(words, {name:?}, {default})?"
            ))
        }
        WordType::String => {
            let default = w.default.as_str().ok_or_else(|| {
                format!("product {product}: word {name}: default is not a string")
            })?;
            let values = match &w.values {
                None => "None".to_owned(),
                Some(vs) => {
                    let items: Vec<String> = vs.iter().map(|s| format!("{s:?}")).collect();
                    format!("Some(&[{}])", items.join(", "))
                }
            };
            Ok(format!(
                "::taji_sdk::build::words::string(words, {name:?}, {default:?}, {values})?"
            ))
        }
    }
}

/// Runtime parsers called by generated [`crate::Words`] implementations.
#[doc(hidden)]
pub mod words {
    use crate::{Map, Refusal, Value};

    pub fn int(
        words: &Map<String, Value>,
        name: &str,
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
    ) -> Result<i64, Refusal> {
        let Some(v) = words.get(name) else {
            return Ok(default);
        };
        let n = match v {
            Value::String(s) => s.parse::<i64>().ok(),
            Value::Number(n) => n.as_i64(),
            _ => None,
        }
        .ok_or_else(|| Refusal::new(400, "bad_ask", format!("word {name}: {v} is not an int")))?;
        if min.is_some_and(|lo| n < lo) || max.is_some_and(|hi| n > hi) {
            return Err(Refusal::new(
                400,
                "bad_ask",
                range_reason(name, n, min, max),
            ));
        }
        Ok(n)
    }

    pub fn float(
        words: &Map<String, Value>,
        name: &str,
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
    ) -> Result<f64, Refusal> {
        let Some(v) = words.get(name) else {
            return Ok(default);
        };
        let x = match v {
            Value::String(s) => s.parse::<f64>().ok().filter(|x| x.is_finite()),
            Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
            _ => None,
        }
        .ok_or_else(|| Refusal::new(400, "bad_ask", format!("word {name}: {v} is not a float")))?;
        if min.is_some_and(|lo| x < lo) || max.is_some_and(|hi| x > hi) {
            return Err(Refusal::new(
                400,
                "bad_ask",
                range_reason(name, x, min, max),
            ));
        }
        Ok(x)
    }

    pub fn bool(words: &Map<String, Value>, name: &str, default: bool) -> Result<bool, Refusal> {
        let Some(v) = words.get(name) else {
            return Ok(default);
        };
        match v {
            Value::Bool(b) => Ok(*b),
            Value::String(s) if s == "true" => Ok(true),
            Value::String(s) if s == "false" => Ok(false),
            _ => Err(Refusal::new(
                400,
                "bad_ask",
                format!("word {name}: {v} is not a bool"),
            )),
        }
    }

    pub fn string(
        words: &Map<String, Value>,
        name: &str,
        default: &str,
        values: Option<&[&str]>,
    ) -> Result<String, Refusal> {
        let Some(v) = words.get(name) else {
            return Ok(default.to_owned());
        };
        let Some(s) = v.as_str() else {
            return Err(Refusal::new(
                400,
                "bad_ask",
                format!("word {name}: {v} is not a string"),
            ));
        };
        if let Some(allowed) = values
            && !allowed.contains(&s)
        {
            return Err(Refusal::new(
                400,
                "bad_ask",
                format!("word {name}: {s:?} is not one of {}", allowed.join(", ")),
            ));
        }
        Ok(s.to_owned())
    }

    fn range_reason<T: std::fmt::Display>(
        name: &str,
        value: T,
        min: Option<T>,
        max: Option<T>,
    ) -> String {
        match (min, max) {
            (Some(lo), Some(hi)) => format!("word {name}: {value} is outside {lo}..={hi}"),
            (Some(lo), None) => format!("word {name}: {value} is below {lo}"),
            (None, Some(hi)) => format!("word {name}: {value} is above {hi}"),
            (None, None) => unreachable!(),
        }
    }
}
