//! Each hub row in `src/hub.rs` has one field per column of its product in
//! `schema/wire.json` (`GET /get/{product}`'s `x-taji.products`), of the Rust
//! type that column's Arrow type answers as, `Option` where it is nullable.

use serde_json::Value;

const ROWS: [(&str, &str); 5] = [
    ("bars", "Bar"),
    ("quotes", "Quote"),
    ("trades", "Trade"),
    ("depth", "DepthLevel"),
    ("chains", "Chain"),
];

/// The struct a `List(Struct(…))` column's items are.
const ITEM: &str = "Tick";

/// The Rust type of a column of Arrow type `t`; a struct's fields are checked against [`ITEM`].
fn rust(t: &str, src: &str) -> String {
    match t {
        "Utf8" | "Date32" => "String".into(),
        "Int32" => "i32".into(),
        "Int64" => "i64".into(),
        "Float64" => "f64".into(),
        "Boolean" => "bool".into(),
        _ if t.starts_with("Timestamp(") => "i64".into(),
        _ if t.starts_with("Decimal128(") => "Decimal".into(),
        _ if t.starts_with("List(Struct(") => {
            let inner = &t["List(Struct(".len()..t.len() - 2];
            let mut want: Vec<(String, String)> = inner
                .split(", \"")
                .map(|f| {
                    let (name, ty) = f.trim_start_matches('"').split_once("\": ").unwrap();
                    (name.to_owned(), rust(ty, src))
                })
                .collect();
            let mut have = declared(src, ITEM);
            want.sort();
            have.sort();
            assert_eq!(have, want, "{ITEM} drifted from {t}");
            format!("Vec<{ITEM}>")
        }
        _ if t.starts_with("List(") => format!("Vec<{}>", rust(&t[5..t.len() - 1], src)),
        _ => panic!("no Rust type for {t}"),
    }
}

/// The `pub` fields of `pub struct <name>` in `src`.
fn declared(src: &str, name: &str) -> Vec<(String, String)> {
    let start = src
        .find(&format!("pub struct {name} {{"))
        .unwrap_or_else(|| panic!("src/hub.rs has no struct {name}"));
    src[start..]
        .lines()
        .skip(1)
        .take_while(|l| l.trim() != "}")
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .map(|l| {
            let (field, ty) = l.trim_end_matches(',').split_once(": ").unwrap();
            (field.to_owned(), ty.to_owned())
        })
        .collect()
}

#[test]
fn hub_rows_are_their_wire_columns() {
    let root = env!("TAJI_CHECKOUT");
    let wire: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{root}/schema/wire.json")).unwrap())
            .unwrap();
    let src = std::fs::read_to_string(format!("{root}/packages/taji-rs/src/hub.rs")).unwrap();
    for (product, row) in ROWS {
        let want: Vec<(String, String)> = wire["paths"][format!("/get/{product}")]["get"]["x-taji"]
            ["columns"]
            .as_array()
            .unwrap_or_else(|| panic!("schema/wire.json lists no {product} columns"))
            .iter()
            .map(|c| {
                let ty = rust(c["type"].as_str().unwrap(), &src);
                let ty = if c["nullable"] == true {
                    format!("Option<{ty}>")
                } else {
                    ty
                };
                (c["name"].as_str().unwrap().to_owned(), ty)
            })
            .collect();
        assert_eq!(
            declared(&src, row),
            want,
            "{row} drifted from {product}'s columns"
        );
    }
}
