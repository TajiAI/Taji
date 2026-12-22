//! The lifecycle drill, on `sim` and on `alpaca-paper`.
//!
//! Every assertion reads back from the read model's fold or from the per-intent
//! `OrderLifecycle` — never from anything this file printed. A harness that
//! asserts on what it printed proves only that it printed.
//!
//! **The paper leg places REAL orders**, so the test builds only with the
//! `paper-drills` feature and needs the state dir of the paper key:
//!
//! ```text
//! TAJI_STATE_DIR=<dir with .env> cargo test -p taji-open --features paper-drills \
//!   --test lifecycle_drill -- --nocapture
//! ```
//!
//! # The arms are run SERIALLY, in one test
//!
//! Both hit one Alpaca paper account; concurrent orders on it would make the
//! assertions race. Two `#[tokio::test]` functions in one binary run on
//! different sessions, so the serialization is structural: one test, two calls.
//!
//! # Why the two arms place different SHAPES
//!
//! The same four steps, the same assertions, and the shape each venue admits:
//!
//! - The pinned `SimBroker` refuses `Exec::Limit` at `place_order`
//!   outright ("YAGNI"), and its equity-market path fills on the first status
//!   poll and never consults the cancel flag — so its only genuinely
//!   cancellable shape is a futures order, and that gap is not this crate's to
//!   close. The Alpaca equity adapter has no futures path, so its is a resting
//!   equity limit.
//! - Every paper EQUITY order is a `Limit` + `Tif::Day` + `extended_hours:
//!   true`. Outside 09:30-16:00 ET — Alpaca's overnight session (20:00-04:00
//!   ET, Sun-Fri) and the pre/after-market ones — a limit is the only shape
//!   that trades, and the adapter refuses `extended_hours` on anything else
//!   (`taji-alpaca`'s `EXTENDED_HOURS_VENDOR_ENVELOPE`: "extended hours order
//!   must be DAY or GTC limit orders"). A market open would pin the whole
//!   drill to regular hours. Sim has no session and no venue, so it keeps
//!   `Exec::Market` everywhere.
//! - The close is an ordinary order on the opposing side, and the paper arm
//!   prices it as a marketable limit off the OPENING FILL. The anchor is the
//!   fold's own average fill, so the drill stays marketable without a
//!   market-data path. Its `extended_hours` follows that exec — a limit close
//!   is extended-hours eligible, a market close cannot be.
//!
//! # A coid is spent once at this venue, and which key is staked decides who pays
//!
//! Re-POSTing a `client_order_id` whose order is already TERMINAL is refused
//! (`HTTP 422 {"code":40010001,"message":"client_order_id must be unique"}`),
//! whatever key an adapter stakes.
//!
//! `taji-alpaca` stakes `taji-{intent_id}` for every source, off a fresh
//! `intent_id` per run. The address space is per-INTENT, not
//! per-symbol-per-session — the drill is a rerunnable harness.
//!
//! # Three more steps, all paper-arm-only
//!
//! `1 -> 1b -> 2 -> 2b -> 3 -> 3b -> 4`. Every new step ends with its
//! orders terminal, so the drill's flat-at-exit property is preserved.
//!
//! - **1b** places an OCO pair on the share step 1 opened and measures that
//!   canceling it cancels BOTH legs. That is the `oco: true` measurement, and
//!   it must run before step 3 because a working OCO reserves the share
//!   (`qty_available` 0, HTTP 403 `40310000`).
//! - **2b** rests a standalone `Stop` and a `StopLimit` and cancels each — the
//!   stop vocabulary through gate, adapter, venue and fold.
//! - **3b** places a bracket while flat and measures that the venue accepts the
//!   `order_class` body at all, and that canceling the parent cancels both
//!   exits.
//!
//! Every one of these steps measures Alpaca's own group wire, so each is
//! `Arm::Venue`-only.
// Venue drills that symlink the state dir's `.env`: Unix only.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use rust_decimal::Decimal;
use stadium::actor::{CancelOutcome, SubmitOutcome};
use stadium::event::TerminalState;
use stadium::gate::RejectReason;
use stadium::lifecycle::OrderState;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{
    Exec, Instrument, OcaMode, OrderKind, OrderSource, Side, Stop, Tif, Tranche,
};
use taji_trading::{
    AccountConfig, Arm, HumanIntent, HumanOrder, OrderView, Placed, TradingConfig, TradingRoot,
    Verdict,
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

/// A row id, as `<state_dir>/accounts/<id>.json` mints one.
const SIM_ACCOUNT: &str = "alpaca_paper_0000";

/// One share. The drill places REAL orders on a live paper account; it proves
/// the path, and the path is no more proven by a hundred shares than by one.
const QTY: i64 = 1;

/// How far below the stamped reference a resting buy sits. Deep enough that it
/// cannot become marketable on any plausible move, near enough that no venue
/// reads it as a fat finger.
const RESTING_FRACTION: (i64, u32) = (60, 2);

/// How far THROUGH the stamped reference a marketable opening buy is priced.
///
/// The open has no prior fill to anchor on, so it prices off the hardcoded
/// [`PAPER_EQUITIES`] reference, which drifts against the real market. A
/// marketable buy limit executes at the ask, not at the limit, so pricing far
/// through costs nothing on a 1-share order — it only buys tolerance for the
/// hardcoded ref having gone stale. Tight is the failure mode, not generous.
const OPENING_FRACTION: (i64, u32) = (110, 2);

/// How far below the OPENING FILL a marketable closing sell is priced. The
/// anchor is the fold's own average fill, so the drill needs no market-data
/// path to be marketable — a sell limit below the bid executes at the bid.
const CLOSING_FRACTION: (i64, u32) = (90, 2);

/// Where a protective TAKE-PROFIT leg sits: far enough above its anchor that no
/// plausible move triggers it while the drill runs.
const PROTECTIVE_TAKE_PROFIT_FRACTION: (i64, u32) = (200, 2);

/// Where an OCO's stop leg sits below the fill it protects. Deep, for the same
/// reason the take-profit is far: the drill measures LINKAGE, not triggering.
const OCO_STOP_FRACTION: (i64, u32) = (50, 2);

/// Where a bracket's stop leg sits below the stamped reference. Deeper than
/// [`RESTING_FRACTION`] on purpose — Alpaca requires a bracket's stop price to
/// sit below its base price, which for a limit entry IS the entry price.
const BRACKET_STOP_FRACTION: (i64, u32) = (30, 2);

/// Where a standalone BUY stop's trigger sits: far above the market, so it
/// rests in any session and reserves nothing.
const PROTECTIVE_TRIGGER_FRACTION: (i64, u32) = (200, 2);

// ---------------------------------------------------------------- the profile

struct Profile {
    arm: Arm,
    account: &'static str,
    /// The equity the drill opens and then closes.
    symbol: &'static str,
    /// The price the "human" stamps for it. The gate never prices from a feed.
    ref_price: Decimal,
    /// The two resting orders, in the order the drill uses them: the one it
    /// cancels, and the one it leaves in flight across a relaunch.
    resting: [Resting; 2],
}

/// A working order the venue will genuinely leave on the book.
struct Resting {
    kind_of: Box<dyn Fn(Decimal) -> OrderKind + Send + Sync>,
    ref_price: Decimal,
}

fn dec(units: i64, scale: u32) -> Decimal {
    Decimal::new(units, scale)
}

fn frac(px: Decimal, f: (i64, u32)) -> Decimal {
    (px * dec(f.0, f.1)).round_dp(2)
}

/// The resting shape, which only the PAPER arm uses — sim rests a futures order
/// (see the module doc), so the session here is the paper arm's and needs
/// no branch on [`Arm`].
fn equity_limit(symbol: &'static str) -> Box<dyn Fn(Decimal) -> OrderKind + Send + Sync> {
    Box::new(move |ref_price| OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: symbol.to_string(),
        },
        side: Side::Buy,
        qty: dec(QTY, 0),
        entry: Some(Exec::Limit(frac(ref_price, RESTING_FRACTION))),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Extended,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    })
}

/// The shape the arm's OPENING order takes, and whether it is extended-hours.
///
/// One helper for the two sites that open on [`Profile::ref_price`] — the
/// over-cap probe and step 1 — so the paper arm cannot acquire a market order
/// at one of them and lose the session it can run in.
fn opening_shape(p: &Profile) -> (Exec, EquitySession) {
    match p.arm {
        Arm::Sim => (Exec::Market, EquitySession::Regular),
        Arm::Venue { .. } => (
            Exec::Limit(frac(p.ref_price, OPENING_FRACTION)),
            EquitySession::Extended,
        ),
    }
}

fn sim_profile() -> Profile {
    fn mnq(contract: &'static str) -> Box<dyn Fn(Decimal) -> OrderKind + Send + Sync> {
        Box::new(move |ref_price| OrderKind::Order {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side: Side::Buy,
            qty: dec(QTY, 0),
            entry: Some(Exec::Limit(frac(ref_price, RESTING_FRACTION))),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }
    Profile {
        arm: Arm::Sim,
        account: SIM_ACCOUNT,
        symbol: "AAPL",
        ref_price: dec(19000, 2),
        resting: [
            Resting {
                kind_of: mnq("MNQZ6"),
                ref_price: dec(20000, 0),
            },
            Resting {
                kind_of: mnq("MNQH7"),
                ref_price: dec(20000, 0),
            },
        ],
    }
}

/// The three equities the paper arm addresses, in the order it uses them: the
/// one it opens and closes, then the two it rests orders on. Liquid US
/// large-caps, priced as `(symbol, whole dollars)` from a real quote on the day
/// they were chosen.
///
/// Constants, with no env hatch beside them. There was one until the coid became intent-scoped,
/// and its only stated reason was that a run SPENT the session's addresses, so
/// a second run needed unspent ones. The intent-scoped coid removed that reason
/// rather than weakening it.
///
/// The reference price is what the "human" stamps, so it is allowed to go stale.
/// Two things price off it, and both are built to tolerate that: the resting
/// limit must stay NON-marketable, and [`RESTING_FRACTION`] leaves it 40% of
/// room below; the opening limit must stay marketable, and [`OPENING_FRACTION`]
/// leaves it 10% of room above.
const PAPER_EQUITIES: [(&str, i64); 3] = [("PFE", 28), ("KO", 89), ("VZ", 50)];

fn paper_profile() -> Profile {
    let resting = |i: usize| {
        let (symbol, ref_price) = PAPER_EQUITIES[i];
        Resting {
            kind_of: equity_limit(symbol),
            ref_price: dec(ref_price, 0),
        }
    };
    Profile {
        arm: Arm::Venue {
            venue: taji_alpaca::venue(),
            env: taji_trading::Env::Paper,
        },
        account: paper_account(),
        symbol: PAPER_EQUITIES[0].0,
        ref_price: dec(PAPER_EQUITIES[0].1, 0),
        resting: [resting(1), resting(2)],
    }
}

fn config(p: &Profile, state_dir: &Path) -> TradingConfig {
    // A sim row names no venue account, so it has no hash and needs no vault.
    let (number, (vault, hash)) = if matches!(p.arm, Arm::Sim) {
        ("", (None, String::new()))
    } else {
        let (vault, hash) = paper_drill::keyed(state_dir, p.account);
        (p.account, (Some(vault), hash))
    };
    TradingConfig {
        carry: None,
        state_dir: state_dir.to_path_buf(),
        vault,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: p.account.to_string(),
            arm: p.arm,
            hash,
            tail: taji_trading::accounts::tail(number),
        }],
        // Short enough that reconcile lands inside the drill, long enough not
        // to spend the venue's per-minute request budget on polling.
        reconcile_cadence: Duration::from_secs(3),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

// ------------------------------------------------------------ the state dir

/// The paper arm needs a `state_dir` where `<state_dir>/.env` resolves —
/// that is `creds.rs`'s vault-absent door — but the halt plane also lives at
/// `<state_dir>/halt`, so pointing the drill at the operator's REAL state dir
/// would let a test latch a halt the running app then reads. Both facts are
/// load-bearing, so: a tempdir state dir with the credential file SYMLINKED in.
/// Symlink, never copy — no second copy of credential material on disk.
fn link_operator_credential(state_dir: &Path) {
    std::os::unix::fs::symlink(operator_state_dir().join(".env"), state_dir.join(".env"))
        .expect("the drill's tempdir accepts a symlink");
}

/// The operator's state dir, named explicitly: a drill that placed orders from
/// a guessed default could reach an account the operator did not mean.
fn operator_state_dir() -> PathBuf {
    let dir = std::env::var("TAJI_STATE_DIR").unwrap_or_default();
    assert!(
        !dir.is_empty(),
        "TAJI_STATE_DIR must name the state dir whose `.env` holds the paper key"
    );
    PathBuf::from(dir)
}

// ----------------------------------------------------------------- the drill

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_lifecycle_drill() {
    // A priced sim fills an equity Market only off a quote or print in its
    // session, which this binary has at no hour; unpriced, it fills at `ref_price`.
    taji_trading::config::unprice_sims();
    drill(sim_profile()).await;
    let env = operator_state_dir().join(".env");
    if !env.exists() {
        println!(
            "SKIP (credentials): the alpaca-paper arm has no credential. The vault holds no \
             `alpaca` record and {} does not exist, so neither door yields one. Run taji's Alpaca \
             connect ceremony, or symlink the repo `.env` there.",
            env.display()
        );
        return;
    }
    read_paper_account(&operator_state_dir()).await;
    drill(paper_profile()).await;
}

async fn drill(p: Profile) {
    let dir = tempfile::tempdir().expect("a tempdir state dir");
    if matches!(p.arm, Arm::Venue { .. }) {
        link_operator_credential(dir.path());
    }
    let cfg = config(&p, dir.path());
    let root = paper_drill::boot(&cfg)
        .await
        .unwrap_or_else(|e| panic!("{:?} arm did not boot: {e}", p.arm));

    // The named risk, met head-on before anything is placed: an empty local
    // journal against a venue that may hold positions no local row explains
    // must RENDER, never halt. A latched halt refuses at admission, so every
    // step below would be red for a reason that is not theirs.
    let halt = root
        .read_model()
        .halt(&stadium::halt::HaltScope::Source("human".into()));
    assert!(
        !halt.is_halted(),
        "STOP: boot latched a halt on the empty-journal path for the {:?} arm: \
         {halt:?}",
        p.arm
    );

    // The venue seam is paper-only: sim has no venue to read, and every step
    // that uses it is `Arm::Venue`-gated for that reason.
    let venue = matches!(p.arm, Arm::Venue { .. }).then(|| Venue::open(dir.path()));

    advisory_and_enforced_agree(&p, &root).await;
    let opened = step_1_place_fill_read_back(&p, &root).await;
    if let Some(venue) = &venue {
        step_1b_oco_cancel_linkage(&p, &root, venue, &opened).await;
    }
    step_2_cancel_a_working_order(&p, &root).await;
    if venue.is_some() {
        step_2b_standalone_stops(&p, &root).await;
    }
    step_3_close_read_back_flat(&p, &root, &opened).await;
    if let Some(venue) = &venue {
        step_3b_bracket_group_cancel(&p, &root, venue).await;
    }
    step_4_kill_and_relaunch(&p, &cfg, root).await;
}

/// The advisory render and the enforced verdict, on the SAME `HumanIntent`
/// value and in BOTH directions. Asserted rather than inferred from the
/// shared-call construction.
///
/// The refusal probe is a zero quantity, which the gate's validation refuses
/// ABOVE `ops.place_order` — so nothing reaches any wire and no order exists.
async fn advisory_and_enforced_agree(p: &Profile, root: &TradingRoot) {
    let (exec, session) = opening_shape(p);
    let zero = HumanOrder {
        hedge_ref: None,
        account: p.account.to_string(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: p.symbol.to_string(),
            },
            side: Side::Buy,
            qty: Decimal::ZERO,
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        ref_price: p.ref_price,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();

    let advisory = root
        .evaluate(&zero)
        .await
        .expect("the advisory render answered");
    let enforced = root
        .place_market(zero)
        .await
        .expect("the actor answered")
        .outcome;

    match (advisory, enforced) {
        (
            Verdict::Refused(rendered @ RejectReason::Validation(_)),
            SubmitOutcome::Rejected(enforced @ RejectReason::Validation(_)),
        ) => assert_eq!(
            rendered, enforced,
            "STOP: the advisory verdict and the enforced one disagree on one intent"
        ),
        (advisory, enforced) => panic!(
            "STOP: the advisory verdict and the enforced one disagree on one intent — \
             advisory {advisory:?}, enforced {enforced:?}"
        ),
    }
}

/// Step 1. Place -> fill -> read back.
async fn step_1_place_fill_read_back(p: &Profile, root: &TradingRoot) -> OrderView {
    let (exec, session) = opening_shape(p);
    let intent = HumanOrder {
        hedge_ref: None,
        account: p.account.to_string(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: p.symbol.to_string(),
            },
            side: Side::Buy,
            qty: dec(QTY, 0),
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        ref_price: p.ref_price,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();
    let id = intent.intent_id();

    // The allow direction of the same agreement: rendered, then submitted.
    assert_eq!(
        root.evaluate(&intent).await.expect("advisory render"),
        Verdict::Allowed,
        "the gate refuses the drill's own opening order"
    );
    let placed = root.place_market(intent).await.expect("the actor answered");
    assert_accepted(&placed, "step 1 open");

    // The intent_id chain, read off the per-intent fold. `OrderLifecycle`
    // cannot reach `Filled` for an id without an `IntentReceived`, an
    // `OrderAcked`, at least one `LegFilled` and an `OrderTerminated` all
    // carrying it — the fold is nothing but those rows grouped by intent_id.
    let view = until(root, "the opening order to fold to Filled", |r| {
        r.read_model()
            .order(p.account, id)
            .filter(|v| v.lifecycle.state == OrderState::Filled)
    })
    .await;
    assert_eq!(view.intent.intent_id, id);
    assert_eq!(view.intent.source, OrderSource::Human);
    assert_eq!(view.lifecycle.terminal_claim, Some(TerminalState::Filled));
    let leg = view
        .lifecycle
        .legs
        .get(p.symbol)
        .unwrap_or_else(|| panic!("no fill folded under {}: {:?}", p.symbol, view.lifecycle));
    assert_eq!(leg.filled_qty, dec(QTY, 0), "the whole order filled");

    // The position, and the fill path.
    let held = position(root, p.account, p.symbol);
    assert_eq!(
        held,
        dec(QTY, 0),
        "the read model must report the position the fill created"
    );
    let path = root
        .read_model()
        .fill_path(p.account)
        .expect("the account has a folded fill path");
    assert!(path.acked >= 1, "{path:?}");
    assert!(path.filled_orders >= 1, "{path:?}");
    assert!(path.terminated_filled >= 1, "{path:?}");
    assert_eq!(path.lost_at_place, 0, "{path:?}");

    view
}

/// Step 2. Cancel a working order -> read back terminal.
async fn step_2_cancel_a_working_order(p: &Profile, root: &TradingRoot) {
    let (intent, id) = resting_intent(p, 0);
    let placed = root
        .place_working(intent)
        .await
        .expect("the actor answered");
    assert_accepted(&placed, "step 2 resting order");

    until(root, "the resting order to be reported working", |r| {
        r.read_model()
            .open_orders(p.account)
            .contains(&id)
            .then_some(())
    })
    .await;

    // `cancel_and_resolve`'s reply IS the barrier: a non-`Unresolved` `Ok`
    // implies the terminal is already journaled. Nothing polls beside it.
    let outcome = root
        .cancel_as(&OrderSource::Human, p.account, id, "lifecycle drill step 2")
        .await
        .expect("the actor answered the cancel");
    assert_eq!(
        outcome,
        CancelOutcome::Canceled,
        "the resting order was priced to rest, so a cancel must win outright"
    );

    let view = until(root, "the canceled order to fold terminal", |r| {
        r.read_model()
            .order(p.account, id)
            .filter(|v| v.lifecycle.terminal_claim.is_some())
    })
    .await;
    assert_eq!(view.lifecycle.terminal_claim, Some(TerminalState::Canceled));
    assert!(
        !root.read_model().open_orders(p.account).contains(&id),
        "the read model still reports a terminal order as working"
    );
}

/// Step 3. Close -> read back flat.
async fn step_3_close_read_back_flat(p: &Profile, root: &TradingRoot, opened: &OrderView) {
    // The close is priced off the fold's own average fill, so no market-data
    // path is needed to be marketable. See the module doc for why every paper
    // order is a limit.
    let fill_px = opened.lifecycle.legs[p.symbol].avg_price();
    let exec = match p.arm {
        Arm::Sim => Exec::Market,
        Arm::Venue { .. } => Exec::Limit(frac(fill_px, CLOSING_FRACTION)),
    };
    // The opposing side, sized off the fold: there is no verb that reads a net
    // and closes it.
    let net = position(root, p.account, p.symbol);
    assert!(net > Decimal::ZERO, "step 3 has nothing to close: {net}");
    let session = if matches!(exec, Exec::Limit(_)) {
        EquitySession::Extended
    } else {
        EquitySession::Regular
    };
    let placed = root
        .place_market(
            HumanOrder {
                hedge_ref: None,
                account: p.account.to_string(),
                kind: OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: p.symbol.to_string(),
                    },
                    side: Side::Sell,
                    qty: net,
                    entry: Some(exec),
                    exits: vec![],
                    tif: Tif::Day,
                    session,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                },
                ref_price: fill_px,
                ref_price_asof: taji_types::clock::now(),
            }
            .compose(),
        )
        .await
        .expect("the actor answered the close");
    assert_accepted(&placed, "step 3 close");

    until(root, "the position to read back flat", |r| {
        (position(r, p.account, p.symbol) == Decimal::ZERO).then_some(())
    })
    .await;
}

/// Step 4. Kill and relaunch with an open order.
///
/// The journal is durable and the sim keeps its book on disk, so the successor
/// on the same state dir replays the order as working under the same venue id,
/// fabricates no fill, and can cancel it.
async fn step_4_kill_and_relaunch(
    p: &Profile,
    cfg: &TradingConfig,
    root: std::sync::Arc<TradingRoot>,
) {
    let (intent, id) = resting_intent(p, 1);
    let placed = root
        .place_working(intent)
        .await
        .expect("the actor answered");
    assert_accepted(&placed, "step 4 in-flight order");
    let before = until(&root, "the in-flight order to be working", |r| {
        r.read_model()
            .open_orders(p.account)
            .contains(&id)
            .then(|| r.read_model().order(p.account, id))
            .flatten()
    })
    .await;
    let fills_before = root.read_model().fill_path(p.account);

    drop(root);
    let root = paper_drill::boot(cfg)
        .await
        .expect("boot reconcile must render broker truth, never refuse on it");

    let halt = root
        .read_model()
        .halt(&stadium::halt::HaltScope::Source("human".into()));
    assert!(
        !halt.is_halted(),
        "STOP: the relaunch latched a halt: {halt:?}"
    );
    let after = root
        .read_model()
        .order(p.account, id)
        .unwrap_or_else(|| panic!("STOP: the relaunched root lost intent {id}"));
    assert_eq!(
        after.lifecycle.state,
        OrderState::Acked,
        "STOP: the relaunched order is not working: {}",
        taji_brokerage::number::masked(&format!("{after:?}"))
    );
    assert_eq!(
        after.lifecycle.order_id(),
        before.lifecycle.order_id(),
        "STOP: the relaunched order answers under another venue id"
    );
    assert!(
        root.read_model().open_orders(p.account).contains(&id),
        "STOP: the relaunched root does not list the order as working"
    );
    assert_eq!(
        root.read_model().fill_path(p.account),
        fills_before,
        "STOP: boot reconcile FABRICATED a fill on relaunch"
    );
    assert_eq!(
        position(&root, p.account, p.symbol),
        Decimal::ZERO,
        "STOP: boot reconcile invented a position on relaunch"
    );

    let outcome = root
        .cancel_as(
            &OrderSource::Human,
            p.account,
            id,
            "lifecycle drill step 4 cleanup",
        )
        .await
        .expect("the actor answered the cancel");
    assert_eq!(
        outcome,
        CancelOutcome::Canceled,
        "the relaunched order did not cancel, so the drill left a live order behind"
    );
    let view = until(&root, "the relaunched order to fold canceled", |r| {
        r.read_model()
            .order(p.account, id)
            .filter(|v| v.lifecycle.terminal_claim.is_some())
    })
    .await;
    assert_eq!(view.lifecycle.terminal_claim, Some(TerminalState::Canceled));
}

// ------------------------------------------------- the venue, read directly
//
// The fold is the authority for everything stadium journals. Leg linkage is
// NOT one of those things: a bracket/OCO child leg is minted by the venue,
// carries no `client_order_id` this adapter staked, and is deliberately never
// surfaced as an independent order (`taji-alpaca`'s `orders_impl` requests
// `nested=true` and maps only the top level). So the steps below read the
// FOLD where the fold speaks, and the VENUE where the fact is a venue fact.
//
// This is the prober's own seam, not a second adapter: read-only GETs, and
// the DELETEs that are a stop condition's cleanup.

const PAPER_BASE: &str = "https://paper-api.alpaca.markets";

struct Venue {
    http: reqwest::Client,
}

impl Venue {
    /// Built from the SAME `<state_dir>/.env` the arm's credential seam reads
    /// (`taji_trading::creds`: `ALPACA_API_KEY` / `ALPACA_API_SECRET`), through
    /// the symlink `link_operator_credential` already placed. Never the ambient
    /// process environment.
    fn open(state_dir: &Path) -> Venue {
        let contents = std::fs::read_to_string(state_dir.join(".env"))
            .expect("the drill symlinked the operator credential into its tempdir");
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

    /// The parent order of `intent_id`, read back by the coid this adapter
    /// staked (`taji-{intent_id}`) and then re-read by venue id with
    /// `nested=true` so the child legs come with it.
    async fn parent(&self, intent_id: Uuid) -> serde_json::Value {
        let (status, by_coid) = self
            .get(&format!(
                "/v2/orders:by_client_order_id?client_order_id=taji-{intent_id}"
            ))
            .await;
        assert_eq!(
            status, 200,
            "the venue does not hold an order under taji-{intent_id}: {by_coid}"
        );
        let id = by_coid["id"]
            .as_str()
            .expect("the venue order carries an id");
        self.order(id).await
    }

    async fn order(&self, order_id: &str) -> serde_json::Value {
        let (status, body) = self
            .get(&format!("/v2/orders/{order_id}?nested=true"))
            .await;
        assert_eq!(status, 200, "GET /v2/orders/{order_id}: {body}");
        body
    }

    /// `DELETE /v2/orders/{id}`. Used only as a stop condition's cleanup, so the
    /// status is RETURNED rather than asserted: a cleanup that
    /// panics hides the failure it was cleaning up after.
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

fn is_terminal_status(status: &str) -> bool {
    matches!(
        status,
        "canceled" | "cancelled" | "filled" | "expired" | "rejected"
    )
}

/// The legs the venue minted under a group parent, read out of `nested=true`.
fn legs_of(parent: &serde_json::Value) -> Vec<serde_json::Value> {
    parent["legs"].as_array().cloned().unwrap_or_default()
}

fn leg_id(leg: &serde_json::Value) -> &str {
    leg["id"].as_str().expect("a venue leg carries an id")
}

/// Poll one venue order until `f` holds. Returns `Err` with the last body read
/// rather than panicking, so each caller can run its own cleanup first.
async fn until_venue(
    venue: &Venue,
    order_id: &str,
    mut f: impl FnMut(&serde_json::Value) -> bool,
) -> Result<serde_json::Value, serde_json::Value> {
    let mut last = serde_json::Value::Null;
    for _ in 0..60 {
        last = venue.order(order_id).await;
        if f(&last) {
            return Ok(last);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(last)
}

/// A protective pair around `anchor`: take-profit `tp x anchor`, stop
/// `sl x anchor`, plain stop (no leg limit price).
fn pair_around(anchor: Decimal, tp: (i64, u32), sl: (i64, u32)) -> Tranche {
    Tranche {
        qty: dec(QTY, 0),
        take: Some(frac(anchor, tp)),
        stop: Stop {
            price: frac(anchor, sl),
            limit: None,
            adjust: None,
        },
        oca: OcaMode::default(),
    }
}

fn human(account: &str, kind: OrderKind, ref_price: Decimal) -> (HumanIntent, Uuid) {
    let intent = HumanOrder {
        hedge_ref: None,
        account: account.to_string(),
        kind,
        ref_price,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();
    let id = intent.intent_id();
    (intent, id)
}

/// Step 1b. THE `oco: true` measurement — paper only.
///
/// An OCO pair on the share step 1 just bought is LIVE at placement (no parent
/// fill to wait for), so cancel-one-reads-other-canceled is measurable in any
/// session. It must complete before step 3: while the OCO works, the share is
/// reserved and `qty_available` is 0 (measured 2026-09-01, HTTP 403 `40310000`).
///
/// What the FOLD proves: the intent was accepted and reached working, and the
/// cancel folded terminal. What only the VENUE can prove: `order_class` really
/// is `oco`, the pair really was minted as linked orders, and canceling one
/// really cancels the other. The second half is why this step reads raw REST.
async fn step_1b_oco_cancel_linkage(
    p: &Profile,
    root: &TradingRoot,
    venue: &Venue,
    opened: &OrderView,
) {
    let fill_px = opened.lifecycle.legs[p.symbol].avg_price();
    let (intent, id) = human(
        p.account,
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: p.symbol.to_string(),
            },
            side: Side::Sell,
            qty: dec(QTY, 0),
            entry: None,
            exits: vec![Tranche {
                qty: dec(QTY, 0),
                ..pair_around(fill_px, PROTECTIVE_TAKE_PROFIT_FRACTION, OCO_STOP_FRACTION)
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        fill_px,
    );
    let placed = root
        .place_working(intent)
        .await
        .expect("the actor answered the OCO");
    assert_accepted(&placed, "step 1b OCO");
    until(root, "the OCO to be reported working", |r| {
        r.read_model()
            .open_orders(p.account)
            .contains(&id)
            .then_some(())
    })
    .await;

    // The venue's own account of what it minted.
    let parent = venue.parent(id).await;
    assert_eq!(
        parent["order_class"].as_str(),
        Some("oco"),
        "STOP: the venue did not read this back as an OCO group: {parent}"
    );
    let legs = legs_of(&parent);
    assert!(
        !legs.is_empty(),
        "STOP: an OCO parent with no legs is not a pair: {parent}"
    );
    // With `nested=true` Alpaca returns the take-profit as the parent and the
    // stop-loss as its child, so the stop leg is found by TYPE rather than by
    // position — a positional read would silently pass if that ever inverted.
    let stop = legs
        .iter()
        .find(|l| l["type"].as_str().is_some_and(|t| t.starts_with("stop")))
        .unwrap_or_else(|| panic!("STOP: no stop leg under the OCO parent: {parent}"))
        .clone();
    let stop_id = leg_id(&stop).to_string();
    assert!(
        !is_terminal_status(stop["status"].as_str().unwrap_or_default()),
        "STOP: the OCO's stop leg was already terminal before the cancel: {stop}"
    );

    // Cancel the parent through the ordinary command path.
    let outcome = root
        .cancel_as(
            &OrderSource::Human,
            p.account,
            id,
            "lifecycle drill step 1b",
        )
        .await
        .expect("the actor answered the OCO cancel");
    assert_eq!(
        outcome,
        CancelOutcome::Canceled,
        "the OCO was priced to rest, so a cancel must win outright"
    );
    until(root, "the canceled OCO to fold terminal", |r| {
        r.read_model()
            .order(p.account, id)
            .filter(|v| v.lifecycle.terminal_claim.is_some())
    })
    .await;

    // THE measurement: the OTHER leg is canceled, and nothing but the venue can
    // say so.
    if let Err(last) = until_venue(venue, &stop_id, |o| {
        matches!(o["status"].as_str(), Some("canceled") | Some("cancelled"))
    })
    .await
    {
        // Cleanup FIRST — a failing drill must not leave a live protective on
        // the account — then fail with the venue's verbatim body.
        let cleanup = venue.cancel(&stop_id).await;
        panic!(
            "STOP: canceling the OCO parent did NOT cancel its stop leg \
             {stop_id}, so `oco: true` is NOT observed. Direct DELETE returned HTTP {cleanup}. The \
             leg, verbatim: {last}"
        );
    }
}

/// Step 2b. The standalone resting protectives, end to end — paper only.
///
/// Buy-side triggers priced far ABOVE the market, so both orders rest in any
/// session and neither reserves a share. This is the stop vocabulary through
/// the whole path — gate, adapter, venue, fold — where step 1b and 3b are about
/// the venue-resident GROUPS.
///
/// The session is `Regular` and must be: off it `validate()` refuses a stop,
/// the rule Alpaca's own measured words set; captured frames show a stop
/// resting with the market closed.
async fn step_2b_standalone_stops(p: &Profile, root: &TradingRoot) {
    let (symbol, ref_dollars) = PAPER_EQUITIES[1];
    let ref_price = dec(ref_dollars, 0);
    let trigger = frac(ref_price, PROTECTIVE_TRIGGER_FRACTION);
    let execs = [
        Exec::Stop(trigger),
        Exec::StopLimit {
            stop: trigger,
            limit: (trigger + dec(50, 2)).round_dp(2),
        },
    ];
    for exec in execs {
        let label = format!("{exec:?}");
        let (intent, id) = human(
            p.account,
            OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.to_string(),
                },
                side: Side::Buy,
                qty: dec(QTY, 0),
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            ref_price,
        );
        let placed = root
            .place_working(intent)
            .await
            .unwrap_or_else(|e| panic!("the actor answered {label}: {e}"));
        assert_accepted(&placed, &format!("step 2b {label}"));
        until(root, "the resting stop to be reported working", |r| {
            r.read_model()
                .open_orders(p.account)
                .contains(&id)
                .then_some(())
        })
        .await;

        let outcome = root
            .cancel_as(
                &OrderSource::Human,
                p.account,
                id,
                "lifecycle drill step 2b",
            )
            .await
            .unwrap_or_else(|e| panic!("the actor answered the {label} cancel: {e}"));
        assert_eq!(
            outcome,
            CancelOutcome::Canceled,
            "{label} was priced to rest, so a cancel must win outright"
        );
        let view = until(root, "the canceled stop to fold terminal", |r| {
            r.read_model()
                .order(p.account, id)
                .filter(|v| v.lifecycle.terminal_claim.is_some())
        })
        .await;
        assert_eq!(
            view.lifecycle.terminal_claim,
            Some(TerminalState::Canceled),
            "{label}"
        );
    }
}

/// Step 3b. Bracket acceptance + group-cancel — paper only, run FLAT.
///
/// The measurement is the SERIALIZATION: `order_class`, the nested
/// `take_profit`/`stop_loss` objects and their prices are fields no probe this
/// repo has ever sent, so "the venue accepts this body" is not established
/// anywhere until this step runs. The entry is a deeply non-marketable limit,
/// so the parent rests in every session and nothing fills.
///
/// **Honesty note, and it is the point of this comment.** Two things are
/// deliberately NOT measured here and nothing below asserts either direction:
/// (1) leg ACTIVATION on a parent fill — the exits do not become live until the
/// entry fills completely, and exercising that is outside this drill; (2) whether a
/// bracket parent can fill outside regular hours at all — brackets forbid
/// `extended_hours`. What the bracket group
/// needs is exactly what 1b and 3b do measure in any session: the construct is
/// accepted, and the group's cancel linkage fires.
async fn step_3b_bracket_group_cancel(p: &Profile, root: &TradingRoot, venue: &Venue) {
    let (intent, id) = human(p.account, bracket_kind(p), p.ref_price);
    let placed = root
        .place_working(intent)
        .await
        .expect("the actor answered the bracket");
    assert_accepted(&placed, "step 3b bracket");
    until(root, "the bracket to be reported working", |r| {
        r.read_model()
            .open_orders(p.account)
            .contains(&id)
            .then_some(())
    })
    .await;

    let parent = venue.parent(id).await;
    assert_eq!(
        parent["order_class"].as_str(),
        Some("bracket"),
        "STOP: the venue did not read this back as a bracket group: {parent}"
    );
    let legs = legs_of(&parent);
    assert_eq!(
        legs.len(),
        2,
        "STOP: a bracket is an entry plus exactly two exit legs; the venue minted {}: {parent}",
        legs.len()
    );
    let leg_ids: Vec<String> = legs.iter().map(|l| leg_id(l).to_string()).collect();

    let outcome = root
        .cancel_as(
            &OrderSource::Human,
            p.account,
            id,
            "lifecycle drill step 3b",
        )
        .await
        .expect("the actor answered the bracket cancel");
    assert_eq!(
        outcome,
        CancelOutcome::Canceled,
        "the bracket entry was priced to rest, so a cancel must win outright"
    );
    until(root, "the canceled bracket to fold terminal", |r| {
        r.read_model()
            .order(p.account, id)
            .filter(|v| v.lifecycle.terminal_claim.is_some())
    })
    .await;

    // Group-cancel linkage: canceling the parent cancels both exits.
    for leg in &leg_ids {
        if let Err(last) = until_venue(venue, leg, |o| {
            matches!(o["status"].as_str(), Some("canceled") | Some("cancelled"))
        })
        .await
        {
            let cleanup = venue.cancel(leg).await;
            panic!(
                "STOP: canceling the bracket parent did NOT cancel leg \
                 {leg}, so group-cancel linkage is NOT observed. Direct DELETE returned HTTP \
                 {cleanup}. The leg, verbatim: {last}"
            );
        }
    }
}

/// The bracket step 3b places.
fn protective_pair(p: &Profile) -> Tranche {
    pair_around(
        p.ref_price,
        PROTECTIVE_TAKE_PROFIT_FRACTION,
        BRACKET_STOP_FRACTION,
    )
}

fn bracket_kind(p: &Profile) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: p.symbol.to_string(),
        },
        side: Side::Buy,
        qty: dec(QTY, 0),
        entry: Some(Exec::Limit(frac(p.ref_price, RESTING_FRACTION))),
        exits: vec![Tranche {
            qty: dec(QTY, 0),
            ..protective_pair(p)
        }],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
}

// ---------------------------------------------------------------- the helpers

fn resting_intent(p: &Profile, slot: usize) -> (HumanIntent, Uuid) {
    let resting = &p.resting[slot];
    let intent = HumanOrder {
        hedge_ref: None,
        account: p.account.to_string(),
        kind: (resting.kind_of)(resting.ref_price),
        ref_price: resting.ref_price,
        ref_price_asof: taji_types::clock::now(),
    }
    .compose();
    let id = intent.intent_id();
    (intent, id)
}

fn assert_accepted(placed: &Placed, what: &str) {
    assert!(
        matches!(placed.outcome, SubmitOutcome::Accepted { intent_id } if intent_id == placed.intent_id),
        "{what} was not accepted: {:?}",
        placed.outcome
    );
}

fn position(root: &TradingRoot, account: &str, symbol: &str) -> Decimal {
    let key = Instrument::Equity {
        symbol: symbol.to_string(),
    };
    root.read_model()
        .positions(account)
        .into_iter()
        .find_map(|p| (p.instrument == key).then_some(p.qty))
        .unwrap_or(Decimal::ZERO)
}

/// The read model refolds off the append notification and reconcile runs on its
/// own cadence, so a query issued the instant a command returns may race both.
/// A bounded poll, never a fixed sleep.
async fn until<T>(
    root: &TradingRoot,
    what: &str,
    mut f: impl FnMut(&TradingRoot) -> Option<T>,
) -> T {
    for _ in 0..600 {
        if let Some(v) = f(root) {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out after 30s waiting for {what}");
}
