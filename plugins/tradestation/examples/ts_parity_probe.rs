//! `ts_parity_probe` — the SIM calls the kernel cannot make: TradeStation crypto bars, a raw `/orders` body carrying
//! `ConditionalOrders`, and a bracket placed outside Taji.
//!
//! SIM host only (exit 2 before any request otherwise), and only an account whose id
//! reads as SIM on `/brokerage/accounts`. Account ids print as their last 4; no token,
//! key or full id is printed. Files hold response bodies alone; the `/orders` body has
//! the account id replaced by `<ACCT>`, the crate's fixture convention.
//!
//! The bracket is the entry with its exits in `OSOs` `BRK` on
//! `POST /v3/orderexecution/orders`, the shape `TsEquityBroker` sends and SIM measured
//! (`100000052`); `ordergroups` `BRK` is the held-position exit pair and takes no entry.
//!
//! # Usage
//!
//! ```bash
//! # TRADESTATION_API_KEY, TRADESTATION_API_SECRET, TRADESTATION_REFRESH_TOKEN exported
//! cargo run -p taji-tradestation --example ts_parity_probe -- crypto-bars --out <dir> [--secs 90]
//! cargo run -p taji-tradestation --example ts_parity_probe -- orders --account <last4> --out <file>
//! cargo run -p taji-tradestation --example ts_parity_probe -- bracket --account <last4>
//! cargo run -p taji-tradestation --example ts_parity_probe -- cancel --account <last4> --ids <id,…>
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "../tests/common/mod.rs"]
mod common;

use reqwest::header::AUTHORIZATION;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use taji_tradestation::SIM_API_BASE;
use taji_tradestation::auth::TokenStore;
use taji_tradestation::http::{Env, TsClient};
use taji_tradestation::orders::{ROUTE, is_terminal_status};
use taji_tradestation::ratelimit::RateLimits;

type Err = Box<dyn std::error::Error + Send + Sync>;

enum Cmd {
    CryptoBars { out: PathBuf, secs: u64 },
    Orders { account: String, out: PathBuf },
    Bracket { account: String },
    Cancel { account: String, ids: Vec<String> },
}

fn parse_args() -> Result<Cmd, Err> {
    let mut args = std::env::args().skip(1);
    let sub = args
        .next()
        .ok_or("usage: ts_parity_probe <crypto-bars|orders|bracket|cancel> …")?;
    let (mut out, mut secs, mut account, mut ids) = (None, 90, None, None);
    while let Some(a) = args.next() {
        let mut val = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(val()?)),
            "--secs" => secs = val()?.parse()?,
            "--account" => account = Some(val()?),
            "--ids" => ids = Some(val()?.split(',').map(str::to_string).collect()),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let account = || account.clone().ok_or("--account <last4> is required");
    Ok(match sub.as_str() {
        "crypto-bars" => Cmd::CryptoBars {
            out: out.ok_or("--out <dir> is required")?,
            secs,
        },
        "orders" => Cmd::Orders {
            account: account()?,
            out: out.ok_or("--out <file> is required")?,
        },
        "bracket" => Cmd::Bracket {
            account: account()?,
        },
        "cancel" => Cmd::Cancel {
            account: account()?,
            ids: ids.ok_or("--ids <id,…> is required")?,
        },
        other => return Err(format!("unknown subcommand {other:?}").into()),
    })
}

fn is_sim_base(base: &str) -> bool {
    base == SIM_API_BASE
}

/// SIM hands out `SIM…` account ids; a live account id is digits.
fn is_paper_account(id: &str) -> bool {
    id.starts_with("SIM")
}

fn mask(id: &str) -> String {
    format!("…{}", &id[id.len().saturating_sub(4)..])
}

/// The one account on `listing` (a `/brokerage/accounts` body) ending in `last4`,
/// refused unless it reads as SIM.
fn pick_account(listing: &Value, last4: &str) -> Result<String, String> {
    let ids: Vec<&str> = listing["Accounts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| r["AccountID"].as_str())
                .filter(|id| id.ends_with(last4))
                .collect()
        })
        .unwrap_or_default();
    match ids.as_slice() {
        [id] if is_paper_account(id) => Ok((*id).to_string()),
        [id] => Err(format!(
            "account {} is not a SIM account; refusing",
            mask(id)
        )),
        [] => Err(format!("no account ending {last4}")),
        _ => Err(format!("{} accounts end {last4}", ids.len())),
    }
}

/// One GET, no retry, the body as bytes.
async fn get_raw(tokens: &TokenStore, url: &str) -> Result<(u16, Vec<u8>), Err> {
    let mut tokens = tokens.clone();
    tokens.token().await?;
    let resp = (tokens.login())
        .send(
            reqwest::Client::new()
                .get(url)
                .header(AUTHORIZATION, tokens.bearer()),
        )
        .await?;
    let status = resp.status().as_u16();
    Ok((status, resp.bytes().await?.to_vec()))
}

async fn account_id(client: &TsClient, last4: &str) -> Result<String, Err> {
    let listing = client
        .get_json(&client.v3_url("brokerage/accounts"))
        .await?;
    pick_account(&listing, last4).map_err(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    })
}

/// Status, bar count, first and last `TimeStamp` of a body holding `Bars` or one bar
/// per line.
fn summarise(name: &str, status: u16, body: &[u8]) {
    let text = String::from_utf8_lossy(body);
    let bars: Vec<Value> = match serde_json::from_str::<Value>(&text) {
        Ok(v) => v["Bars"].as_array().cloned().unwrap_or_default(),
        Err(_) => text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v.get("TimeStamp").is_some())
            .collect(),
    };
    let ts = |b: Option<&Value>| {
        b.and_then(|b| b["TimeStamp"].as_str())
            .unwrap_or("-")
            .to_string()
    };
    println!(
        "{name}: {status}, {} bar(s), first {}, last {}",
        bars.len(),
        ts(bars.first()),
        ts(bars.last())
    );
}

async fn crypto_bars(
    client: &TsClient,
    tokens: &TokenStore,
    out: &Path,
    secs: u64,
) -> Result<(), Err> {
    std::fs::create_dir_all(out)?;
    for (name, query) in [
        ("bars_1m", "interval=1&unit=Minute&barsback=30"),
        ("bars_daily", "interval=1&unit=Daily&barsback=20"),
    ] {
        let url = client.v3_url(&format!("marketdata/barcharts/BTCUSD?{query}"));
        let (status, body) = get_raw(tokens, &url).await?;
        std::fs::write(out.join(format!("{name}.json")), &body)?;
        summarise(name, status, &body);
    }
    let url = client.v3_url("marketdata/stream/barcharts/BTCUSD?interval=1&unit=Minute");
    let mut resp = client.get_stream(&url).await?;
    let status = resp.status().as_u16();
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut body = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match tokio::time::timeout(left, resp.chunk()).await {
            Ok(Ok(Some(chunk))) => body.extend_from_slice(&chunk),
            Ok(Ok(None)) | Err(_) => break,
            Ok(Err(e)) => return Err(e.into()),
        }
    }
    std::fs::write(out.join("stream_1m.raw"), &body)?;
    summarise("stream_1m", status, &body);
    Ok(())
}

async fn orders(
    client: &TsClient,
    tokens: &TokenStore,
    last4: &str,
    out: &Path,
) -> Result<(), Err> {
    let id = account_id(client, last4).await?;
    let url = client.v3_url(&format!("brokerage/accounts/{id}/orders"));
    let (status, body) = get_raw(tokens, &url).await?;
    let body = String::from_utf8_lossy(&body).replace(&id, "<ACCT>");
    std::fs::write(out, &body)?;
    println!("orders {}: {status} -> {}", mask(&id), out.display());
    let v: Value = serde_json::from_str(&body)?;
    for o in v["Orders"].as_array().into_iter().flatten() {
        println!(
            "  {} {} ConditionalOrders {} legs {}",
            o["OrderID"].as_str().unwrap_or("-"),
            o["Status"].as_str().unwrap_or("-"),
            o.get("ConditionalOrders").unwrap_or(&Value::Null),
            o["Legs"].as_array().map_or(0, Vec::len)
        );
    }
    Ok(())
}

fn px(last: Decimal, factor: &str) -> String {
    (last * factor.parse::<Decimal>().expect("a decimal factor"))
        .round_dp(2)
        .normalize()
        .to_string()
}

async fn bracket(client: &TsClient, last4: &str) -> Result<(), Err> {
    let id = account_id(client, last4).await?;
    let listing = client
        .get_json(&client.v3_url(&format!("brokerage/accounts/{id}/orders")))
        .await?;
    let working: Vec<&Value> = listing["Orders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| is_terminal_status(o["Status"].as_str().unwrap_or("")) != Some(true))
        .collect();
    if !working.is_empty() {
        println!("{} holds working orders; placing nothing:", mask(&id));
        for o in working {
            println!("  {} {}", o["OrderID"], o["Status"]);
        }
        std::process::exit(2);
    }
    let quote = client
        .get_json(&client.v3_url("marketdata/quotes/F"))
        .await?;
    let last: Decimal = quote["Quotes"][0]["Last"]
        .as_str()
        .ok_or("no Last on F's quote")?
        .parse()?;
    let order = |action: &str, fields: Value| {
        let mut o = json!({"AccountID": id, "Symbol": "F", "Quantity": "1",
            "TradeAction": action, "Route": ROUTE, "TimeInForce": {"Duration": "DAY"}});
        o.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        o
    };
    let mut body = order(
        "BUY",
        json!({"OrderType": "Limit", "LimitPrice": px(last, "0.7")}),
    );
    body["OSOs"] = json!([{"Type": "BRK", "Orders": [
        order("SELL", json!({"OrderType": "Limit", "LimitPrice": px(last, "1.3")})),
        order("SELL", json!({"OrderType": "StopMarket", "StopPrice": px(last, "0.6")})),
    ]}]);
    println!(
        "F last {last}: buy {} target {} stop {} on {}",
        body["LimitPrice"],
        body["OSOs"][0]["Orders"][0]["LimitPrice"],
        body["OSOs"][0]["Orders"][1]["StopPrice"],
        mask(&id)
    );
    let resp = client
        .post_json(&client.v3_url("orderexecution/orders"), &body)
        .await?;
    for o in resp["Orders"].as_array().into_iter().flatten() {
        println!(
            "  {} {}",
            o["OrderID"].as_str().unwrap_or("-"),
            o["Message"].as_str().unwrap_or("")
        );
    }
    for e in resp["Errors"].as_array().into_iter().flatten() {
        println!("  error {e}");
    }
    Ok(())
}

async fn cancel(client: &TsClient, last4: &str, ids: &[String]) -> Result<(), Err> {
    account_id(client, last4).await?;
    for oid in ids {
        let url = client.v3_url(&format!("orderexecution/orders/{oid}"));
        match client.delete_json(&url).await {
            Ok(_) => println!("  {oid} cancel sent"),
            Err(e) => println!("  {oid} {e}"),
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let run = async {
        let cmd = parse_args()?;
        let tokens = TokenStore::new(common::from_env(None)?, reqwest::Client::new());
        let client = TsClient::with_http_and_env(
            "ts-parity-probe",
            Env::Sim,
            reqwest::Client::new(),
            tokens.clone(),
            Arc::new(RateLimits::new()),
        );
        if !is_sim_base(client.base()) {
            eprintln!("refusing a non-SIM host: {}", client.base());
            std::process::exit(2);
        }
        match cmd {
            Cmd::CryptoBars { out, secs } => crypto_bars(&client, &tokens, &out, secs).await,
            Cmd::Orders { account, out } => orders(&client, &tokens, &account, &out).await,
            Cmd::Bracket { account } => bracket(&client, &account).await,
            Cmd::Cancel { account, ids } => cancel(&client, &account, &ids).await,
        }
    };
    match run.await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sim_host_runs() {
        assert!(is_sim_base(SIM_API_BASE));
        assert!(!is_sim_base(taji_tradestation::API_BASE));
    }

    #[test]
    fn only_a_sim_account_is_picked() {
        let listing = json!({"Accounts": [
            {"AccountID": "SIM1234567M"}, {"AccountID": "11234567"}
        ]});
        assert_eq!(pick_account(&listing, "567M"), Ok("SIM1234567M".into()));
        let refused = pick_account(&listing, "4567").unwrap_err();
        assert!(refused.contains("not a SIM account"), "{refused}");
        assert!(!refused.contains("1123"), "the id is masked: {refused}");
        assert!(pick_account(&listing, "0000").is_err());
    }
}
