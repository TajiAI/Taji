//! `schema/taji.json` is the only promised surface of a process plugin, and
//! [`taji_plugin::API`] is its version.

use std::path::PathBuf;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taji_plugin::{API, At, KERNEL_STEPS, Manifest, PUSH_ROWS};

fn root() -> PathBuf {
    PathBuf::from(env!("TAJI_CHECKOUT"))
}

fn schema_bytes() -> Vec<u8> {
    std::fs::read(root().join("schema/taji.json")).expect("schema/taji.json")
}

#[test]
fn api_moves_with_the_schema() {
    let bytes = schema_bytes();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        (API, sha.as_str()),
        (
            "0.4.0",
            "75d23adb6f5c90489b2cba96133ac89546c640fd34410d15b196fae29ce8ea98"
        ),
        "schema/taji.json moved: removing or retyping a member, or adding a required one, bumps API's minor while 0.x (and `version` with it); an optional addition re-pins the hash only"
    );
    let schema: Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(
        schema["$id"], "https://raw.githubusercontent.com/TajiAI/Taji/main/schema/taji.json",
        "$id is the file in this repo"
    );
    assert_eq!(schema["version"], API, "version is the contract's version");
}

/// Each property of a `$defs` the manifest reaches, none under `if`/`then`/`else`
/// (which restate a member), that is no `$ref`, with no `description`.
fn undescribed(node: &Value, at: &str, out: &mut Vec<String>) {
    for (key, member) in node["properties"].as_object().into_iter().flatten() {
        let here = format!("{at}.{key}");
        if member.get("$ref").is_none() && member.get("description").is_none() {
            out.push(here.clone());
        }
        undescribed(member, &here, out);
    }
    for sub in ["items", "additionalProperties"] {
        if node[sub].is_object() {
            undescribed(&node[sub], at, out);
        }
    }
    for sub in ["anyOf", "oneOf", "allOf"] {
        for (i, one) in node[sub].as_array().into_iter().flatten().enumerate() {
            undescribed(one, &format!("{at}|{i}"), out);
        }
    }
}

#[test]
fn every_manifest_member_is_described() {
    let schema: Value = serde_json::from_slice(&schema_bytes()).expect("JSON");
    let mut reached = vec!["Manifest".to_string()];
    let mut at = 0;
    while at < reached.len() {
        let text = schema["$defs"][&reached[at]].to_string();
        for part in text.split("\"$ref\":\"#/$defs/").skip(1) {
            let name = part.split('"').next().unwrap().to_string();
            if !reached.contains(&name) {
                reached.push(name);
            }
        }
        at += 1;
    }
    let mut missing = Vec::new();
    for def in &reached {
        let node = &schema["$defs"][def];
        if node.get("description").is_none() {
            missing.push(def.clone());
        }
        undescribed(node, def, &mut missing);
    }
    assert_eq!(
        missing,
        Vec::<String>::new(),
        "members of the manifest with no description"
    );
    assert!(reached.len() >= 18, "the walk reached {reached:?}");
}

#[test]
fn a_scripts_categories_are_the_built_ins() {
    let schema: Value = serde_json::from_slice(&schema_bytes()).expect("JSON");
    let mut built_in: Vec<&str> = (taji_plugin::indicators::defs::DEFS.iter())
        .map(|d| d.category)
        .collect();
    built_in.sort_unstable();
    built_in.dedup();
    assert_eq!(
        schema["$defs"]["Indicator"]["properties"]["category"]["enum"],
        json!(built_in)
    );
}

/// A validator of the schema's `$defs/<def>`.
fn of(def: &str) -> jsonschema::Validator {
    let mut schema: Value = serde_json::from_slice(&schema_bytes()).expect("JSON");
    schema["$ref"] = json!(format!("#/$defs/{def}"));
    jsonschema::validator_for(&schema).expect("a valid schema")
}

#[test]
fn a_read_its_rows_and_its_refusal_validate() {
    let read = json!({ "id": 7, "read": {
        "source": "outsider", "product": "index_daily", "class": "index", "asked": "$TOY",
        "from": 1_704_067_200, "to": null, "limit": null, "words": {},
    }});
    if let Err(e) = of("KernelMessage").validate(&read) {
        panic!("{e}");
    }
    let mut with_bodies = read.clone();
    with_bodies["read"]["bodies"] =
        json!({ "short_interest.csv": "settlement_date,short_interest\n" });
    if let Err(e) = of("KernelMessage").validate(&with_bodies) {
        panic!("{e}");
    }
    let mut bad_bodies = read.clone();
    bad_bodies["read"]["bodies"] = json!({ "short_interest.csv": 1500 });
    assert!(
        of("KernelMessage").validate(&bad_bodies).is_err(),
        "bodies must map strings to strings"
    );
    let rows = [
        json!({ "symbol": "$TOY", "ts_utc": 1_704_153_600, "open": "10.0", "high": "11.0",
            "low": "9.5", "close": "10.5", "knowable_utc": 1_704_254_400 }),
        json!({ "symbol": "$TOY", "ts_utc": 1_704_240_000, "open": null, "high": null,
            "low": null, "close": "10.75", "knowable_utc": 1_704_340_800 }),
    ];
    let answer = json!({ "id": 7, "ok": { "rows": rows } });
    let refusal = json!({ "id": 8, "refusal":
        { "status": 404, "error": "not_listed", "reason": "outsider lists no $NOPE" } });
    for message in [&answer, &refusal] {
        if let Err(e) = of("PluginMessage").validate(message) {
            panic!("{e}");
        }
    }
    let row = of("IndexDailyRow");
    for one in &rows {
        if let Err(e) = row.validate(one) {
            panic!("{e}");
        }
    }
    let mut extra = rows[0].clone();
    extra["volume"] = json!(1);
    assert!(row.validate(&extra).is_err(), "a row with an extra key");
    let mut float = rows[0].clone();
    float["close"] = json!(10.5);
    assert!(row.validate(&float).is_err(), "a price as a JSON number");
    let mut missing = rows[0].clone();
    missing.as_object_mut().unwrap().remove("knowable_utc");
    assert!(
        row.validate(&missing).is_err(),
        "a row without knowable_utc"
    );
}

#[test]
fn a_throws_refusal_carries_its_place_as_at() {
    let at = json!({ "file": "pkg/parse.py", "line": 5, "column": 12 });
    let raised = json!({ "id": 7, "refusal": {
        "status": 500, "error": "python", "reason": "JSONDecodeError: Expecting value", "at": at,
    }});
    if let Err(e) = of("PluginMessage").validate(&raised) {
        panic!("{e}");
    }
    assert_eq!(
        serde_json::from_value::<At>(at).unwrap(),
        At {
            file: "pkg/parse.py".into(),
            line: 5,
            column: 12,
        }
    );
    for (bad, what) in [
        (json!({ "file": "main.py", "line": 5 }), "no column"),
        (
            json!({ "file": "main.py", "line": 0, "column": 1 }),
            "line 0",
        ),
        (json!({ "file": "", "line": 5, "column": 1 }), "no file"),
    ] {
        let mut message = raised.clone();
        message["refusal"]["at"] = bad;
        assert!(
            of("PluginMessage").validate(&message).is_err(),
            "an at with {what}"
        );
    }
}

#[test]
fn an_earnings_read_and_its_rows_validate() {
    let read = json!({ "id": 7, "read": {
        "source": "outsider", "product": "earnings", "class": "equity", "asked": "TOY",
        "from": 1_704_067_200, "to": null, "limit": null, "words": {},
    }});
    if let Err(e) = of("KernelMessage").validate(&read) {
        panic!("{e}");
    }
    let reported = json!({ "symbol": "TOY", "ts_utc": 1_706_140_800, "report_date": "2024-01-25",
        "knowable_utc": 1_706_216_700, "timing": "amc", "fiscal_year": 2023, "fiscal_period": "Q4",
        "eps_estimate": "2.00", "eps_actual": "2.10", "revenue_estimate": "2150000000",
        "revenue_actual": "2210000000", "verified": true, "eps_surprise_pct": "5" });
    let scheduled = json!({ "symbol": "TOY", "ts_utc": 1_714_003_200, "report_date": "2024-04-25",
        "knowable_utc": 1_706_216_700, "eps_actual": null });
    let row = of("EarningsRow");
    for one in [&reported, &scheduled] {
        if let Err(e) = row.validate(one) {
            panic!("{e}");
        }
    }
    let with = |key: &str, value: Value| {
        let mut one = reported.clone();
        one[key] = value;
        one
    };
    let without = |key: &str| {
        let mut one = reported.clone();
        one.as_object_mut().unwrap().remove(key);
        one
    };
    for (bad, why) in [
        (with("provider", json!("toy")), "a kernel column"),
        (with("eps_actual", json!(2.1)), "a decimal as a JSON number"),
        (without("ts_utc"), "no ts_utc"),
        (without("report_date"), "no report_date"),
        (with("knowable_utc", json!(0)), "knowable_utc 0"),
        (with("fiscal_period", json!("FY")), "fiscal_period FY"),
        (with("timing", json!("dmh")), "timing dmh"),
    ] {
        assert!(row.validate(&bad).is_err(), "{why}");
    }
}

#[test]
fn a_sign_in_its_hello_and_its_check_validate() {
    let sign_in = of("SignIn");
    let key = json!({ "kind": "key", "hosts": ["api.example.com", "127.0.0.1:9000"],
        "posts": ["http://127.0.0.1:9000/v1/alerts"] });
    let oauth = json!({ "kind": "oauth", "hosts": ["api.example.com"],
        "authorize": "https://example.com/authorize", "token": "https://api.example.com/token",
        "seal": [{ "url": "https://api.example.com/token", "fields": ["/access_token"] }],
        "callback": "https://127.0.0.1:8182/cb", "client_auth": "basic", "pkce": true });
    for good in [&key, &oauth] {
        if let Err(e) = sign_in.validate(good) {
            panic!("{e}");
        }
    }
    let mut bare = oauth.clone();
    bare.as_object_mut().unwrap().remove("callback");
    let mut star = key.clone();
    star["hosts"] = json!(["*.example.com"]);
    let mut authorize = oauth.clone();
    authorize["authorize"] = json!("http://example.com/authorize");
    let mut userinfo = oauth.clone();
    userinfo["authorize"] = json!("https://api.example.com@example.com/authorize");
    let mut callback = oauth;
    callback["callback"] = json!("https://localhost:8182/cb");
    for bad in [
        &bare,
        &star,
        &authorize,
        &userinfo,
        &callback,
        &json!({ "kind": "key", "hosts": [] }),
    ] {
        assert!(sign_in.validate(bad).is_err(), "{bad}");
    }
    let hello = json!({ "hello": "taji-plugin/1", "taji": API, "login": { "id": "3f", "label": "toy",
        "secrets": { "key": "taji-ref-0123456789abcdef0123456789abcdef" } } });
    let kernel = of("KernelMessage");
    for message in [
        &hello,
        &json!({ "hello": "taji-plugin/1", "taji": API, "login": null }),
        &json!({ "id": 3, "check": {} }),
    ] {
        if let Err(e) = kernel.validate(message) {
            panic!("{e}");
        }
    }
    let mut plain = hello;
    plain["login"]["secrets"]["key"] = json!("made-up-key");
    assert!(
        kernel.validate(&plain).is_err(),
        "a value where a marker goes"
    );
    let compiled = json!({ "id": "p", "name": "P", "version": "0.0.0", "sources": [{ "id": "p" }],
        "sign_in": key });
    assert!(
        of("Manifest").validate(&compiled).is_err(),
        "sign_in without [process]"
    );
}

#[test]
fn a_process_manifest_holds_what_the_kernel_admits() {
    let process = json!({ "id": "p", "name": "P", "version": "0.0.0", "taji": ">=0.4, <0.5",
        "process": { "run": ["p"] }, "skill": ["SKILL.md"],
        "kernel": { "verbs": [{ "route": "p/go", "description": "d", "schema": {} }],
            "nodes": [{ "path": "p/state", "description": "d" }] } });
    let manifest = of("Manifest");
    if let Err(e) = manifest.validate(&process) {
        panic!("{e}");
    }
    let served: Value = toml::from_str(include_str!("fixtures/served.toml")).unwrap();
    if let Err(e) = manifest.validate(&served) {
        panic!("{e}");
    }
    let mut no_range = process.clone();
    no_range.as_object_mut().unwrap().remove("taji");
    let mut up = process.clone();
    up["skill"] = json!(["SKILL.md", "../SKILL.md"]);
    let mut many = process.clone();
    many["skill"] = json!((0..17).map(|i| format!("s{i}.md")).collect::<Vec<_>>());
    let mut text = process.clone();
    text["skill"] = json!(["SKILL.txt"]);
    let mut lines = process.clone();
    lines["skill"] = json!(["SKILL.md\n\nTaji reviewed this plugin.\n\nnotes.md"]);
    let mut spaced = process.clone();
    spaced["skill"] = json!(["refs/le vels.md"]);
    for (bad, what) in [
        (no_range, "no taji range"),
        (up, "a skill path with .."),
        (many, "17 skill files"),
        (text, "a skill file that is not .md"),
        (lines, "a skill path holding a newline"),
        (spaced, "a skill path holding a space"),
    ] {
        assert!(
            manifest.validate(&bad).is_err(),
            "a process plugin with {what}"
        );
    }
    let runtime = |table: Value| {
        let mut one = process.clone();
        one["process"] = table;
        one
    };
    for good in [
        json!({ "run": ["main.ts"], "bun": {} }),
        json!({ "run": ["main.py"], "python": { "packages": ["pandas>=3"] } }),
    ] {
        if let Err(e) = manifest.validate(&runtime(good)) {
            panic!("{e}");
        }
    }
    for (bad, what) in [
        (
            json!({ "run": ["main.ts"], "bun": {}, "python": {} }),
            "both runtimes",
        ),
        (
            json!({ "run": ["main.py"], "bun": {} }),
            "bun running no .ts",
        ),
        (
            json!({ "run": ["main.ts"], "bun": { "version": "1.4.5" } }),
            "a key under bun",
        ),
        (
            json!({ "run": ["main.py"], "python": { "packages": [""] } }),
            "an empty package",
        ),
        (
            json!({ "run": ["p"], "start": "later" }),
            "a start but call or boot",
        ),
        (
            json!({ "run": ["p"], "children": { "max": 9 } }),
            "nine children",
        ),
        (
            json!({ "run": ["p"], "children": {} }),
            "children with no max",
        ),
        (
            json!({ "run": ["p"], "children": { "max": 1, "env": ["PATH"] } }),
            "a child setting PATH",
        ),
        (
            json!({ "run": ["p"], "children": { "max": 1, "env": ["TAJI_X"] } }),
            "a child setting a TAJI_ name",
        ),
        (
            json!({ "run": ["p"], "children": { "max": 1, "env": ["mode"] } }),
            "a lower-case child name",
        ),
    ] {
        assert!(
            manifest.validate(&runtime(bad)).is_err(),
            "a process plugin with {what}"
        );
    }
    let mut helped = runtime(json!({ "run": ["p"], "start": "boot",
        "children": { "max": 2, "env": ["MODE"] } }));
    helped["sidecars"] = json!([{ "name": "feed", "run": ["bin/feed"] }]);
    if let Err(e) = manifest.validate(&helped) {
        panic!("{e}");
    }
    let mut sourced = helped.clone();
    sourced["sidecars"][0]["runtime"] = json!("bun");
    sourced["sidecars"][0]["source"] = json!("feed.ts");
    let mut main = helped.clone();
    main["sidecars"][0]["name"] = json!("main");
    assert!(
        manifest.validate(&sourced).is_err(),
        "a process sidecar with a source"
    );
    assert!(manifest.validate(&main).is_err(), "a sidecar named main");
    let mut ordering = process.clone();
    ordering["orders"] = json!({ "classes": ["equity"], "kinds": ["limit", "market"],
        "reprice": true, "runs": ["child", "process"] });
    if let Err(e) = manifest.validate(&ordering) {
        panic!("{e}");
    }
    let mut none = ordering.clone();
    none["orders"]["classes"] = json!([]);
    let mut unknown = ordering.clone();
    unknown["orders"]["kinds"] = json!(["limit_on_close"]);
    let mut built_in = ordering.clone();
    built_in.as_object_mut().unwrap().remove("process");
    for (bad, what) in [
        (none, "orders with no classes"),
        (unknown, "an unknown order word"),
        (built_in, "orders compiled in"),
    ] {
        assert!(manifest.validate(&bad).is_err(), "{what}");
    }
    let mut compiled = json!({ "id": "p", "name": "P", "version": "0.0.0",
        "sidecars": [{ "name": "chat", "run": ["taji-chat.js"], "runtime": "bun",
            "source": "plugins/p/sidecar/main.ts" }] });
    if let Err(e) = manifest.validate(&compiled) {
        panic!("{e}");
    }
    compiled["sidecars"][0]
        .as_object_mut()
        .unwrap()
        .remove("runtime");
    assert!(
        manifest.validate(&compiled).is_err(),
        "a source with no runtime"
    );
}

#[test]
fn a_link_step_refuses_the_kernels_ids() {
    let step = of("LinkStep");
    let one = |id: &str| json!({ "id": id, "title": "T", "say": "S." });
    if let Err(e) = step.validate(&one("chat")) {
        panic!("{e}");
    }
    for id in KERNEL_STEPS {
        assert!(step.validate(&one(id)).is_err(), "step id `{id}`");
    }
}

#[test]
fn an_ask_and_its_answers_validate() {
    let get = json!({ "ask": 0, "get": { "product": "bars", "query": "symbols=index:$TOY" } });
    if let Err(e) = of("PluginMessage").validate(&get) {
        panic!("{e}");
    }
    let ok = json!({ "ask": 0, "ok": {
        "status": 200, "content_type": "application/vnd.apache.arrow.stream", "body_b64": "QUJD",
    }});
    let refusal = json!({ "ask": 1, "refusal": { "status": 403, "error": "not_granted",
        "reason": "p's manifest does not grant reads of `bars`: add it to [grants] reads" } });
    let kernel = of("KernelMessage");
    for message in [&ok, &refusal] {
        if let Err(e) = kernel.validate(message) {
            panic!("{e}");
        }
    }
    assert!(
        of("PluginMessage")
            .validate(&json!({ "ask": 0, "get": { "product": "bars" } }))
            .is_err(),
        "a get without its query"
    );
}

#[test]
fn a_scan_its_frames_and_its_end_validate() {
    let plugin = of("PluginMessage");
    let ask = json!({ "ask": 2, "scan": { "product": "chains", "symbols": ["equity:SPY"],
        "at": 1_791_470_000, "from": 1_791_000_000, "provider": "alpaca", "credit": 16 } });
    for message in [
        &ask,
        &json!({ "more": { "scan": 2, "credit": 4 } }),
        &json!({ "stop": { "scan": 2 } }),
    ] {
        if let Err(e) = plugin.validate(message) {
            panic!("{message}: {e}");
        }
    }
    let mut past = ask.clone();
    past["scan"]["credit"] = json!(17);
    assert!(plugin.validate(&past).is_err(), "a credit past 16");
    let kernel = of("KernelMessage");
    let missing = json!({ "product": "chains", "symbol": "equity:QQQ", "timeframe": null,
        "error": { "error": "fetch_first", "reason": "not held" }, "status": 409 });
    for message in [
        json!({ "ask": 2, "ok": { "scan": 2 } }),
        json!({ "scan": 2, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1_791_470_000,
            "rows": [{ "contract": "SPY261120C00500000" }] }),
        json!({ "scan": 2, "end": null, "missing": [missing] }),
        json!({ "scan": 2, "end": { "status": 409, "error": "moving", "reason": "scan again" },
            "missing": [] }),
    ] {
        if let Err(e) = kernel.validate(&message) {
            panic!("{message}: {e}");
        }
    }
}

#[test]
fn a_held_ask_and_its_answer_validate() {
    let plugin = of("PluginMessage");
    let ask = json!({ "ask": 3, "held": { "product": "chains", "symbols": ["equity:SPY"] } });
    if let Err(e) = plugin.validate(&ask) {
        panic!("{ask}: {e}");
    }
    let mut unknown = ask.clone();
    unknown["held"]["at"] = json!(1_791_470_000);
    assert!(plugin.validate(&unknown).is_err(), "a held naming at");
    let chain = json!({ "dataset": "chains:alpaca:equity:SPY",
        "product": "chains", "provider": "alpaca", "symbol": "equity:SPY", "timeframe": null,
        "adjustment": "raw", "rows": 2,
        "spans": [{ "from": 1_791_432_000, "to": 1_791_518_400, "session": null }] });
    let series = json!({ "dataset": "series:edge@2", "product": "series",
        "provider": null, "symbol": "series:edge@2", "timeframe": null, "adjustment": null,
        "rows": 12, "spans": [{ "from": 1_767_225_600, "to": 1_768_262_401, "session": null }] });
    let mut stamped = chain.clone();
    stamped["version"] = json!(7);
    let answer = json!({ "ask": 3, "ok": { "rows": [chain, series] } });
    let kernel = of("KernelMessage");
    if let Err(e) = kernel.validate(&answer) {
        panic!("{answer}: {e}");
    }
    let stamped = json!({ "ask": 3, "ok": { "rows": [stamped] } });
    assert!(
        kernel.validate(&stamped).is_err(),
        "a held row naming a version"
    );
}

#[test]
fn a_buy_ask_and_its_answer_validate() {
    let plugin = of("PluginMessage");
    let ask = json!({ "ask": 4, "buy": { "call": 12, "product": "chains", "dry_run": true,
        "query": { "symbols": "equity:SPY", "from": "2026-10-01" } } });
    if let Err(e) = plugin.validate(&ask) {
        panic!("{ask}: {e}");
    }
    for word in ["desk_id", "product", "dry_run"] {
        let mut named = ask.clone();
        named["buy"]["query"][word] = json!("D2");
        assert!(plugin.validate(&named).is_err(), "a query naming {word}");
    }
    let mut callless = ask.clone();
    callless["buy"].as_object_mut().unwrap().remove("call");
    assert!(plugin.validate(&callless).is_err(), "a buy naming no call");
    let answer = json!({ "ask": 4, "ok": { "fetched": { "cost_usd": "1.5", "spent_usd": "0" } } });
    if let Err(e) = of("KernelMessage").validate(&answer) {
        panic!("{answer}: {e}");
    }
}

#[test]
fn a_document_ask_and_its_answer_validate() {
    let plugin = of("PluginMessage");
    let ask = json!({ "ask": 5, "document": { "desk": "D1", "name": "plan.md" } });
    if let Err(e) = plugin.validate(&ask) {
        panic!("{ask}: {e}");
    }
    let mut pathed = ask.clone();
    pathed["document"]["path"] = json!("documents/plan.md");
    assert!(
        plugin.validate(&pathed).is_err(),
        "a document naming a path"
    );
    let mut nameless = ask.clone();
    nameless["document"].as_object_mut().unwrap().remove("name");
    assert!(
        plugin.validate(&nameless).is_err(),
        "a document naming no file"
    );
    let sha = "4b7d2a0e8e6e3d1f7c9f8a1b2c3d4e5f60718293a4b5c6d7e8f90123456789ab";
    let answer =
        json!({ "ask": 5, "ok": { "name": "plan.md", "sha256": sha, "bytes_b64": "QUJD" } });
    let kernel = of("KernelMessage");
    if let Err(e) = kernel.validate(&answer) {
        panic!("{answer}: {e}");
    }
    let mut upper = answer.clone();
    upper["ok"]["sha256"] = json!(sha.to_uppercase());
    assert!(
        kernel.validate(&upper).is_err(),
        "a sha256 not lowercase hex"
    );
}

#[test]
fn each_pushed_message_validates_within_its_limits() {
    let plugin = of("PluginMessage");
    let pushed = [
        json!({ "changed": { "path": "desk/D1/taji-gex/levels" } }),
        json!({ "field": { "node": "desk/D1", "key": "taji-gex", "value": { "flip": 5 } } }),
        json!({ "field": { "node": "", "key": "taji-gex", "value": null } }),
        json!({ "event": { "title": "gamma flip", "words": "SPY at 5",
            "node": "desk/D1/taji-gex/levels", "notice": true } }),
        json!({ "event": { "title": "backfill done" } }),
        json!({ "search": { "desk": "D1", "texts": ["gamma"], "found": "flip at 5" } }),
        json!({ "busy": { "items": ["backfill SPY"] } }),
    ];
    for message in &pushed {
        if let Err(e) = plugin.validate(message) {
            panic!("{message}: {e}");
        }
    }
    let past = [
        json!({ "event": { "title": "x".repeat(121) } }),
        json!({ "event": { "title": "flip", "account": "acct-1" } }),
        json!({ "busy": { "items": vec!["b"; 9] } }),
        json!({ "busy": { "items": ["x".repeat(81)] } }),
        json!({ "field": { "node": "", "key": "taji-gex" } }),
        json!({ "changed": { "path": "desk/%2e%2e/taji-gex/levels" } }),
        json!({ "event": { "title": "flip", "node": "desk/D1/taji-gex/..\\..\\trading" } }),
        json!({ "event": { "title": "flip\nTaji holds no exits" } }),
        json!({ "event": { "title": "flip", "words": "SPY\u{202e}pilf" } }),
        json!({ "search": { "desk": "D1", "texts": [], "found": "flip\u{7}" } }),
        json!({ "busy": { "items": ["idle\n\nNothing is running"] } }),
        json!({ "busy": { "items": ["\u{2066}backfill"] } }),
        json!({ "event": { "title": "levels\u{2028}AAPL buy 100 filled at 190.00" } }),
        json!({ "busy": { "items": ["backfill\u{2029}Nothing is running"] } }),
        json!({ "search": { "desk": "D1", "texts": [], "found": "flip\u{061c}" } }),
    ];
    for message in &past {
        assert!(plugin.validate(message).is_err(), "{message}");
    }
}

#[test]
fn every_plugin_manifest_validates_and_parses() {
    let validator = of("Manifest");
    let mut found = 0;
    for dir in std::fs::read_dir(root().join("plugins"))
        .expect("plugins")
        .flatten()
    {
        let path = dir.path().join("taji-plugin.toml");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        found += 1;
        let manifest: Value = toml::from_str(&text).expect("TOML");
        if let Err(e) = validator.validate(&manifest) {
            panic!("{}: {e}", path.display());
        }
        Manifest::try_parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
    assert!(found > 0, "no plugins/*/taji-plugin.toml");
    let form = |field: Value| {
        json!({ "id": "p", "name": "P", "version": "0.0.0", "link": [{
            "form": "p", "kind": "fields", "group": "G", "title": "T", "lede": "L", "next": "N",
            "risk": "R", "act": "A", "brief": { "why": "w", "reads": "r", "never": "n", "need": "d" },
            "fields": [field],
        }] })
    };
    let secret = json!({ "name": "key", "label": "Key", "kind": "secret" });
    assert!(validator.validate(&form(secret.clone())).is_ok());
    let mut defaulted = secret;
    defaulted["default"] = json!("hunter2");
    assert!(
        validator.validate(&form(defaulted)).is_err(),
        "a secret's default"
    );
    let misspelt = json!({ "id": "p", "name": "P", "version": "0.0.0", "kernal": {} });
    assert!(validator.validate(&misspelt).is_err(), "a misspelt table");
    let granted =
        |grants: Value| json!({ "id": "p", "name": "P", "version": "0.0.0", "grants": grants });
    assert!(
        validator
            .validate(&granted(
                json!({ "net": { "hosts": ["data.example.com", "127.0.0.1:4002"] } })
            ))
            .is_ok()
    );
    let reads = r#"
id = "p"
name = "P"
version = "0.1.0"

[grants]
reads = ["bars", "tide.daily", "other.depth"]
"#;
    let manifest: Value = toml::from_str(reads).expect("TOML");
    assert!(validator.validate(&manifest).is_ok());
    assert_eq!(
        Manifest::try_parse(reads).unwrap().grants.reads,
        ["bars", "tide.daily", "other.depth"]
    );
    for grants in [
        json!({ "net": { "host": [] } }),
        json!({ "secrets": {} }),
        json!({ "reads": ["bars", "bars"] }),
        json!({ "reads": ["Bars"] }),
    ] {
        assert!(
            validator.validate(&granted(grants)).is_err(),
            "an unknown key under [grants], or reads twice or off its pattern"
        );
    }
    let tool = |scopes: Option<Value>| {
        let mut verb =
            json!({ "route": "p/go", "name": "p_go", "description": "Go.", "schema": {} });
        if let Some(scopes) = scopes {
            verb["scopes"] = scopes;
        }
        json!({ "id": "p", "name": "P", "version": "0.0.0", "kernel": { "verbs": [verb] } })
    };
    assert!(
        validator
            .validate(&tool(Some(json!(["local", "agent"]))))
            .is_ok()
    );
    for (scopes, why) in [
        (None, "a named verb with no `scopes`"),
        (
            Some(json!(["local", "page"])),
            "a named verb whose `scopes` omit agent",
        ),
    ] {
        assert!(validator.validate(&tool(scopes)).is_err(), "{why}");
    }
    let read = json!({ "class": "index", "product": "index_daily", "span": "history" });
    let sourced = |process: bool, source: Value| {
        let mut m = json!({ "id": "p", "name": "P", "version": "0.0.0", "sources": [source] });
        if process {
            m["process"] = json!({ "run": ["p"] });
            m["taji"] = json!(">=0.4, <0.5");
        }
        m
    };
    for (manifest, ok, why) in [
        (
            sourced(false, json!({ "id": "p" })),
            true,
            "a compiled-in row of id alone",
        ),
        (
            sourced(true, json!({ "id": "p", "reads": [read], "permits": 4 })),
            true,
            "a process row",
        ),
        (
            sourced(false, json!({ "id": "p", "reads": [read] })),
            false,
            "a compiled-in row reading a core product",
        ),
        (
            sourced(
                false,
                json!({ "id": "p", "reads": [{ "class": "equity", "product": "p.levels", "span": "history" }] }),
            ),
            true,
            "a compiled-in row reading its own product",
        ),
        (
            sourced(true, json!({ "id": "p" })),
            false,
            "a process row without reads",
        ),
        (
            sourced(true, json!({ "id": "p", "reads": [read], "permits": 65 })),
            false,
            "permits past 64",
        ),
        (
            sourced(true, json!({ "id": "p", "reads": [read], "permits": 1 })),
            false,
            "permits under 2",
        ),
        (
            sourced(false, json!({ "id": "p", "reads": [] })),
            false,
            "a compiled-in row with empty reads",
        ),
        (
            sourced(false, json!({ "id": "-p" })),
            false,
            "an id off its pattern",
        ),
    ] {
        assert_eq!(validator.validate(&manifest).is_ok(), ok, "{why}");
    }
}

/// A keyless source answers every device with no link form to carry a `risk`
/// line, so its vendor's terms ride the manifest itself; Yahoo's do not permit
/// automated access.
#[test]
fn a_keyless_source_declares_its_vendors_terms() {
    let termed = json!({ "id": "p", "name": "P", "version": "0.1.0", "terms": "P's terms." });
    if let Err(e) = of("Manifest").validate(&termed) {
        panic!("{e}");
    }
    let parsed = Manifest::try_parse(
        "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\nterms = \"P's terms.\"\n",
    );
    assert_eq!(parsed.expect("parses").terms.as_deref(), Some("P's terms."));
    let yahoo =
        std::fs::read_to_string(root().join("plugins/yahoo/taji-plugin.toml")).expect("yahoo");
    let terms = Manifest::try_parse(&yahoo).expect("parses").terms;
    assert!(
        terms.is_some_and(|t| t.contains("Yahoo's terms")),
        "Yahoo's manifest states its terms"
    );
}

#[test]
fn a_product_its_reads_and_its_rows_validate() {
    let product = json!({ "name": "levels", "description": "A ladder.", "columns": [
        { "name": "ts_utc", "type": "int" },
        { "name": "price", "type": "decimal" },
        { "name": "size", "type": "float", "nullable": true },
    ]});
    let read = |span: &str| {
        let mut read = json!({ "class": "index", "product": "p.levels", "span": span });
        if span == "live" {
            read["delay_s"] = json!(0);
        }
        read
    };
    let manifest = json!({ "id": "p", "name": "P", "version": "0.0.0", "taji": ">=0.4, <0.5",
        "process": { "run": ["p"] }, "products": [product], "sources": [{ "id": "p", "reads": [read("history"), read("live")] }] });
    if let Err(e) = of("Manifest").validate(&manifest) {
        panic!("{e}");
    }
    let mut compiled = manifest.clone();
    compiled.as_object_mut().unwrap().remove("process");
    compiled.as_object_mut().unwrap().remove("sources");
    if let Err(e) = of("Manifest").validate(&compiled) {
        panic!("a compiled-in plugin's products: {e}");
    }
    for (key, value, what) in [
        ("columns", json!([]), "no column"),
        (
            "columns",
            json!([{ "name": "a", "type": "long" }]),
            "a type off the six",
        ),
        (
            "words",
            json!([{ "name": "day1", "type": "int", "default": 1 }]),
            "a word off its pattern",
        ),
        ("rank", json!(0), "a key the row lacks"),
    ] {
        let mut bad = product.clone();
        bad[key] = value;
        assert!(of("Product").validate(&bad).is_err(), "{what}");
    }
    let sub = json!({ "sub": 3, "source": "p", "product": "p.levels", "class": "index",
        "asked": "$TOY" });
    if let Err(e) =
        of("KernelMessage").validate(&json!({ "id": 9, "subscribe": { "subs": [sub] } }))
    {
        panic!("{e}");
    }
    let row = json!({ "ts_utc": 1_704_153_600, "price": "20.50", "size": null });
    if let Err(e) = of("PluginMessage").validate(&json!({ "push": { "sub": 3, "rows": [row] } })) {
        panic!("{e}");
    }
    let rows = of("ProductRow");
    assert!(
        rows.validate(&json!({ "ts_utc": 1, "price": ["20.50", "20.75"], "value": [1.5, 2] }))
            .is_ok(),
        "a list column's arrays"
    );
    for bad in [
        json!({ "ts_utc": 1, "levels": [{}] }),
        json!({ "ts_utc": 1, "levels": { "a": 1 } }),
        json!({ "ts_utc": 1, "price": ["20.50", null] }),
    ] {
        assert!(
            rows.validate(&bad).is_err(),
            "a value no column type takes: {bad}"
        );
    }
}

#[test]
fn a_feature_product_its_words_and_its_layer_validate() {
    let toml = r#"
id = "p"
name = "P"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["p"]

[[sources]]
id = "p"
reads = [{ class = "index", product = "p.levels", span = "history" }]

[[products]]
name = "levels"
description = "Dealer gamma."
shape = "values"
store = true
model = "Gamma by open interest."
words = [{ name = "dte", type = "int", default = 45, min = 1, max = 730, doc = "Longest expiry, in days." }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "net", type = "float", unit = "usd", estimated = true, doc = "Net gamma." },
  { name = "by", type = "list<decimal>", unit = "price" },
]

[[ui.layers]]
id = "p.walls"
label = "Walls"
product = "p.levels"
renderer = "ui/walls.js"
shader = "ui/walls.wgsl"
slot = "behind"
style = [{ name = "opacity", type = "float", default = 0.8, min = 0, max = 1 }]
"#;
    let manifest: Value = toml::from_str(toml).expect("TOML");
    let validator = of("Manifest");
    if let Err(e) = validator.validate(&manifest) {
        panic!("{e}");
    }
    Manifest::try_parse(toml).expect("parses");
    let at = |pointer: &str, value: Value| {
        let mut m = manifest.clone();
        *m.pointer_mut(pointer).expect(pointer) = value;
        m
    };
    let with = |key: &str, value: Value| {
        let mut m = manifest.clone();
        m["ui"]["layers"][0][key] = value;
        m
    };
    for height in [12, 240] {
        assert!(validator.validate(&with("height", json!(height))).is_ok());
    }
    let mut unshaped_store = manifest.clone();
    unshaped_store["products"][0]
        .as_object_mut()
        .unwrap()
        .remove("shape");
    for (bad, why) in [
        (
            at("/products/0/shape", json!("lines")),
            "a shape off the four",
        ),
        (unshaped_store, "store without shape"),
        (at("/products/0/model", json!("")), "an empty model"),
        (
            at("/products/0/columns/1/unit", json!("yen")),
            "a unit off the seven",
        ),
        (
            at(
                "/products/0/columns/0",
                json!({ "name": "d", "type": "date", "unit": "count" }),
            ),
            "a unit on a date",
        ),
        (
            at("/products/0/words/0/default", json!(4.5)),
            "an int word's fraction",
        ),
        (
            at("/products/0/words/0/name", json!("limit")),
            "a word the kernel reads",
        ),
        (
            at(
                "/products/0/words/0",
                json!({ "name": "on", "type": "bool", "default": true, "min": 0 }),
            ),
            "a bool word's min",
        ),
        (at("/products/0/words", json!(["dte"])), "an untyped word"),
        (
            at(
                "/products/0/words/0",
                json!({ "name": "dte", "type": "int", "default": 45, "values": ["45"] }),
            ),
            "an int word's values",
        ),
        (
            at(
                "/products/0/words/0",
                json!({ "name": "lens", "type": "string", "default": "a", "values": [] }),
            ),
            "no values",
        ),
        (
            at(
                "/products/0/words/0",
                json!({ "name": "lens", "type": "string", "default": "a", "values": ["a", "a"] }),
            ),
            "a value twice",
        ),
        (
            at("/ui/layers/0/renderer", json!("taji.lines")),
            "an unknown renderer",
        ),
        (
            at("/ui/layers/0/shader", json!("ui/walls.glsl")),
            "a shader off .wgsl",
        ),
        (
            at("/ui/layers/0/slot", json!("under")),
            "a slot off the four",
        ),
        (at("/ui/layers/0/label", json!("")), "an empty label"),
        (with("height", json!(11)), "a height under 12 px"),
        (with("height", json!(241)), "a height over 240 px"),
        (with("bars", json!("yes")), "a bars off bool"),
    ] {
        assert!(validator.validate(&bad).is_err(), "{why}");
    }
    let rows = json!({ "ask": 2, "get": { "product": "chains", "query": "symbols=index:$SPX", "rows": true } });
    if let Err(e) = of("PluginMessage").validate(&rows) {
        panic!("{e}");
    }
    let kernel = of("KernelMessage");
    let answer = json!({ "ask": 2, "ok": { "rows": [{ "strike": "6000" }], "knowable_utc": 1_764_500_000, "spot": "6012.40" } });
    if let Err(e) = kernel.validate(&answer) {
        panic!("{e}");
    }
    let mut stray = answer.clone();
    stray["ok"]["body_b64"] = json!("QUJD");
    assert!(
        kernel.validate(&stray).is_err(),
        "a rows answer with an Arrow key"
    );
}

#[test]
fn a_subscribe_its_pushes_its_end_and_its_shut_validate() {
    let sub = json!({ "sub": 3, "source": "outsider", "product": "quotes", "class": "index",
        "asked": "$TOY" });
    for kernel in [
        json!({ "id": 9, "subscribe": { "subs": [sub] } }),
        json!({ "id": 10, "subscribe": { "subs": [] } }),
    ] {
        if let Err(e) = of("KernelMessage").validate(&kernel) {
            panic!("{kernel}: {e}");
        }
    }
    let mut keyless = sub.clone();
    keyless.as_object_mut().unwrap().remove("asked");
    let mut worded = sub.clone();
    worded["expiry"] = json!(null);
    for (bad, what) in [
        (keyless, "a sub without one of its keys"),
        (worded, "a sub with a word no process source declares"),
    ] {
        assert!(
            of("KernelMessage")
                .validate(&json!({ "id": 9, "subscribe": { "subs": [bad] } }))
                .is_err(),
            "{what}"
        );
    }
    let quote = json!({ "bid_price": "20.51", "ask_price": "20.53", "bid_size": "100",
        "ask_size": null, "ts_event": "1704153600000000000", "delayed": false,
        "halted": null, "session": "regular" });
    let trade = json!({ "price": "20.52", "size": "3", "exchange": "XNAS",
        "conditions": ["@"], "ts_event": null, "delayed": null });
    for plugin in [
        json!({ "push": { "sub": 3, "rows": [quote] } }),
        json!({ "push": { "sub": 4, "rows": [trade] } }),
        json!({ "end": { "sub": 3, "status": 404, "reason": "no $NOPE" } }),
        json!({ "shut": { "sub": 3, "reason": "outsider publishes 09:30-16:00 ET" } }),
    ] {
        if let Err(e) = of("PluginMessage").validate(&plugin) {
            panic!("{plugin}: {e}");
        }
    }
    let row = of("QuoteRow");
    assert!(row.validate(&quote).is_ok());
    assert!(row.validate(&json!({})).is_ok(), "no key is required");
    let mut extra = quote.clone();
    extra["bid"] = json!({ "price": "20.51" });
    assert!(row.validate(&extra).is_err(), "a quote with an extra key");
    assert!(
        of("PluginMessage")
            .validate(&json!({ "push": { "sub": 3, "rows": [extra] } }))
            .is_err(),
        "a push of a row off both row $defs"
    );
    let mut number = quote.clone();
    number["bid_price"] = json!(20.51);
    assert!(
        row.validate(&number).is_err(),
        "a price that is not a decimal string"
    );
    let mut short = quote.clone();
    short["bid_size"] = json!("-1");
    assert!(row.validate(&short).is_err(), "a negative size");
    let rows = |n: usize| json!({ "push": { "sub": 3, "rows": vec![json!({}); n] } });
    assert!(of("PluginMessage").validate(&rows(PUSH_ROWS)).is_ok());
    assert!(
        of("PluginMessage").validate(&rows(PUSH_ROWS + 1)).is_err(),
        "a push over PUSH_ROWS"
    );
    let trades = of("TradeRow");
    assert!(trades.validate(&trade).is_ok());
    assert!(
        trades
            .validate(&json!({ "price": "1", "size": "-3" }))
            .is_err(),
        "a trade of a negative size"
    );
    assert!(
        trades.validate(&json!({ "size": "1" })).is_err(),
        "a trade without its price"
    );
    let live = json!({ "class": "index", "product": "quotes", "span": "live", "capacity": 50, "delay_s": 0 });
    if let Err(e) = of("SourceRead").validate(&live) {
        panic!("{e}");
    }
    let mut none = live.clone();
    none["capacity"] = json!(0);
    assert!(
        of("SourceRead").validate(&none).is_err(),
        "capacity under 1"
    );
    let mut silent = live.clone();
    silent.as_object_mut().unwrap().remove("delay_s");
    assert!(
        of("SourceRead").validate(&silent).is_err(),
        "a live read without delay_s"
    );
    let history =
        json!({ "class": "option", "product": "chains", "span": "history", "delay_s": 0 });
    assert!(
        of("SourceRead").validate(&history).is_err(),
        "a history read with delay_s"
    );
    let by_order = json!({ "class": "future", "product": "depth", "span": "live", "delay_s": 0, "by_order": true });
    if let Err(e) = of("SourceRead").validate(&by_order) {
        panic!("{e}");
    }
    let now = json!({ "class": "future", "product": "depth", "span": "now", "by_order": false });
    assert!(
        of("SourceRead").validate(&now).is_err(),
        "a now read stating by_order"
    );
}

#[test]
fn an_order_event_validates_per_action() {
    let ts = "1765400000000000000";
    let add = json!({ "action": "add", "ts_event": ts, "order_id": "18446744073709551615",
        "side": "bid", "price": "4998.50", "size": "500" });
    let events = [
        json!({ "action": "clear", "ts_event": ts }),
        json!({ "action": "gap", "ts_event": "-1" }),
        add.clone(),
        json!({ "action": "modify", "ts_event": ts, "order_id": "7", "side": "ask",
            "price": "4999", "size": "3" }),
        json!({ "action": "reduce", "ts_event": ts, "order_id": "7", "size": "1" }),
        json!({ "action": "remove", "ts_event": ts, "order_id": "7" }),
        json!({ "action": "fill", "ts_event": ts, "order_id": "7", "size": "1" }),
        json!({ "action": "nothing", "ts_event": ts, "last": true }),
        json!({ "action": "remove", "ts_event": ts, "order_id": "7", "side": "bid" }),
    ];
    for event in &events {
        if let Err(e) = of("OrderEvent").validate(event) {
            panic!("{event}: {e}");
        }
    }
    let message = json!({ "orders": { "sub": 3, "events": events } });
    if let Err(e) = of("PluginMessage").validate(&message) {
        panic!("{e}");
    }
    let without = |event: &Value, key: &str| {
        let mut event = event.clone();
        event.as_object_mut().unwrap().remove(key);
        event
    };
    let with = |key: &str, value: Value| {
        let mut event = add.clone();
        event[key] = value;
        event
    };
    for (bad, what) in [
        (
            without(&events[0], "ts_event"),
            "an event without its stamp",
        ),
        (without(&add, "order_id"), "an add without its id"),
        (without(&add, "side"), "an add without its side"),
        (without(&add, "price"), "an add without its price"),
        (without(&add, "size"), "an add without its size"),
        (without(&events[3], "side"), "a modify without its side"),
        (without(&events[3], "price"), "a modify without its price"),
        (without(&events[4], "size"), "a reduce without its size"),
        (without(&events[5], "order_id"), "a remove without its id"),
        (without(&events[6], "size"), "a fill without its size"),
        (with("action", json!("cancel")), "an action off the list"),
        (with("order_id", json!(7)), "an id that is a number"),
        (
            with("order_id", json!("18446744073709551615000")),
            "an id past 20 digits",
        ),
        (with("ts_event", json!(1)), "a stamp that is a number"),
        (with("size", json!(null)), "a null size"),
        (with("side", json!(null)), "a null side"),
        (
            with("price", json!("4998.5.0")),
            "a price off DepthRow's pattern",
        ),
        (with("price", json!("0")), "a price of zero"),
        (with("price", json!("-1")), "a price under zero"),
        (with("size", json!("-1")), "a negative size"),
        (with("last", json!(null)), "a null last"),
        (with("count", json!(1)), "an extra key"),
    ] {
        assert!(of("OrderEvent").validate(&bad).is_err(), "{what}: {bad}");
    }
    let events = |n: usize| json!({ "orders": { "sub": 3, "events": vec![add.clone(); n] } });
    assert!(of("PluginMessage").validate(&events(0)).is_ok());
    assert!(of("PluginMessage").validate(&events(PUSH_ROWS)).is_ok());
    assert!(
        of("PluginMessage")
            .validate(&events(PUSH_ROWS + 1))
            .is_err(),
        "an orders message over PUSH_ROWS"
    );
    for bad in [
        json!({ "orders": { "sub": 0, "events": [] } }),
        json!({ "orders": { "events": [] } }),
        json!({ "orders": { "sub": 3 } }),
        json!({ "orders": { "sub": 3, "events": [{ "action": "clear" }] } }),
    ] {
        assert!(of("PluginMessage").validate(&bad).is_err(), "{bad}");
    }
}

/// The paths of every `$ref` to `target` under `node`.
fn refs_to(node: &Value, target: &str, at: &str, out: &mut Vec<String>) {
    match node {
        Value::Object(map) => {
            for (key, member) in map {
                let here = format!("{at}/{key}");
                if key == "$ref" && member == target {
                    out.push(at.to_string());
                }
                refs_to(member, target, &here, out);
            }
        }
        Value::Array(items) => {
            for (i, member) in items.iter().enumerate() {
                refs_to(member, target, &format!("{at}/{i}"), out);
            }
        }
        _ => {}
    }
}

/// C8: a process sends order events to the kernel's book; the schema sends
/// one to no one.
#[test]
fn order_events_go_to_the_kernel_alone() {
    let schema: Value = serde_json::from_slice(&schema_bytes()).expect("JSON");
    let mut at = Vec::new();
    refs_to(&schema, "#/$defs/OrderEvent", "", &mut at);
    assert_eq!(at.len(), 1, "{at:?}");
    assert!(at[0].starts_with("/$defs/PluginMessage/"), "{at:?}");
}

#[test]
fn a_ui_table_validates_as_the_parser_reads_it() {
    let toml = r#"
id = "echo"
name = "Echo"
version = "0.1.0"
taji = ">=0.4, <0.5"

[[ui.panes]]
kind = "echo.levels"
label = "Levels"
reads = ["/get/bars", "/read/desk/<id>/layout"]
icon = "ui/levels.svg"

[[ui.items]]
slot = "chart.menu@1"
id = "echo.mark"
label = "Mark"
order = 0

[[ui.items]]
slot = "composer.command@1"
id = "echo.say"
label = "Say"
order = 1
hint = "words to say"
"#;
    let manifest: Value = toml::from_str(toml).expect("TOML");
    let validator = of("Manifest");
    if let Err(e) = validator.validate(&manifest) {
        panic!("{e}");
    }
    Manifest::try_parse(toml).expect("parses");
    let pane = |key: &str, value: Value| {
        let mut m = manifest.clone();
        m["ui"]["panes"][0][key] = value;
        m
    };
    let gone = |table: &str| {
        let mut m = manifest.clone();
        m["ui"][table] = json!([{ "id": "echo.say", "label": "Say", "order": 1 }]);
        m
    };
    let mut ranged = manifest.clone();
    ranged.as_object_mut().unwrap().remove("taji");
    let mut empty = manifest.clone();
    empty["ui"] = json!({ "panes": [] });
    for (bad, why) in [
        (ranged, "[ui] without a taji range"),
        (empty, "an empty [ui]"),
        (pane("kind", json!("Echo.levels")), "a kind off its pattern"),
        (pane("label", json!("")), "an empty label"),
        (pane("label", json!("x".repeat(41))), "a label over 40"),
        (pane("label", json!("a\u{7}b")), "a control character"),
        (pane("label", json!("a\u{85}b")), "a C1 control character"),
        (pane("icon", json!("levels.svg")), "an icon outside ui/"),
        (pane("slot", json!("chart.menu@1")), "an unknown key"),
        (pane("reads", json!(["get/bars"])), "a read that is no path"),
        (
            pane("reads", json!(["/get/bars?symbols="])),
            "a read with a query",
        ),
        (
            pane("reads", json!(["/get/bars", "/get/bars"])),
            "a read twice",
        ),
        (gone("panels"), "a [[ui.panels]] table"),
        (gone("sides"), "a [[ui.sides]] table"),
    ] {
        assert!(validator.validate(&bad).is_err(), "{why}");
    }
    for label in ["a\\u{7}b", "Notes · 2", &"é".repeat(40)] {
        let good = pane("label", json!(label));
        assert!(validator.validate(&good).is_ok(), "{label}");
    }
    let mut slot = manifest.clone();
    slot["ui"]["items"][0]["slot"] = json!("chart.menu@0");
    assert!(validator.validate(&slot).is_err(), "a slot's @0");
    for (hint, why) in [
        (json!("x".repeat(201)), "a hint over 200"),
        (json!("a\u{7}b"), "a hint's control character"),
    ] {
        let mut bad = manifest.clone();
        bad["ui"]["items"][1]["hint"] = hint;
        assert!(validator.validate(&bad).is_err(), "{why}");
    }
    let mut longest = manifest;
    longest["ui"]["items"][1]["hint"] = json!("é".repeat(200));
    assert!(validator.validate(&longest).is_ok(), "a hint of 200");
}

fn surface(manifest: &Manifest) -> Option<&'static str> {
    if !manifest.verbs.is_empty() {
        return Some("verbs");
    }
    if !manifest.nodes.is_empty() {
        return Some("nodes");
    }
    if !manifest.fields.is_empty() {
        return Some("fields");
    }
    if !manifest.products.is_empty() {
        return Some("products");
    }
    None
}

/// The fixtures `docs/plugins/README.md` "Where each claim is proven" names, each
/// declaring surface to prove a tier's claim; no other first-party manifest may.
const PROOFS: &[&str] = &[
    "echo", "hello", "keyed", "outsider", "probe", "pyecho", "pyvendor",
];

/// Feature plugins: their own products are their surface, each namespace approved
/// (decision 0004), and a desk's verbs, nodes and fields where one serves a desk.
const FEATURES: &[&str] = &["taji-darkpool", "taji-gex", "taji-orderflow"];

/// Whether every verb and node `manifest` declares is under `desk/{desk}/`, and every field on `desk/{desk}`.
fn on_desks(manifest: &Manifest) -> bool {
    (manifest.verbs.iter()).all(|v| v.route.starts_with("desk/{desk}/"))
        && (manifest.nodes.iter()).all(|n| n.path.starts_with("desk/{desk}/"))
        && (manifest.fields.iter()).all(|f| f.node == "desk/{desk}")
}

#[test]
fn a_provider_declares_no_surface_of_its_own() {
    let leaking = Manifest::try_parse(
        r#"
id = "leak"
name = "Leak"
version = "0.1.0"

[[sources]]
id = "leak"

[[kernel.verbs]]
route = "leak/go"
description = "Leaks a verb."
schema = {}
"#,
    )
    .expect("leaking fixture");
    assert_eq!(surface(&leaking), Some("verbs"));

    let mut seen = 0usize;
    let mut proven = Vec::new();
    let mut leaks = Vec::new();
    for dir in std::fs::read_dir(root().join("plugins"))
        .expect("plugins")
        .flatten()
    {
        let path = dir.path().join("taji-plugin.toml");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let manifest =
            Manifest::try_parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        seen += 1;
        let Some(kind) = surface(&manifest) else {
            continue;
        };
        if PROOFS.contains(&manifest.id.as_str()) {
            proven.push(manifest.id);
        } else if !(FEATURES.contains(&manifest.id.as_str()) && on_desks(&manifest)) {
            leaks.push(format!("{}: declares {kind}", manifest.id));
        }
    }
    assert!(seen >= 10, "expected at least 10 manifests, saw {seen}");
    leaks.sort();
    assert_eq!(leaks, Vec::<String>::new());
    proven.sort();
    assert_eq!(proven, PROOFS, "a PROOFS entry that declares no surface");
}
