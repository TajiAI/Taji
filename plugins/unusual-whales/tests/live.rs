//! Unusual Whales' live suite (the contract: `taji-live`'s header), against
//! the user's own token: `cargo test -p taji-unusual-whales --test live --
//! --ignored --test-threads=1 [filter]`. Without `UNUSUAL_WHALES_KEY` a test
//! prints SKIP. Reads only; `check` sends a made-up token and needs none.

use taji_brokerage::egress::{Egress, Grant};
use taji_unusual_whales::{BASE_URL, Client, UwError};
use zeroize::Zeroizing;

/// A client over `key`, admitted toward UW's host as the kernel admits a
/// linked one.
fn over(key: String) -> Client {
    let login = Egress::new().admit(Grant {
        plugin: "unusual-whales",
        record: "unusual-whales",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key))],
        hosts: &["api.unusualwhales.com"],
        reveal: &[],
    });
    Client::new(login, BASE_URL)
}

/// The class each product is read of.
fn class(product: &str) -> &'static str {
    if product == "statistics" {
        "equity"
    } else {
        "option"
    }
}

fn client(product: &str) -> Option<Client> {
    let key = taji_live::env::secret("UNUSUAL_WHALES_KEY");
    if key.is_none() {
        taji_live::cell(
            "unusual-whales",
            class(product),
            product,
            "SKIP no UNUSUAL_WHALES_KEY",
        );
    }
    key.map(over)
}

/// `got`'s value, else its `REFUSED` CELL line and a panic.
fn answered<T>(product: &str, got: Result<T, UwError>) -> T {
    got.unwrap_or_else(|e| {
        let code = match &e {
            UwError::Refused(_) => "refused",
            UwError::PlanRefused(_) => "plan_refused",
            UwError::NoSource(_) => "no_source",
            UwError::RateLimited { .. } => "rate_limited",
            UwError::Unreachable(_) => "unreachable",
            UwError::Decode(_) => "decode",
        };
        taji_live::cell(
            "unusual-whales",
            class(product),
            product,
            &format!("REFUSED {code}"),
        );
        panic!("{product}: {e}")
    })
}

#[tokio::test]
#[ignore = "needs UNUSUAL_WHALES_KEY"]
async fn option_flow() {
    let Some(uw) = client("option_flow") else {
        return;
    };
    let now_ms = taji_plugin::clock::now().as_millisecond();
    let tape = answered(
        "option_flow",
        uw.tape("SPY", now_ms - 86_400_000, now_ms).await,
    );
    assert!(
        tape.rows.iter().all(|r| r["option_chain_id"].is_string()),
        "{:?}",
        tape.rows.first()
    );
    taji_live::cell(
        "unusual-whales",
        class("option_flow"),
        "option_flow",
        "PASS",
    );
}

#[tokio::test]
#[ignore = "needs UNUSUAL_WHALES_KEY"]
async fn chains() {
    let Some(uw) = client("chains") else {
        return;
    };
    let rows = answered("chains", uw.contracts("SPY", None, None).await);
    assert!(
        !rows.is_empty() && rows.iter().all(|r| r["option_symbol"].is_string()),
        "{:?}",
        rows.first()
    );
    taji_live::cell("unusual-whales", class("chains"), "chains", "PASS");
}

#[tokio::test]
#[ignore = "needs UNUSUAL_WHALES_KEY"]
async fn statistics() {
    let Some(uw) = client("statistics") else {
        return;
    };
    let days = answered("statistics", uw.iv_rank("SPY", None).await);
    assert!(
        days.iter().any(|d| d["volatility"].is_string()),
        "{:?}",
        days.first()
    );
    let totals = answered("statistics", uw.options_volume("SPY").await);
    assert!(
        totals
            .iter()
            .any(|d| d["call_open_interest"].is_number() || d["call_open_interest"].is_string()),
        "{:?}",
        totals.first()
    );
    taji_live::cell("unusual-whales", class("statistics"), "statistics", "PASS");
}

/// Which OSI roots UW lists SPX's contracts under: `{"SPX"}` alone, or
/// `{"SPX","SPXW"}`. Prints the set, asserts only that the answer parses.
#[tokio::test]
#[ignore = "needs UNUSUAL_WHALES_KEY"]
async fn spx_option_contracts_name_their_roots() {
    let Some(uw) = client("chains") else {
        return;
    };
    let rows = answered("chains", uw.contracts("SPX", None, None).await);
    let roots: std::collections::BTreeSet<String> = rows
        .iter()
        .filter_map(|r| r["option_symbol"].as_str())
        .map(|s| s.chars().take_while(|c| c.is_ascii_alphabetic()).collect())
        .collect();
    println!("SPX option-contracts roots: {roots:?}");
}

#[tokio::test]
#[ignore = "reaches Unusual Whales, needs no token"]
async fn check() {
    let uw = over("00000000-0000-0000-0000-000000000000".into());
    match uw.check().await {
        Err(UwError::Refused(_)) => {}
        other => panic!("expected Refused, got {other:?}"),
    }
    taji_live::cell("unusual-whales", "option", "check", "PASS");
}
