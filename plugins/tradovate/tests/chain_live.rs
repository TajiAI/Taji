//! `contract/getoptionschain` on the demo host, against the vendor:
//! `TRADOVATE_NAME`, `_PASSWORD`, `_CID`, `_SEC` set, then
//! `cargo test -p taji-tradovate --test chain_live -- --ignored --nocapture`.
//! `CHAIN_OUT=<file>` saves the raw answer.

mod common;

use serde_json::{Value, json};
use taji_tradovate::{DEMO_URL, Session};

fn contracts<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if map.contains_key("strikePrice") {
                out.push(value);
            } else {
                map.values().for_each(|v| contracts(v, out));
            }
        }
        Value::Array(items) => items.iter().for_each(|v| contracts(v, out)),
        _ => {}
    }
}

#[tokio::test]
#[ignore = "live: demo host"]
async fn the_demo_chain_of_es_front_month_carries_its_contracts() {
    let Some(login) = common::demo_login() else {
        taji_live::cell("tradovate", "future_option", "chain", "SKIP no_credentials");
        return;
    };
    let session = Session::shared(DEMO_URL, login, None);
    assert!(session.base().contains("demo."), "demo host only");
    let symbol = taji_trading::hub::fake::quarterly(0).local("ES");
    let found = session
        .get(&format!("/contract/find?name={symbol}"))
        .await
        .unwrap();
    let id = found["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("{symbol} has an id"));
    let chain = session
        .post("/contract/getoptionschain", &json!({ "contractId": id }))
        .await
        .unwrap();
    let keys = |v: &Value| v.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>());
    println!("top-level: {:?}", keys(&chain));
    if let Some(path) = std::env::var_os("CHAIN_OUT") {
        std::fs::write(path, chain.to_string()).unwrap();
    }
    let mut all = Vec::new();
    contracts(&chain, &mut all);
    println!("contracts: {}", all.len());
    println!(
        "first: {}",
        all.first().map_or(Value::Null, |c| (*c).clone())
    );
    let whole = |c: &&Value| {
        ["id", "name", "providerTickSize", "strikePrice", "isPut"]
            .iter()
            .all(|k| !c[*k].is_null())
    };
    assert!(
        all.iter().any(whole),
        "no contract carries id, name, providerTickSize, strikePrice, isPut"
    );
    taji_live::cell("tradovate", "future_option", "chain", "PASS");
}
