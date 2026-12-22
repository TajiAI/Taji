//! One `Order` of three tranches, one intent over three brackets — **USER-RUN.**
//!
//! ```text
//! TAJI_STATE_DIR=<dir with .env> cargo test -p taji-open --features paper-drills \
//!   --test bracket_pair_probe -- --ignored --nocapture
//! ```
//!
//! [`a_multibracket_is_one_intent_over_three_brackets`] is the adapter's fan-out at rest: one
//! three-tranche `Order`, its entries deeply non-marketable so nothing fills.
//!
//! It places REAL orders on the Alpaca paper account, so it is `#[ignore]`d and
//! built only with the `paper-drills` feature: a run without both places
//! nothing. `--no-run` builds it without placing anything.
//!
//! # Why "working" includes `accepted`
//!
//! Off-hours Alpaca holds a GTC bracket parent at `accepted` rather than `new`,
//! its legs `held`. Requiring `new` would time out on a
//! venue state that is perfectly alive, so [`is_working`] is the whole
//! live-at-the-venue set.
//!
//! # Nothing this probe lodges can outlive it
//!
//! 1. a [`Ledger`] written the instant an id exists at the venue, before
//!    anything is asserted about it, so teardown cancels what was actually
//!    lodged rather than what the happy path expected;
//! 2. the probe body runs inside a `tokio::spawn`, so a panic lands in a
//!    `JoinError` instead of unwinding past the teardown below it;
//! 3. an idempotent start — [`sweep_open_orders`] cancels anything already
//!    resting on [`SYMBOL`], so an orphan from an earlier run cannot be mistaken
//!    for a result.
//!
//! # [`SYMBOL`] is this probe's alone
//!
//! [`sweep_open_orders`] cancels EVERYTHING resting on [`SYMBOL`] and nothing on
//! any other symbol. `INTC` is used by no other test in this repo: not one of
//! `lifecycle_drill.rs`'s `PAPER_EQUITIES`.
// Venue drills that symlink the state dir's `.env`: Unix only.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rust_decimal::Decimal;
use stadium::actor::SubmitOutcome;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{Exec, Instrument, OrderKind, OrderSource, Side, Stop, Tif, Tranche};
use taji_trading::{AccountConfig, Arm, HumanOrder, TradingConfig};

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
/// Market data lives on its own host — see [`Venue::last_trade`].
const DATA_BASE: &str = "https://data.alpaca.markets";

/// The probe's own symbol, shared with nothing — see the module doc.
const SYMBOL: &str = "INTC";

/// One share per bracket. A path is no more proven by a hundred shares than by
/// one, and two brackets that both rest are two shares this probe never buys.
const QTY: i64 = 1;

/// Both entries, as a fraction of the LIVE last trade: deeply non-marketable, so
/// neither fills during the probe. The drill's `RESTING_FRACTION` discipline,
/// priced off a live print rather than a constant — a stale anchor cannot
/// GUARANTEE non-marketability, and an entry that fills turns the probe into a
/// position.
const RESTING_FRACTION: (i64, u32) = (60, 2);

/// The protective pairs, as fractions of the same last trade. They
/// DIFFER so the venue shows distinguishable groups rather than a possible
/// dedupe of one repeated ask. Both stops sit under [`RESTING_FRACTION`] (a
/// limit entry's base price IS its entry) and both take-profits above it.
const TAKE_PROFIT_1: (i64, u32) = (200, 2);
const STOP_1: (i64, u32) = (30, 2);
const TAKE_PROFIT_2: (i64, u32) = (220, 2);
const STOP_2: (i64, u32) = (25, 2);

/// How long a venue-state poll waits: 60 x 500ms.
const POLL_TRIES: u32 = 60;

// ------------------------------------------------------------------ the ledger

/// Everything this run has lodged at the venue, written the moment an id exists
/// and BEFORE anything is asserted about it. Teardown reads only this.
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

// ------------------------------------------------------ the multibracket

/// **One `Order` of three tranches is one intent over three brackets** — USER-RUN,
/// in RTH. Deeply non-marketable resting entries, so nothing
/// fills: it acks once, the venue holds member `taji-<intent>-<i>` per tranche
/// with its own pair, the adapter lists them as one parent with a `Take` and a
/// `Stop` per tranche, and one cancel leaves no member working.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "USER-RUN: places one REAL three-tranche order (three brackets) on the Alpaca paper account."]
async fn a_multibracket_is_one_intent_over_three_brackets() {
    let dir = tempfile::tempdir().expect("a tempdir state dir");
    link_operator_credential(dir.path());
    read_paper_account(dir.path()).await;
    let account = taji_trading::accounts::tail(paper_account());
    let venue = Arc::new(Venue::open(dir.path()));
    let ledger = Arc::new(Mutex::new(Ledger::default()));
    let swept = sweep_open_orders(&venue).await;
    println!(
        "start sweep: cancelled {} pre-existing order(s) on {SYMBOL} {swept:?}",
        swept.len()
    );
    let outcome = {
        let (venue, ledger, state_dir) = (venue.clone(), ledger.clone(), dir.path().to_path_buf());
        tokio::spawn(async move { probe_multibracket(&state_dir, venue, ledger).await }).await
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
            "STOP: the probe ran but could not leave {SYMBOL} clear on {account}. \
             These are still there: {cleanup:#?}"
        ),
    }
}

async fn probe_multibracket(state_dir: &Path, venue: Arc<Venue>, ledger: Arc<Mutex<Ledger>>) {
    use taji_brokerage::execution::LegRole;
    use taji_brokerage::traits::ExecutionOps;

    // The key's own paper account, whichever it is: the arm binds only the row
    // whose hash is that number's.
    let (_, account) = venue.get("/v2/account").await;
    let number = account["account_number"]
        .as_str()
        .expect("the key names its account")
        .to_string();
    let cfg = config(state_dir, &number);
    let root = paper_drill::boot(&cfg)
        .await
        .unwrap_or_else(|e| panic!("the alpaca-paper arm did not boot: {e}"));
    let (last, ref_trade_at) = venue.last_trade(SYMBOL).await;
    let entry = frac(last, RESTING_FRACTION);
    let pairs = [
        (frac(last, TAKE_PROFIT_1), frac(last, STOP_1)),
        (frac(last, (210, 2)), frac(last, (28, 2))),
        (frac(last, TAKE_PROFIT_2), frac(last, STOP_2)),
    ];
    println!(
        "{SYMBOL} last trade {last} (printed {ref_trade_at}) -> entry {entry}, pairs {pairs:?}"
    );

    let intent = HumanOrder {
        hedge_ref: None,
        account: number.clone(),
        kind: brackets(entry, &pairs, Tif::Gtc),
        ref_price: last,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();
    let id = intent.intent_id();
    let placed = root.place_working(intent).await;
    let mut members = Vec::new();
    for i in 0..pairs.len() {
        let (http, body) = lodge_coid(&venue, &ledger, &format!("taji-{id}-{i}")).await;
        println!(
            "member {i}: HTTP {http} id {} status {}",
            body["id"], body["status"]
        );
        members.push(body["id"].as_str().map(str::to_string));
    }
    let placed = placed.unwrap_or_else(|e| panic!("STOP: the actor did not answer: {e}"));
    assert!(
        matches!(placed.outcome, SubmitOutcome::Accepted { .. }),
        "STOP: the multibracket was not accepted: {:?}",
        placed.outcome
    );
    let members: Vec<String> = members
        .into_iter()
        .enumerate()
        .map(|(i, m)| m.unwrap_or_else(|| panic!("no member taji-{id}-{i} at the venue")))
        .collect();
    for m in &members {
        let working = until_venue(&venue, m, is_working)
            .await
            .unwrap_or_else(|last| panic!("member {m} never worked: {last}"));
        assert_eq!(
            legs_of(&working).len(),
            2,
            "member {m}'s own pair: {working}"
        );
    }

    // The adapter's own listing, read beside the root's.
    let contents = std::fs::read_to_string(state_dir.join(".env")).expect("the linked .env");
    let key = env_value(&contents, "ALPACA_API_KEY").expect("ALPACA_API_KEY");
    let secret = env_value(&contents, "ALPACA_API_SECRET").expect("ALPACA_API_SECRET");
    let login = taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "alpaca",
        record: "alpaca",
        identity: &["key"],
        fields: vec![
            ("key", zeroize::Zeroizing::new(key)),
            ("secret", zeroize::Zeroizing::new(secret)),
        ],
        hosts: &[
            "data.alpaca.markets",
            "stream.data.alpaca.markets",
            "paper-api.alpaca.markets",
        ],
        reveal: &[],
    });
    let http = taji_alpaca::exec::http::AlpacaHttpClient::new(
        PAPER_BASE.to_string(),
        login,
        15,
        Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    )
    .expect("a paper client");
    let broker = taji_alpaca::exec::AlpacaEquityBroker::new(http, number.clone());
    let since = taji_types::clock::now() - jiff::SignedDuration::from_hours(1);
    let listed = broker
        .orders_since("taji", &number, since)
        .await
        .expect("the paper account lists");
    let coid = format!("taji-{id}");
    let parents: Vec<_> = listed
        .iter()
        .filter(|o| o.ref_id.as_deref() == Some(coid.as_str()))
        .collect();
    let [parent] = parents.as_slice() else {
        panic!("one parent for {coid}: {parents:?}")
    };
    println!(
        "listed parent {} state {} legs {:?}",
        parent.order_id, parent.state, parent.legs
    );
    for role in [LegRole::Take, LegRole::Stop] {
        let tranches: Vec<Option<u32>> = parent
            .legs
            .iter()
            .filter(|l| l.role == Some(role))
            .map(|l| l.tranche)
            .collect();
        assert_eq!(
            tranches,
            [Some(0), Some(1), Some(2)],
            "{role:?}: {parent:?}"
        );
    }

    let cancelled = root
        .cancel_as(&OrderSource::Human, &number, id, "multibracket probe")
        .await
        .unwrap_or_else(|e| panic!("the cancel did not answer: {e}"));
    println!("cancel: {cancelled:?}");
    for m in &members {
        let settled = until_venue(&venue, m, is_settled)
            .await
            .unwrap_or_else(|last| panic!("member {m} still working: {last}"));
        println!(
            "member {m}: {} legs {:?}",
            settled["status"],
            leg_states(&settled)
        );
        assert!(
            legs_of(&settled).iter().all(is_settled),
            "member {m} left a leg working: {settled}"
        );
    }
}

async fn lodge_coid(
    venue: &Venue,
    ledger: &Arc<Mutex<Ledger>>,
    coid: &str,
) -> (u16, serde_json::Value) {
    let (status, by_coid) = venue
        .get(&format!(
            "/v2/orders:by_client_order_id?client_order_id={coid}"
        ))
        .await;
    let Some(id) = by_coid["id"].as_str().map(str::to_string) else {
        return (status, by_coid);
    };
    Ledger::lodge(ledger, &id);
    let (_, nested) = venue.try_order(&id).await;
    // Every leg, ledgered before anything is asserted: a group cancel SHOULD take
    // them, and teardown must not depend on "should".
    for leg in legs_of(&nested) {
        if let Some(leg_id) = leg["id"].as_str() {
            Ledger::lodge(ledger, leg_id);
        }
    }
    (status, nested)
}

// ---------------------------------------------------------------- the teardown

/// Cancel everything the ledger holds, sweep the symbol, and then read the
/// account back. Returns one line per thing it could NOT settle; empty means
/// nothing this run put on [`SYMBOL`] is still there.
async fn teardown(venue: &Venue, ledger: &Arc<Mutex<Ledger>>) -> Vec<String> {
    let orders = {
        let g = ledger.lock().expect("the ledger mutex is never poisoned");
        g.orders.clone()
    };
    let mut failures = Vec::new();

    // Newest first. Cancelling a bracket parent cancels its legs (venue rule), so
    // the parents are enough -- the legs are cancelled anyway, because "enough"
    // is not a thing teardown may depend on.
    for id in orders.iter().rev() {
        let code = venue.cancel(id).await;
        if let Err(last) = until_venue(venue, id, is_settled).await {
            failures.push(format!(
                "order {id} did not settle (DELETE -> HTTP {code}); last read: {last}"
            ));
        }
    }

    let swept = sweep_open_orders(venue).await;
    until_symbol_clear(venue).await;

    // The account's own account of the symbol, after everything above.
    let (status, still_open) = venue
        .get(&format!(
            "/v2/orders?status=open&nested=true&limit=500&symbols={SYMBOL}"
        ))
        .await;
    match still_open.as_array() {
        Some(open) if open.is_empty() => {}
        Some(open) => failures.push(format!(
            "{} order(s) still working on {SYMBOL}: {open:?}",
            open.len()
        )),
        None => failures.push(format!(
            "could not read {SYMBOL}'s open orders back (HTTP {status}): {still_open}"
        )),
    }
    // Reported, never closed: this probe's entries cannot fill, so a position
    // here is something it did not open and has no business closing.
    let (position_status, position) = venue.get(&format!("/v2/positions/{SYMBOL}")).await;
    if position_status == 200 {
        failures.push(format!(
            "a {SYMBOL} position is on the account -- this probe never opened one, so it \
             is NOT closing it. Look at it by hand: {position}"
        ));
    }

    println!(
        "teardown: cancelled {} lodged order(s) {orders:?}; final sweep took {} more \
         {swept:?}; {} unsettled",
        orders.len(),
        swept.len(),
        failures.len()
    );
    failures
}

/// Cancel every OPEN order on this probe's own symbol, and nothing anywhere
/// else. Scoped by SYMBOL rather than by `client_order_id`, on the drill's
/// precedent: a venue-minted child leg carries a coid this repo never staked, so
/// a coid filter would miss exactly the order most likely to be orphaned.
async fn sweep_open_orders(venue: &Venue) -> Vec<String> {
    let (status, body) = venue
        .get(&format!(
            "/v2/orders?status=open&nested=true&limit=500&symbols={SYMBOL}"
        ))
        .await;
    if status != 200 {
        println!("sweep skipped -- GET /v2/orders -> HTTP {status}: {body}");
        return Vec::new();
    }
    let mut swept = Vec::new();
    for order in body.as_array().cloned().unwrap_or_default() {
        // Legs first: cancelling a parent should take them, but an orphaned child
        // whose parent is already gone comes back as a top-level order anyway.
        for leg in legs_of(&order) {
            if let Some(id) = leg["id"].as_str() {
                venue.cancel(id).await;
                swept.push(id.to_string());
            }
        }
        if let Some(id) = order["id"].as_str() {
            venue.cancel(id).await;
            swept.push(id.to_string());
        }
    }
    swept
}

/// Alive at the venue: the order can still trade or still become tradeable.
/// `accepted` is in the set because that is what an off-hours GTC bracket parent
/// reads.
fn is_working(order: &serde_json::Value) -> bool {
    matches!(
        order["status"].as_str(),
        Some(
            "accepted"
                | "accepted_for_bidding"
                | "calculated"
                | "held"
                | "new"
                | "partially_filled"
                | "pending_new"
                | "stopped"
                | "suspended"
        )
    )
}

/// Every leg's `(id, type, status)`, which is what the probe's legs are read off.
fn leg_states(parent: &serde_json::Value) -> Vec<(String, String, String)> {
    legs_of(parent)
        .iter()
        .map(|leg| {
            (
                leg["id"].as_str().unwrap_or_default().to_string(),
                leg["type"].as_str().unwrap_or_default().to_string(),
                leg["status"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

/// An order that can no longer trade.
fn is_settled(order: &serde_json::Value) -> bool {
    matches!(
        order["status"].as_str(),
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

fn dec(units: i64, scale: u32) -> Decimal {
    Decimal::new(units, scale)
}

fn frac(px: Decimal, f: (i64, u32)) -> Decimal {
    (px * dec(f.0, f.1)).round_dp(2)
}

/// One limit-entry `Order`, [`QTY`] a tranche, each `(take, stop)` its own pair.
fn brackets(entry: Decimal, pairs: &[(Decimal, Decimal)], tif: Tif) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: SYMBOL.to_string(),
        },
        side: Side::Buy,
        qty: dec(QTY * pairs.len() as i64, 0),
        entry: Some(Exec::Limit(entry)),
        exits: pairs
            .iter()
            .map(|&(take, stop)| Tranche {
                qty: dec(QTY, 0),
                take: Some(take),
                stop: Stop {
                    price: stop,
                    limit: None,
                    adjust: None,
                },
                oca: Default::default(),
            })
            .collect(),
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
}

fn legs_of(parent: &serde_json::Value) -> Vec<serde_json::Value> {
    parent["legs"].as_array().cloned().unwrap_or_default()
}

fn config(state_dir: &Path, number: &str) -> TradingConfig {
    let (vault, hash) = paper_drill::keyed(state_dir, number);
    TradingConfig {
        carry: None,
        state_dir: state_dir.to_path_buf(),
        vault: Some(vault),
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: number.to_string(),
            arm: Arm::Venue {
                venue: taji_alpaca::venue(),
                env: taji_trading::Env::Paper,
            },
            hash,
            tail: taji_trading::accounts::tail(number),
        }],
        reconcile_cadence: Duration::from_secs(3),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

/// The credential seam, spelled exactly as the other venue drills spell it: the
/// operator's `.env` SYMLINKED into a tempdir state dir, never copied, so the
/// probe's halt plane stays isolated from the running app's.
fn link_operator_credential(state_dir: &Path) {
    let src = operator_state_dir().join(".env");
    assert!(
        src.exists(),
        "STOP (credentials): the alpaca-paper arm has no credential. The vault holds no \
         `alpaca` record and {} does not exist, so neither door yields one. Run taji's Alpaca \
         connect ceremony, or put the paper key in that `.env`.",
        src.display()
    );
    std::os::unix::fs::symlink(&src, state_dir.join(".env"))
        .expect("the probe's tempdir accepts a symlink");
}

fn operator_state_dir() -> PathBuf {
    let dir = std::env::var("TAJI_STATE_DIR").unwrap_or_default();
    assert!(
        !dir.is_empty(),
        "TAJI_STATE_DIR must name the state dir whose `.env` holds the paper key"
    );
    PathBuf::from(dir)
}

// -------------------------------------------------------------- the raw seam

/// The observation seam: it reads venue state the fold does not carry (a child
/// leg's own status, the account's `qty_available`), and it is the teardown's
/// hands. It places NOTHING — both brackets go through `TradingRoot`.
struct Venue {
    http: reqwest::Client,
}

impl Venue {
    /// Built from the SAME `<state_dir>/.env` the arm's credential seam reads,
    /// through the symlink `link_operator_credential` placed. Never the ambient
    /// process environment.
    fn open(state_dir: &Path) -> Venue {
        let contents = std::fs::read_to_string(state_dir.join(".env"))
            .expect("the probe symlinked the operator credential into its tempdir");
        let key = env_value(&contents, "ALPACA_API_KEY")
            .expect("the credential file names ALPACA_API_KEY");
        let secret = env_value(&contents, "ALPACA_API_SECRET")
            .expect("the credential file names ALPACA_API_SECRET");
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "APCA-API-KEY-ID",
            key.parse().expect("the api key is a header value"),
        );
        headers.insert(
            "APCA-API-SECRET-KEY",
            secret.parse().expect("the api secret is a header value"),
        );
        Venue {
            http: reqwest::Client::builder()
                .default_headers(headers)
                .timeout(Duration::from_secs(15))
                .build()
                .expect("a reqwest client"),
        }
    }

    /// One venue order, `nested=true`, status RETURNED rather than asserted —
    /// the teardown needs to see a 404 rather than panic on
    /// one.
    async fn try_order(&self, order_id: &str) -> (u16, serde_json::Value) {
        self.get(&format!("/v2/orders/{order_id}?nested=true"))
            .await
    }

    /// The last trade, and the instant it printed. Read-only, no order effect,
    /// and spelled exactly as the other venue probes spell it: both entries must be
    /// reliably non-marketable, which is unmeasurable off a stale anchor.
    ///
    /// The decimal is parsed from the JSON TEXT of the number, never through
    /// `f64` — a price parsed out of a float carries the float's noise onto the
    /// wire.
    async fn last_trade(&self, symbol: &str) -> (Decimal, String) {
        let path = format!("/v2/stocks/{symbol}/trades/latest");
        let resp = self
            .http
            .get(format!("{DATA_BASE}{path}"))
            .send()
            .await
            .unwrap_or_else(|e| panic!("GET {path} failed: {e}"));
        let status = resp.status().as_u16();
        let body = json_or_raw(&resp.text().await.unwrap_or_default());
        assert_eq!(
            status, 200,
            "STOP: no live reference for {symbol}, so the probe cannot price two \
             non-marketable entries without guessing. GET {DATA_BASE}{path}: {body}"
        );
        let price: Decimal = body["trade"]["p"].to_string().parse().unwrap_or_else(|e| {
            panic!("STOP: no usable last-trade price for {symbol} ({e}): {body}")
        });
        assert!(
            price > Decimal::ZERO,
            "STOP: {symbol}'s last trade is {price}: {body}"
        );
        let at = body["trade"]["t"].as_str().unwrap_or_else(|| {
            panic!("STOP: the last trade for {symbol} carries no timestamp: {body}")
        });
        (price, at.to_string())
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
    /// cleanup that panics hides the failure it was cleaning up after, and a
    /// DELETE on an already-terminal order is a 422 that means "nothing to do".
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

/// Poll one venue order until `f` holds. Returns `Err` with the last body read
/// rather than panicking, so teardown still runs.
async fn until_venue(
    venue: &Venue,
    order_id: &str,
    mut f: impl FnMut(&serde_json::Value) -> bool,
) -> Result<serde_json::Value, serde_json::Value> {
    let mut last = serde_json::Value::Null;
    for _ in 0..POLL_TRIES {
        let (status, body) = venue.try_order(order_id).await;
        last = body;
        // A 404 is terminal in the only sense a poll cares about: there is
        // nothing here and there never will be.
        if status == 404 || (status == 200 && f(&last)) {
            return Ok(last);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(last)
}

/// Wait until [`SYMBOL`] reads clear at the venue — nothing working and no
/// position — bounded like [`until_venue`]. A cancel takes a moment to land and
/// a teardown's OWN close is a market sell the venue holds `new` for a moment,
/// so the read-back that follows can only be honest after a wait.
///
/// It judges nothing and returns nothing: the caller's read-back is still what
/// decides, so a close that never fills fails the probe exactly as before.
/// The position is only read once the orders are clear, which keeps the poll to
/// one request a try on the path that waits longest.
async fn until_symbol_clear(venue: &Venue) {
    for _ in 0..POLL_TRIES {
        let (status, open) = venue
            .get(&format!(
                "/v2/orders?status=open&nested=true&limit=500&symbols={SYMBOL}"
            ))
            .await;
        if status == 200 && open.as_array().is_some_and(|os| !os.iter().any(is_working)) {
            let (position_status, _) = venue.get(&format!("/v2/positions/{SYMBOL}")).await;
            if position_status != 200 {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn json_or_raw(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|_| serde_json::Value::String(body.to_string()))
}

/// The subset of dotenv `taji_trading::creds::parse_env` accepts, spelled again
/// here because that function is private to the crate. Test-only, and it reads
/// the same two names off the same file.
fn env_value(contents: &str, name: &str) -> Option<String> {
    for line in contents.lines() {
        let line = line.trim();
        let assignment = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((lhs, rhs)) = assignment.split_once('=') else {
            continue;
        };
        if lhs.trim() != name {
            continue;
        }
        let raw = rhs.trim();
        let unquoted = raw
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .or_else(|| raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')))
            .unwrap_or(raw);
        return Some(unquoted.to_string());
    }
    None
}
