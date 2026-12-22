//! The drag-reprice FALLBACK, on `alpaca-paper` only: replace refused ->
//! cancel -> re-place, run by `TradingModel::reprice` itself, TIMED.
//!
//! **USER-RUN.** It rests a REAL 1-share limit on the live paper account, gated
//! like the other drills — the operator credential must already be on disk or
//! the drill stops before it boots.
//!
//! ```text
//! TAJI_STATE_DIR=<dir with .env> RUST_LOG=debug cargo test -p taji-open \
//!   --features paper-drills --test reprice_fallback_drill -- --ignored --nocapture
//! ```
//!
//! # What it answers
//!
//! Off-hours the UI's drag leaves the pill `PENDING` and nothing resting. This
//! rests a 1-share RKLB limit, then asks the model to re-price it under a
//! [`STEP_BUDGET`] timeout with its elapsed time printed, so a stall names
//! itself. It asserts the venue's refusal ends in `Fallback`: the cancel and
//! the re-place both answered.
//!
//! # Nothing this drill lodges can outlive it
//!
//! The drills' three answers, unchanged: a [`Ledger`] written the
//! instant an id exists at the venue, the cells inside a `tokio::spawn` so a
//! panic lands in a `JoinError` rather than unwinding past cleanup, and a
//! teardown that reads only the ledger.
//!
//! There is deliberately **no start sweep**. Other drills sweep their
//! symbols to make their start idempotent; this drill runs on an account that
//! carries a live seat's orders, so it cancels ONLY the ids it lodged
//! itself. An order it did not place is not its business even on its own
//! symbol.
// Venue drills that symlink the state dir's `.env`: Unix only.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use stadium::actor::SubmitOutcome;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{Exec, Instrument, OrderKind, Side, Tif};
use taji_trading::{
    AccountConfig, Actor, Arm, HumanIntent, HumanOrder, RepriceAnswer, TradingConfig, TradingModel,
};
use uuid::Uuid;

mod paper_drill;

/// The paper account the operator's credential reaches, read off `GET
/// /v2/account` once at start: a per-user value, never a constant. It is the
/// row id too, because a stream labelled with a fiction is a forensic trap.
static PAPER_ACCOUNT: OnceLock<String> = OnceLock::new();

fn paper_account() -> &'static str {
    PAPER_ACCOUNT
        .get()
        .expect("the drill reads its account before anything names it")
}

async fn read_paper_account(state_dir: &Path) {
    let pair = taji_secrets::pair::read(
        state_dir,
        taji_alpaca::venue().wire(),
        taji_alpaca::venue::FACTS.env_pair,
        None,
    )
    .expect("the operator's Alpaca paper credential reads");
    let number = taji_alpaca::venue::account_number(
        &taji_trading::accounts::pair_check(
            taji_alpaca::venue(),
            taji_trading::Env::Paper,
            pair.key(),
            pair.secret(),
            &[taji_alpaca::venue::trading_host(taji_trading::Env::Paper).to_owned()],
        ),
        taji_alpaca::venue::trading_url(taji_trading::Env::Paper),
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    )
    .await
    .expect("STOP: GET /v2/account named no account for the operator's credential");
    let _ = PAPER_ACCOUNT.set(number);
}

const PAPER_BASE: &str = "https://paper-api.alpaca.markets";

/// One share, and a limit far below
/// any plausible market so it rests rather than fills — in an off-hours session
/// it queues `accepted`, which is the status the venue refuses a PATCH in.
const SYMBOL: &str = "RKLB";
const QTY: i64 = 1;
const REST_PX: (i64, u32) = (5500, 2);
const MOVE_PX: (i64, u32) = (5510, 2);

/// The per-call ceiling. Every step in the fallback is a bounded operation —
/// the cancel resolve is 16 x 500ms and an ack-only place answers at the
/// journaled `OrderAcked` — so a step that outlives this IS the finding.
const STEP_BUDGET: Duration = Duration::from_secs(120);

/// How long a venue-state poll waits: 30 x 500ms.
const POLL_TRIES: u32 = 30;

#[derive(Default, Debug)]
struct Ledger {
    orders: Vec<String>,
}

impl Ledger {
    fn lodge(shared: &Arc<Mutex<Ledger>>, order_id: impl Into<String>) {
        let id = order_id.into();
        let mut g = shared.lock().expect("the ledger mutex is never poisoned");
        if !g.orders.contains(&id) {
            g.orders.push(id);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "USER-RUN: rests a REAL 1-share limit order on the Alpaca paper account."]
async fn the_reprice_fallback_drill() {
    let _ = env_logger::builder().is_test(false).try_init();

    let dir = tempfile::tempdir().expect("a tempdir state dir");
    link_operator_credential(dir.path());
    read_paper_account(dir.path()).await;
    let account = taji_trading::accounts::tail(paper_account());
    let venue = Arc::new(Venue::open(dir.path()));
    let ledger = Arc::new(Mutex::new(Ledger::default()));

    println!("drill account: {}", venue.whoami().await);

    let outcome = {
        let venue = venue.clone();
        let ledger = ledger.clone();
        let cfg = config(dir.path());
        tokio::spawn(async move { fallback_cell(cfg, venue, ledger).await }).await
    };

    let cleanup = teardown(&venue, &ledger).await;

    match outcome {
        Err(join) => {
            if !cleanup.is_empty() {
                println!(
                    "TEARDOWN ALSO FAILED -- these need a manual look on {account}: \
                     {cleanup:#?}"
                );
            }
            std::panic::resume_unwind(join.into_panic());
        }
        Ok(()) => assert!(
            cleanup.is_empty(),
            "STOP: the cell passed but the drill left orders resting on {account}: \
             {cleanup:#?}"
        ),
    }
}

/// Rest a limit and ask the model to re-price it: the venue's refusal walks
/// the model's own cancel-then-place.
async fn fallback_cell(cfg: TradingConfig, venue: Arc<Venue>, ledger: Arc<Mutex<Ledger>>) {
    let root = paper_drill::boot(&cfg)
        .await
        .unwrap_or_else(|e| panic!("the alpaca-paper arm did not boot: {e}"));
    let halt = root
        .read_model()
        .halt(&stadium::halt::HaltScope::Source("human".into()));
    assert!(
        !halt.is_halted(),
        "STOP: boot latched a halt, so every step below would be red for a reason \
         that is not this drill's: {halt:?}"
    );

    let rest_px = dec(REST_PX);
    let move_px = dec(MOVE_PX);
    let (intent, intent_id) = human(rest_px);
    let placed = step(
        "place_working (the resting order)",
        root.place_working(intent),
    )
    .await;
    let placed = placed.expect("the actor answered the resting limit");
    println!("  intent {intent_id} -> {:?}", placed.outcome);
    assert!(
        matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
        "STOP: the resting limit was not accepted, so there is nothing to re-price: {:?}",
        placed.outcome
    );
    let order_id = venue.order_id_of(intent_id).await;
    Ledger::lodge(&ledger, &order_id);
    println!(
        "  venue order {order_id} status {}",
        venue.status(&order_id).await
    );

    let model = TradingModel::boot(&root, paper_account());
    let answer = step(
        "reprice (PATCH /v2/orders, else cancel + place)",
        model.reprice(intent_id, None, move_px, false, Actor::Human),
    )
    .await;
    println!("  reprice -> {answer:?}");
    let replacement_id = match answer {
        Ok(RepriceAnswer::Fallback { intent_id }) => intent_id,
        Ok(RepriceAnswer::Replaced) => {
            // The replace minted a new venue order that the teardown must also cancel.
            let (_, body) = venue.get(&format!("/v2/orders/{order_id}")).await;
            if let Some(next) = body["replaced_by"].as_str() {
                Ledger::lodge(&ledger, next);
            }
            println!(
                "NOTE: the venue did NOT refuse the replace, so the fallback is not the \
                 path the UI took. Re-run off-hours, when a queued order sits in `accepted`."
            );
            return;
        }
        other => panic!("STOP: the fallback did not re-place: {other:?}"),
    };
    let id = venue.order_id_of(replacement_id).await;
    Ledger::lodge(&ledger, &id);
    println!(
        "  replacement intent {replacement_id}: venue order {id} status {}",
        venue.status(&id).await
    );

    for row in root
        .read_model()
        .events(paper_account())
        .await
        .expect("the journal reads")
    {
        let kind = format!("{:?}", row.kind);
        println!("  journal {}", taji_brokerage::number::masked(&kind));
    }
}

/// Run one awaited step under [`STEP_BUDGET`] and print what it cost. A step
/// that outlives the budget panics NAMING ITSELF — which is the whole point of
/// the drill, and the teardown still runs because the cell is spawned.
async fn step<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    let at = Instant::now();
    let out = tokio::time::timeout(STEP_BUDGET, f).await;
    let took = at.elapsed();
    match out {
        Ok(v) => {
            println!("{what}: {took:?}");
            v
        }
        Err(_) => panic!("STOP: {what} did not answer within {STEP_BUDGET:?} -- this step hangs"),
    }
}

async fn teardown(venue: &Venue, ledger: &Arc<Mutex<Ledger>>) -> Vec<String> {
    let orders = ledger
        .lock()
        .expect("the ledger mutex is never poisoned")
        .orders
        .clone();
    let mut failures = Vec::new();
    for id in orders.iter().rev() {
        let code = venue.cancel(id).await;
        if let Err(last) = venue.until(id, is_settled).await {
            failures.push(format!(
                "order {id} did not settle (DELETE -> HTTP {code}); last read: {last}"
            ));
        }
    }
    println!(
        "teardown: cancelled {} lodged order(s) {orders:?}; {} unsettled",
        orders.len(),
        failures.len()
    );
    failures
}

fn is_settled(o: &serde_json::Value) -> bool {
    matches!(
        o["status"].as_str(),
        Some(
            "canceled"
                | "cancelled"
                | "filled"
                | "expired"
                | "rejected"
                | "replaced"
                | "done_for_day"
        )
    )
}

// ---------------------------------------------------------------- the helpers

fn dec(v: (i64, u32)) -> Decimal {
    Decimal::new(v.0, v.1)
}

fn human(price: Decimal) -> (HumanIntent, Uuid) {
    let intent = HumanOrder {
        hedge_ref: None,
        account: paper_account().to_string(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: SYMBOL.to_string(),
            },
            side: Side::Buy,
            qty: Decimal::new(QTY, 0),
            entry: Some(Exec::Limit(price)),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        ref_price: price,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();
    let id = intent.intent_id();
    (intent, id)
}

fn config(state_dir: &Path) -> TradingConfig {
    let (vault, hash) = paper_drill::keyed(state_dir, paper_account());
    TradingConfig {
        carry: None,
        state_dir: state_dir.to_path_buf(),
        vault: Some(vault),
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: paper_account().to_string(),
            arm: Arm::Venue {
                venue: taji_alpaca::venue(),
                env: taji_trading::Env::Paper,
            },
            hash,
            tail: taji_trading::accounts::tail(paper_account()),
        }],
        reconcile_cadence: Duration::from_secs(3),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

/// The other drills' credential seam, spelled the same way: the operator's
/// `.env` SYMLINKED into the tempdir state dir, never copied.
fn link_operator_credential(state_dir: &Path) {
    let src = operator_state_dir().join(".env");
    assert!(
        src.exists(),
        "STOP (credentials): {} does not exist, so the alpaca-paper arm has no \
         credential to boot from.",
        src.display()
    );
    std::os::unix::fs::symlink(&src, state_dir.join(".env"))
        .expect("the drill's tempdir accepts a symlink");
}

fn operator_state_dir() -> PathBuf {
    let dir = std::env::var("TAJI_STATE_DIR").unwrap_or_default();
    assert!(
        !dir.is_empty(),
        "TAJI_STATE_DIR must name the state dir whose `.env` holds the paper key"
    );
    PathBuf::from(dir)
}

// ------------------------------------------------------------- the raw seam

/// Venue reads the fold does not carry (a venue order's own status string) and
/// the teardown's hands. Built from the SAME credential the arm boots from,
/// through `taji_secrets::pair::read` — this file never parses `.env` itself
/// and never prints either half of the pair.
struct Venue {
    http: reqwest::Client,
}

impl Venue {
    fn open(state_dir: &Path) -> Venue {
        let pair = taji_secrets::pair::read(
            state_dir,
            taji_alpaca::venue().wire(),
            taji_alpaca::venue::FACTS.env_pair,
            None,
        )
        .expect("the drill symlinked the operator credential into its tempdir");
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "APCA-API-KEY-ID",
            pair.key().parse().expect("the api key is a header value"),
        );
        headers.insert(
            "APCA-API-SECRET-KEY",
            pair.secret()
                .parse()
                .expect("the api secret is a header value"),
        );
        Venue {
            http: reqwest::Client::builder()
                .default_headers(headers)
                .timeout(Duration::from_secs(15))
                .build()
                .expect("a reqwest client"),
        }
    }

    /// Which account the credential actually reaches, and whether it is paper.
    /// Printed so the run's evidence names the account it touched.
    async fn whoami(&self) -> String {
        let (status, body) = self.get("/v2/account").await;
        format!(
            "{} (status {}, HTTP {status})",
            taji_trading::accounts::tail(body["account_number"].as_str().unwrap_or("<unknown>")),
            body["status"].as_str().unwrap_or("<unknown>")
        )
    }

    /// The venue id of the order this adapter staked `taji-{intent_id}` on.
    async fn order_id_of(&self, intent_id: Uuid) -> String {
        let (status, body) = self
            .get(&format!(
                "/v2/orders:by_client_order_id?client_order_id=taji-{intent_id}"
            ))
            .await;
        assert_eq!(
            status, 200,
            "the venue does not hold an order under taji-{intent_id}: {body}"
        );
        body["id"]
            .as_str()
            .unwrap_or_else(|| panic!("the venue order carries no id: {body}"))
            .to_string()
    }

    async fn status(&self, order_id: &str) -> String {
        let (_, body) = self.get(&format!("/v2/orders/{order_id}")).await;
        body["status"].as_str().unwrap_or("<unread>").to_string()
    }

    async fn until(
        &self,
        order_id: &str,
        mut f: impl FnMut(&serde_json::Value) -> bool,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let mut last = serde_json::Value::Null;
        for _ in 0..POLL_TRIES {
            let (status, body) = self.get(&format!("/v2/orders/{order_id}")).await;
            last = body;
            if status == 404 || (status == 200 && f(&last)) {
                return Ok(last);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Err(last)
    }

    async fn get(&self, path: &str) -> (u16, serde_json::Value) {
        let resp = self
            .http
            .get(format!("{PAPER_BASE}{path}"))
            .send()
            .await
            .unwrap_or_else(|e| panic!("GET {path} failed: {e}"));
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        (status, json_or_raw(&body))
    }

    /// `DELETE /v2/orders/{id}`. The status is RETURNED rather than asserted: a
    /// DELETE on an already-terminal order is a 422 meaning "nothing to do".
    async fn cancel(&self, order_id: &str) -> u16 {
        match self
            .http
            .delete(format!("{PAPER_BASE}/v2/orders/{order_id}"))
            .send()
            .await
        {
            Ok(r) => r.status().as_u16(),
            Err(_) => 0,
        }
    }
}

fn json_or_raw(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|_| serde_json::Value::String(body.to_string()))
}
