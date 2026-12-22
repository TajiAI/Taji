//! `packages/wire/wire.ts` off the OpenAPI document: `components.schemas` as
//! TypeScript, and each path's `GET` 200 JSON answer, which `@taji/plugin`'s
//! `ReadAnswer` types a read by. Each schema means what openapi-typescript
//! 7.13.0 rendered it as (defaults: a property with a `default` is required,
//! no `additionalProperties` adds no index signature), down to its quirks: an
//! `anyOf` beside `properties` is a union with them, a `oneOf` an intersection.
//! After them, `consts`: the kernel's constants a client reads (the layer instance cap).

use serde_json::{Map, Value};

/// The whole `wire.ts`.
pub(super) fn render(document: &Value) -> String {
    let mut out = String::from(
        "// Generated from schema/wire.json by `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored`: never edit by hand.\n\nexport interface paths {\n",
    );
    for (path, item) in document["paths"].as_object().expect("paths") {
        let answer = item.pointer("/get/responses/200/content/application~1json/schema");
        let body = answer.map_or("{}".to_string(), |schema| {
            format!(
                "{{ get: {{ responses: {{ 200: {{ content: {{ \"application/json\": {} }} }} }} }} }}",
                ty(schema, 1)
            )
        });
        out += &format!("    {}: {body};\n", key(path));
    }
    out += "}\n\nexport interface components {\n    schemas: {\n";
    let schemas = document["components"]["schemas"]
        .as_object()
        .expect("schemas");
    for (name, schema) in schemas {
        out += &doc(schema, 2);
        out += &format!("        {}: {};\n", key(name), ty(schema, 2));
    }
    out += "    };\n}\n";
    out + &format!(
        "\n/** Kernel constants a client reads rather than restates. */\nexport const consts = {{\n    /** The instances a layer may draw. */\n    maxLayerInstances: {},\n}} as const;\n",
        crate::path_bands::MAX_LAYER_INSTANCES
    )
}

fn ty(schema: &Value, depth: usize) -> String {
    let Some(o) = schema.as_object() else {
        return if schema == &Value::Bool(true) {
            "unknown"
        } else {
            "never"
        }
        .to_string();
    };
    if let Some(r) = o.get("$ref") {
        // A tagged variant states its tag beside its type's reference.
        return intersection(object(o, depth).into_iter().chain([reference(r)]).collect());
    }
    if let Some(c) = o.get("const").filter(|c| !c.is_null()) {
        return literal(c);
    }
    let typed = |t: &str| o.get("type").is_some_and(|ty| types(ty).contains(&t));
    if let Some(values) = o.get("enum").and_then(Value::as_array)
        && o.get("type") != Some(&Value::from("object"))
        && !o.contains_key("properties")
        && !o.contains_key("additionalProperties")
    {
        let mut members: Vec<String> = values.iter().map(literal).collect();
        if typed("null") || nullable(o) {
            members.push("null".into());
        }
        return union(members);
    }
    let mut out = core(o, depth);
    let any: Vec<String> = composed(o, "anyOf", depth);
    if !any.is_empty() {
        out = Some(union(out.into_iter().chain(any).collect()));
    }
    let one = composed(o, "oneOf", depth);
    if !one.is_empty() {
        out = Some(if one.iter().all(|t| primitive(t)) {
            union(out.into_iter().chain(one).collect())
        } else {
            intersection(out.into_iter().chain([union(one)]).collect())
        });
    }
    let out = out.unwrap_or_else(|| {
        if o.contains_key("type") {
            "Record<string, never>"
        } else {
            "unknown"
        }
        .to_string()
    });
    if nullable(o) && out != "unknown" {
        union(vec![out, "null".into()])
    } else {
        out
    }
}

/// The schema's own `type`, before `anyOf` and `oneOf` join it.
fn core(o: &Map<String, Value>, depth: usize) -> Option<String> {
    match o.get("type") {
        Some(Value::String(t)) => match t.as_str() {
            "null" => return Some("null".into()),
            "string" => return Some("string".into()),
            "number" | "integer" => return Some("number".into()),
            "boolean" => return Some("boolean".into()),
            "array" => return Some(array(o, depth)),
            _ => {}
        },
        Some(Value::Array(each)) => {
            let one = o.get("oneOf").and_then(Value::as_array);
            let members = each
                .iter()
                .filter_map(Value::as_str)
                // A primitive a `oneOf` member also types is that member's alone.
                .filter(|t| {
                    !(matches!(*t, "boolean" | "string" | "number" | "integer" | "null")
                        && one.is_some_and(|one| one.iter().any(|m| m["type"] == *t)))
                })
                .map(|t| {
                    if t == "null" {
                        return "null".to_string();
                    }
                    let mut alone = o.clone();
                    alone.insert("type".into(), t.into());
                    alone.remove("oneOf");
                    ty(&Value::Object(alone), depth)
                })
                .collect();
            return Some(union(members));
        }
        _ => {}
    }
    object(o, depth)
}

fn array(o: &Map<String, Value>, depth: usize) -> String {
    if let Some(Value::Array(prefix)) = o.get("prefixItems").or(o.get("items")) {
        let items: Vec<String> = prefix.iter().map(|item| ty(item, depth)).collect();
        return format!("[{}]", items.join(", "));
    }
    match o.get("items") {
        Some(items) => format!("{}[]", ty(items, depth)),
        None => "unknown[]".into(),
    }
}

fn object(o: &Map<String, Value>, depth: usize) -> Option<String> {
    let pad = "    ".repeat(depth + 1);
    let required = o.get("required").and_then(Value::as_array);
    let mut members = String::new();
    for (name, property) in o
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let optional = !required.is_some_and(|r| r.iter().any(|k| k == name))
            && property.get("default").is_none();
        members += &doc(property, depth + 1);
        members += &format!(
            "{pad}{}{}: {};\n",
            key(name),
            if optional { "?" } else { "" },
            ty(property, depth + 1)
        );
    }
    let close = "    ".repeat(depth);
    let literal = (!members.is_empty()).then(|| format!("{{\n{members}{close}}}"));
    let index = match o.get("additionalProperties") {
        Some(Value::Bool(true)) => "unknown".to_string(),
        Some(Value::Object(ap)) if ap.is_empty() => "unknown".to_string(),
        Some(ap @ Value::Object(_)) => ty(ap, depth),
        _ => return literal,
    };
    Some(intersection(
        literal
            .into_iter()
            .chain([format!("{{ [key: string]: {index} }}")])
            .collect(),
    ))
}

fn composed(o: &Map<String, Value>, word: &str, depth: usize) -> Vec<String> {
    let members = o.get(word).and_then(Value::as_array).into_iter().flatten();
    members.map(|m| ty(m, depth)).collect()
}

fn types(ty: &Value) -> Vec<&str> {
    match ty {
        Value::String(t) => vec![t.as_str()],
        Value::Array(each) => each.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn nullable(o: &Map<String, Value>) -> bool {
    o.get("nullable") == Some(&Value::Bool(true))
}

/// openapi-typescript's `tsIsPrimitive`: a string literal is not one.
fn primitive(t: &str) -> bool {
    matches!(
        t,
        "boolean" | "never" | "null" | "number" | "string" | "true" | "false"
    ) || t.parse::<f64>().is_ok()
}

fn union(members: Vec<String>) -> String {
    join(members, " | ")
}

fn intersection(members: Vec<String>) -> String {
    join(members, " & ")
}

fn join(mut members: Vec<String>, by: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    members.retain(|m| seen.insert(m.clone()));
    match members.len() {
        0 => "never".into(),
        1 => members.remove(0),
        _ => format!("({})", members.join(by)),
    }
}

fn reference(r: &Value) -> String {
    let name = (r.as_str())
        .and_then(|r| r.strip_prefix("#/components/schemas/"))
        .expect("a $ref into components.schemas");
    format!("components[\"schemas\"][{}]", Value::from(name))
}

fn literal(value: &Value) -> String {
    match value {
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => value.to_string(),
        other => panic!("wire.ts renders no literal {other}"),
    }
}

/// A property name, quoted unless it is an identifier.
fn key(name: &str) -> String {
    let mut chars = name.chars();
    let bare = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if bare {
        name.to_string()
    } else {
        Value::from(name).to_string()
    }
}

fn doc(schema: &Value, depth: usize) -> String {
    let Some(text) = schema
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
    else {
        return String::new();
    };
    if text.is_empty() {
        return String::new();
    }
    let pad = "    ".repeat(depth);
    let text = text.replace("*/", "*\\/");
    if !text.contains('\n') {
        return format!("{pad}/** {text} */\n");
    }
    let lines: String = text
        .lines()
        .map(|l| format!("{pad} * {l}\n").replace(" \n", "\n"))
        .collect();
    format!("{pad}/**\n{lines}{pad} */\n")
}
