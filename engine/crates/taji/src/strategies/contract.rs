//! The `Strategy*` `$defs` of `schema/taji.json`, made of the types a lane's
//! asks parse into and its answers print from. `wire::fixture` writes and holds them.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use schemars::{Schema, SchemaGenerator};
use serde_json::{Map, Value, json};
use taji_trading::strategy::{BarsLine, CancelOutcome, Facts, ReplaceOutcome, Sight};
use taji_trading::{Held, Placed};

use super::lane::{
    BarsBody, Cancel, Checked, Decide, Empty, FeedAsk, Heard, Hold, Place, Policy, Proposed,
    Released, Reprice, Stamped,
};
use super::lines::Proposal;
use super::park::{Parks, Seated};
use crate::wire::answers::{asked, opened, renamed_refs, settings};

type Shape = fn(&mut SchemaGenerator) -> Schema;

struct Ask {
    kind: &'static str,
    body: Shape,
    ok: Shape,
}

const fn ask(kind: &'static str, body: Shape, ok: Shape) -> Ask {
    Ask { kind, body, ok }
}

fn of<T: schemars::JsonSchema>(g: &mut SchemaGenerator) -> Schema {
    g.subschema_for::<T>()
}

fn feed(_: &mut SchemaGenerator) -> Schema {
    keyed("feed")
}

fn bars(_: &mut SchemaGenerator) -> Schema {
    keyed("bars")
}

/// `{<kind>: n}`: a feed opened, `n` its ask's number.
fn keyed(kind: &str) -> Schema {
    schemars::json_schema!({
        "type": "object",
        "properties": { kind: number() },
        "required": [kind],
    })
}

/// In [`taji_host::ORDER_ASKS`]'s order.
const ASKS: [Ask; 13] = [
    ask("propose", of::<Proposal>, of::<Proposed>),
    ask("check", of::<Proposal>, of::<Checked>),
    ask("hold", of::<Hold>, of::<Held>),
    ask("release", of::<Empty>, of::<Released>),
    ask("decide", of::<Decide>, of::<Stamped>),
    ask("place", of::<Place>, of::<Placed>),
    ask("cancel", of::<Cancel>, of::<CancelOutcome>),
    ask("reprice", of::<Reprice>, of::<ReplaceOutcome>),
    ask("policy", of::<Policy>, of::<()>),
    ask("feed", of::<FeedAsk>, feed),
    ask("facts", of::<Empty>, of::<Facts>),
    ask("sight", of::<Empty>, of::<Sight>),
    ask("bars", of::<BarsBody>, bars),
];

const AT: &str = "#/components/schemas/";

fn number() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}

fn object(members: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": members, "required": required })
}

fn named(name: &str) -> Value {
    json!({ "$ref": format!("{AT}{name}") })
}

/// Stadium's types, whose docs are for who maintains them.
const UNDESCRIBED: [&str; 17] = [
    "Action",
    "AdjustmentBody",
    "CancelOutcome",
    "DiscrepancyPolicy",
    "DiscrepancyRule",
    "Event",
    "EventId",
    "EventKind",
    "HaltScope",
    "HaltTaxonomy",
    "PageSeverity",
    "RejectReason",
    "ReplaceOutcome",
    "SettledLeg",
    "SubmitOutcome",
    "TerminalSource",
    "TerminalState",
];

/// `schema` without its descriptions.
fn undescribed(schema: &mut Schema) {
    schema.remove("description");
    schemars::transform::transform_subschemas(&mut undescribed, schema);
}

/// `name` as its `$defs` key: an order's `Side` apart from a row's `StrategySide`.
fn def(name: &str) -> String {
    match name {
        "Side" => "StrategyOrderSide".to_owned(),
        _ if name.starts_with("Strategy") => name.to_owned(),
        _ => format!("Strategy{name}"),
    }
}

/// `schema` with each `$ref` to a [`def`] and no number `format`, which JSON Schema does not define.
fn contracted(schema: &mut Value) {
    match schema {
        Value::Object(members) => {
            if let Some(Value::String(to)) = members.get_mut("$ref")
                && let Some(name) = to.strip_prefix(AT)
            {
                *to = format!("#/$defs/{}", def(name));
            }
            if members
                .get("format")
                .is_some_and(|f| f.is_string() && f != "uuid")
            {
                members.remove("format");
            }
            members.values_mut().for_each(contracted);
        }
        Value::Array(items) => items.iter_mut().for_each(contracted),
        _ => {}
    }
}

/// `body` taking the row a plugin's lane names.
fn on_a_row(body: &mut Value) {
    body["properties"]["automation"] = json!({
        "description": "On a plugin's lane alone: the row, `<desk>/<name>`.",
        "type": "string",
    });
}

/// Every `Strategy*` def, by name.
pub(crate) static DEFS: LazyLock<Map<String, Value>> = LazyLock::new(defs);

fn defs() -> Map<String, Value> {
    let mut answers = (settings().for_serialize())
        .with_transform(opened)
        .into_generator();
    let mut bodies = settings().into_generator();
    let mut asks: Vec<(&str, Value, Value)> = (ASKS.iter())
        .map(|a| {
            let body = (a.body)(&mut bodies).to_value();
            (a.kind, body, (a.ok)(&mut answers).to_value())
        })
        .collect();
    let park = of::<Parks>(&mut answers).to_value();
    let seated = of::<Seated>(&mut answers).to_value();
    let heard = of::<Heard>(&mut answers).to_value();
    let line = of::<BarsLine>(&mut answers).to_value();

    let mut defs = answers.take_definitions(true);
    let asked = asked(&defs, bodies.take_definitions(true));
    for (_, body, _) in &mut asks {
        renamed_refs(body, &asked.renamed);
    }
    defs.extend(asked.schemas);
    for name in UNDESCRIBED {
        let schema: &mut Schema = (&mut defs[name]).try_into().expect("a schema");
        undescribed(schema);
    }

    let rows: BTreeSet<String> = (asks.iter())
        .filter(|(kind, ..)| !matches!(*kind, "propose" | "check"))
        .map(|(_, body, _)| body)
        .chain([&park, &seated])
        .filter_map(|body| Some(body["$ref"].as_str()?.strip_prefix(AT)?.to_owned()))
        .collect();
    for name in &rows {
        on_a_row(&mut defs[name]);
    }

    let mut refusal = object(
        json!({
            "status": { "type": "integer", "minimum": 400, "maximum": 599 },
            "error": { "type": "string", "pattern": "^[a-z_]+$" },
            "reason": { "type": "string" },
        }),
        &["status", "error", "reason"],
    );
    refusal["description"] = "Why the kernel refused an ask or ended a feed.".into();
    defs.insert("Refusal".into(), refusal);
    let mut hello = object(
        json!({ "hello": { "const": taji_host::ARMED } }),
        &["hello"],
    );
    hello["description"] = "An armed child's first line. A plugin's lane says Hello.".into();
    defs.insert("Hello".into(), hello);
    let mut greeted = object(
        json!({
            "hello": { "const": taji_host::ARMED },
            "taji": { "description": "The kernel's contract version.", "type": "string" },
            "params": { "description": "The row's parameters as armed.", "type": "object" },
            "seated": seated,
        }),
        &["hello", "taji", "params"],
    );
    greeted["description"] =
        "The kernel's answer to a StrategyHello: seated where a trading root is.".into();
    defs.insert("HelloAnswer".into(), greeted);

    let sent: Vec<Value> =
        [named("Hello")]
            .into_iter()
            .chain((asks.iter()).map(|(kind, body, _)| {
                object(json!({ "ask": number(), *kind: body }), &["ask", kind])
            }))
            .collect();
    defs.insert(
        "Message".into(),
        json!({
            "description": "A line a strategy's lane sends: an armed child's hello, or an ask under a number of its own. A plugin's lane sends the asks beside its PluginMessage lines; propose, check, hold and release are its alone. Its answer to park or seated is PluginMessage's {id, ok} or {id, refusal}.",
            "oneOf": sent,
        }),
    );

    let end = |kind: &str| {
        object(
            json!({ kind: number(), "end": named("Refusal") }),
            &[kind, "end"],
        )
    };
    let answered = asks.iter().map(|(kind, _, ok)| {
        let mut answer = object(json!({ "ask": number(), "ok": ok }), &["ask", "ok"]);
        answer["description"] = format!("The answer to {kind}.").into();
        answer
    });
    let lines = [
        named("HelloAnswer"),
        object(json!({ "id": number(), "park": park }), &["id", "park"]),
        object(
            json!({ "id": number(), "seated": seated }),
            &["id", "seated"],
        ),
        object(
            json!({ "ask": number(), "refusal": named("Refusal") }),
            &["ask", "refusal"],
        ),
        json!({
            "description": "A line of an open feed, under its ask's number.",
            "allOf": [object(json!({ "feed": number() }), &["feed"]), heard],
        }),
        line,
        end("feed"),
        end("bars"),
    ];
    defs.insert(
        "KernelMessage".into(),
        json!({
            "description": "A line the kernel sends a strategy's lane: an armed child's hello answer; park or seated, each answered under its id; an ask's answer or refusal; an open feed's or bars' line, or its end. An armed child's lane also hears KernelMessage's ping.",
            "anyOf": Vec::from_iter(answered.chain(lines)),
        }),
    );

    let mut out = Map::new();
    for (name, mut schema) in defs {
        contracted(&mut schema);
        let held = out.insert(def(&name), schema);
        assert!(held.is_none(), "two types are {}", def(&name));
    }
    out
}

#[test]
fn every_ask_of_the_lane_is_described() {
    assert_eq!(ASKS.map(|a| a.kind), taji_host::ORDER_ASKS);
}

/// Asserts `value` holds to `schema`, whose `$ref`s are into [`DEFS`].
fn holds(schema: &Value, value: &Value) {
    let mut root = schema.clone();
    root["$defs"] = Value::Object(DEFS.clone());
    let validator = jsonschema::validator_for(&root).expect("a valid schema");
    if let Err(e) = validator.validate(value) {
        panic!("{value}: {e}");
    }
}

/// Asserts an ask of `kind` with `body` and its answer `ok` hold to the contract.
pub(super) fn answered(kind: &str, body: &Value, ok: &Value) {
    holds(
        &json!({ "$ref": "#/$defs/StrategyMessage" }),
        &json!({ "ask": 1, kind: body }),
    );
    let at = (ASKS.iter().position(|a| a.kind == kind)).expect("an ask of the lane");
    // The answers come first, in the asks' order.
    holds(
        &DEFS["StrategyKernelMessage"]["anyOf"][at],
        &json!({ "ask": 1, "ok": ok }),
    );
}

/// Asserts `line` is one the kernel sends a lane.
pub(super) fn told(line: &Value) {
    holds(&json!({ "$ref": "#/$defs/StrategyKernelMessage" }), line);
}
