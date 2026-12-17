//! `taji-trade`: the headless driver over [`taji_trading`]'s command surface.
//!
//! One long-lived process reading whitespace-tokenized lines from stdin, so a
//! `printf ... | taji-trade` pipe is scripting and a terminal is a REPL. The
//! shape is not a convenience: the journal is in-memory, so every process boot
//! folds an EMPTY history — an intent_id minted by one invocation has no local
//! record in the next, and a one-shot-per-action driver could neither cancel
//! nor read back what it just placed.
//!
//! This file consumes ONLY [`taji_trading`]'s plain-`pub` surface, and declares
//! no `pub` item of its own. An example is its own compilation unit, so the
//! arms, the vault seam and the journal are not nameable from here even by
//! accident.
//!
//! No credential is read, prompted for, printed or copied anywhere below. The
//! paper arm resolves its own through `creds.rs` inside `TradingRoot::boot`,
//! from the state dir the operator names.

use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Duration;

use rust_decimal::Decimal;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{Exec, Instrument, OrderKind, OrderSource, Side, Tif};
use taji_trading::{AccountConfig, Arm, HumanOrder, TradingConfig, TradingError, TradingRoot};
use uuid::Uuid;

const USAGE: &str = "usage: taji-trade --config <path.json> --state-dir <path>";

/// The reason a cancel carries when the operator names none.
const DEFAULT_CANCEL_REASON: &str = "taji-trade";

const HELP: &str = "\
place  buy|sell <qty> <symbol> market ref <px>       place, tracked to terminal
place  buy|sell <qty> <symbol> limit <px> ref <px>   place resting, returns at ack
eval   buy|sell <qty> <symbol> market ref <px>       advisory verdict, nothing placed
eval   buy|sell <qty> <symbol> limit <px> ref <px>
cancel <intent_id>|last [reason words...]
positions | orders | order <intent_id> | fills | account | halt
sleep <ms>
help
quit

<symbol> is uppercased; a `fut:` prefix selects a futures contract (fut:MNQZ6).
ref_price_asof is stamped now, at parse time — the driver IS the human composing.
Every order is Tif::Day in the regular session.

Reads are snapshots of an eventually consistent fold: the read model refolds off
the journal append notification on its own task, so a query issued the instant a
command returns may lag it. Re-issue, or put `sleep 300` between a mutation and
a read.";

#[tokio::main]
async fn main() -> ExitCode {
    let Some((config_path, state_dir)) = parse_args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };

    let (config, arm) = match load_config(&config_path, state_dir) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&config.state_dir) {
        eprintln!("error: state dir {}: {e}", config.state_dir.display());
        return ExitCode::from(1);
    }

    let root = match TradingRoot::boot(&config).await {
        Ok(root) => root,
        Err(TradingError::NoStoredCredentials) if matches!(arm, Arm::Venue { .. }) => {
            eprintln!("{}", credential_stop(&config.state_dir));
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let account = config.accounts[0].account.clone();
    println!(
        "booted {account} on {arm:?} (state dir {})",
        config.state_dir.display()
    );
    println!(
        "halt {:?}",
        root.read_model()
            .halt(&stadium::halt::HaltScope::Source("human".into()))
    );

    command_loop(&root, &account).await;

    // A quit is not a cancel-all. The next run's reconcile can adopt whatever is
    // still working at the venue, but the operator should know it is there.
    let open = root.read_model().open_orders(&account);
    if !open.is_empty() {
        println!("warning: live orders remain at the venue: {open:?}");
    }
    ExitCode::SUCCESS
}

// ------------------------------------------------------------------ the argv

/// `--config <path> --state-dir <path>`, both required, nothing else tolerated.
fn parse_args() -> Option<(PathBuf, PathBuf)> {
    let mut config = None;
    let mut state_dir = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--config" => &mut config,
            "--state-dir" => &mut state_dir,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(PathBuf::from(args.next()?));
    }
    Some((config?, state_dir?))
}

fn credential_stop(state_dir: &std::path::Path) -> String {
    let dir = state_dir.display();
    format!(
        "STOP (credentials): the alpaca-paper arm has no credential. The vault under {dir}\n\
         holds no `alpaca` record and {dir}/.env does not exist or does not parse. Run taji's\n\
         Alpaca connect ceremony, or symlink the operator .env into the state dir:\n  \
         ln -s \"<operator state dir>/.env\" \"{dir}/.env\"\n\
         Symlink, never copy. The driver reads no ambient environment and takes no credential \
         flag."
    )
}

// ---------------------------------------------------------------- the config

/// Every key is required and unknown keys are REFUSED by name.
fn load_config(path: &std::path::Path, state_dir: PathBuf) -> Result<(TradingConfig, Arm), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("config file {}: {e}", path.display()))?;
    let mut cfg: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| format!("config is not a JSON object: {e}"))?;

    let account = take_string(&mut cfg, "account")?;
    let arm = match take_string(&mut cfg, "arm")?.as_str() {
        "sim" => Arm::Sim,
        "alpaca-paper" => Arm::Venue {
            venue: taji_alpaca::venue(),
            env: taji_trading::Env::Paper,
        },
        other => {
            return Err(format!(
                "arm {other:?} is not an arm; the accepted values are \"sim\" and \"alpaca-paper\""
            ));
        }
    };
    let reconcile_secs = take_u64(&mut cfg, "reconcile_secs")?;

    deny_rest(&cfg, "config")?;

    let config = TradingConfig {
        carry: None,
        state_dir,
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account,
            arm,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: Duration::from_secs(reconcile_secs),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    };
    Ok((config, arm))
}

type Object = serde_json::Map<String, serde_json::Value>;

fn deny_rest(map: &Object, what: &str) -> Result<(), String> {
    match map.keys().next() {
        Some(key) => Err(format!("{what} has no key {key:?}")),
        None => Ok(()),
    }
}

fn take(map: &mut Object, key: &str) -> Result<serde_json::Value, String> {
    map.remove(key).ok_or_else(|| format!("{key} is required"))
}

fn take_string(map: &mut Object, key: &str) -> Result<String, String> {
    match take(map, key)? {
        serde_json::Value::String(s) => Ok(s),
        _ => Err(format!("{key} must be a JSON string")),
    }
}

fn take_u64(map: &mut Object, key: &str) -> Result<u64, String> {
    take(map, key)?
        .as_u64()
        .ok_or_else(|| format!("{key} must be a non-negative JSON number"))
}

fn decimal(raw: &str, field: &str) -> Result<Decimal, String> {
    Decimal::from_str(raw).map_err(|e| format!("{field} {raw:?} is not a decimal: {e}"))
}

// ----------------------------------------------------------------- the loop

/// What a handled line asks the loop to do next.
enum Flow {
    Continue,
    Quit,
}

/// One line fully handled before the next is read. The per-account actor mailbox
/// serializes below anyway, so a concurrent driver would buy nothing and would
/// make the terminal log unreadable.
async fn command_loop(root: &TradingRoot, account: &str) {
    let mut last: Option<Uuid> = None;
    while let Some(line) = read_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match handle(root, account, &mut last, line).await {
            Ok(Flow::Continue) => {}
            Ok(Flow::Quit) => return,
            // A failed command never kills the session. Printed to stdout so a
            // piped log keeps commands and their answers in order.
            Err(e) => println!("error: {e}"),
        }
    }
}

/// `None` at EOF. On the blocking pool because the tokio build here carries no
/// `io-std` feature, and because a runtime worker must not park on a human.
async fn read_line() -> Option<String> {
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line),
        }
    })
    .await
    .ok()
    .flatten()
}

async fn handle(
    root: &TradingRoot,
    account: &str,
    last: &mut Option<Uuid>,
    line: &str,
) -> Result<Flow, String> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let (verb, rest) = tokens.split_first().expect("a non-blank line has a token");
    match *verb {
        "place" => place(root, account, last, rest).await?,
        "eval" => {
            let order = parse_order(rest)?;
            let intent = human_order(account, order.kind, order.ref_price).compose();
            let verdict = root.evaluate(&intent).await.map_err(|e| e.to_string())?;
            println!("{verdict:?}");
        }
        "cancel" => cancel(root, account, *last, rest).await?,
        "positions" => println!("{:?}", root.read_model().positions(account)),
        "orders" => println!("{:?}", root.read_model().open_orders(account)),
        "order" => {
            let [id] = rest else {
                return Err("order takes one intent_id".into());
            };
            println!("{:?}", root.read_model().order(account, intent_id(id)?));
        }
        "fills" => println!("{:?}", root.read_model().fill_path(account)),
        "account" => println!("{:?}", root.read_model().account(account)),
        "halt" => println!(
            "{:?}",
            root.read_model()
                .halt(&stadium::halt::HaltScope::Source("human".into()))
        ),
        "sleep" => {
            let [ms] = rest else {
                return Err("sleep takes one duration in milliseconds".into());
            };
            let ms: u64 = ms.parse().map_err(|e| format!("sleep {ms:?}: {e}"))?;
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        "help" => println!("{HELP}"),
        "quit" => return Ok(Flow::Quit),
        other => {
            return Err(format!(
                "unknown command {other:?}; `help` lists the grammar"
            ));
        }
    }
    Ok(Flow::Continue)
}

async fn place(
    root: &TradingRoot,
    account: &str,
    last: &mut Option<Uuid>,
    rest: &[&str],
) -> Result<(), String> {
    let order = parse_order(rest)?;
    let intent = human_order(account, order.kind, order.ref_price).compose();
    let id = intent.intent_id();
    // Recorded before the await: `IntentReceived` is journaled before the wire,
    // so `cancel last` must reach the id even when the place comes back an err.
    *last = Some(id);
    let placed = if order.resting {
        root.place_working(intent).await
    } else {
        root.place_market(intent).await
    };
    match placed {
        Ok(placed) => {
            println!("{} {:?}", placed.intent_id, placed.outcome);
            Ok(())
        }
        Err(e) => Err(format!("{id} {e}")),
    }
}

async fn cancel(
    root: &TradingRoot,
    account: &str,
    last: Option<Uuid>,
    rest: &[&str],
) -> Result<(), String> {
    let [target, reason @ ..] = rest else {
        return Err("cancel takes an intent_id or `last`, then an optional reason".into());
    };
    let id = match *target {
        "last" => last.ok_or("no place has run in this session, so `last` names nothing")?,
        raw => intent_id(raw)?,
    };
    let reason = if reason.is_empty() {
        DEFAULT_CANCEL_REASON.to_string()
    } else {
        reason.join(" ")
    };
    let outcome = root
        .cancel_as(&OrderSource::Human, account, id, &reason)
        .await
        .map_err(|e| e.to_string())?;
    println!("{outcome:?}");
    Ok(())
}

// --------------------------------------------------------------- the grammar

/// A parsed order line, minus the id and the source the crate mints itself.
struct Order {
    kind: OrderKind,
    ref_price: Decimal,
    /// A limit rests, so it is placed ack-only; a market is tracked to terminal.
    resting: bool,
}

/// `ref_price_asof` is stamped HERE, at parse time: the driver is the human
/// composing.
fn human_order(account: &str, kind: OrderKind, ref_price: Decimal) -> HumanOrder {
    HumanOrder {
        hedge_ref: None,
        account: account.to_string(),
        kind,
        ref_price,
        ref_price_asof: taji_types::clock::now(),
    }
}

fn parse_order(rest: &[&str]) -> Result<Order, String> {
    let [side, qty, symbol, shape @ ..] = rest else {
        return Err("expected: buy|sell <qty> <symbol> market|limit ... ref <px>".into());
    };
    let side = match *side {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => return Err(format!("side {other:?} is not `buy` or `sell`")),
    };
    let qty = decimal(qty, "qty")?;
    let (exec, ref_price) = parse_exec(shape)?;
    let resting = matches!(exec, Exec::Limit(_));
    let symbol = symbol.to_uppercase();
    let instrument = match symbol.strip_prefix("FUT:") {
        Some(contract) => Instrument::of_symbol(contract)
            .filter(|i| i.class() == taji_brokerage::InstrumentClass::Future)
            .ok_or_else(|| format!("{contract} is no dated future"))?,
        None => Instrument::Equity { symbol },
    };
    let kind = OrderKind::Order {
        instrument,
        side,
        qty,
        entry: Some(exec),
        exits: Vec::new(),
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    Ok(Order {
        kind,
        ref_price,
        resting,
    })
}

fn parse_exec(shape: &[&str]) -> Result<(Exec, Decimal), String> {
    match shape {
        ["market", "ref", px] => Ok((Exec::Market, decimal(px, "ref price")?)),
        ["limit", limit, "ref", px] => Ok((
            Exec::Limit(decimal(limit, "limit price")?),
            decimal(px, "ref price")?,
        )),
        _ => Err("expected: market ref <px>, or limit <px> ref <px>".into()),
    }
}

fn intent_id(raw: &str) -> Result<Uuid, String> {
    Uuid::parse_str(raw).map_err(|e| format!("intent_id {raw:?}: {e}"))
}
