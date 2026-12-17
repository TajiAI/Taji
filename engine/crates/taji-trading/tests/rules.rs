//! The rules gate, on the `sim` arm and entirely in memory: a rule fire writes its
//! own event citing `definition@digest`, on the SAME account stream the book's
//! fills live on.
//!
//! Nothing here owns a feed or a clock. Every test hands the driver the fill or
//! the price and reads what landed in the journal.
//!
//! **What the `sim` arm serves, said once rather than implied per test.**
//! `SimBroker` rests a standalone `Exec::Stop` and holds a pair over a
//! held position but declares no resting protection, so most tests below
//! declare SUPERVISED-ONLY, the one these rules compose over. The two that reach the venue-resident
//! branch declare RESTING-ONLY to get there: one asserts the stop the sim now
//! rests, the other the gate's refusal — the composition and the journaling
//! are proven, the venue's protective linkage is the paper arm's and is
//! user-run.

use std::sync::Arc;
use std::time::Duration;

use rust_decimal::Decimal;
use stadium::actor::SubmitOutcome;
use stadium::event::{Event, EventKind};
use taji_brokerage::EquitySession;
use taji_brokerage::InstrumentClass;
use taji_brokerage::capabilities::{NativeBracket, ProtectionCapability, RestingProtective, Tri};
use taji_brokerage::fsm::{PlanBinding, PlanState};
use taji_brokerage::intent::{
    self, Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif,
};
use taji_brokerage::order::{ExitPlan, Leg, PlanAnchor, RuleRef, Tranche};
use taji_brokerage::residency::{PositionStructure, ResidencyCtx};
use taji_brokerage::rules::Rule;
use taji_trading::{
    AccountConfig, Arm, FireDetail, RuleFired, RulesDriver, TradingConfig, TradingRoot,
};
use uuid::Uuid;

/// A row id, as `<state_dir>/accounts/<id>.json` mints one.
const ACCOUNT: &str = "alpaca_paper_0000";
const SYMBOL: &str = "AAPL";

fn d(n: i64) -> Decimal {
    Decimal::new(n, 0)
}

fn config(dir: &std::path::Path) -> TradingConfig {
    TradingConfig {
        // The sim rests an equity order only where the hub streams one live.
        carry: Some(taji_trading::config::Carry::hub(
            taji_trading::hub::Hub::sourced(
                vec![(
                    taji_tradestation::provider(),
                    taji_trading::hub::fake::FakeStream::new() as _,
                )],
                vec![std::sync::Arc::new(
                    taji_tradestation::source::TradeStation::default(),
                )],
                tokio::runtime::Handle::current(),
                taji_trading::hub::store::Store::temp(),
            ),
        )),
        state_dir: dir.to_path_buf(),
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: ACCOUNT.to_string(),
            arm: Arm::Sim,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: Duration::from_secs(3600),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

/// A long 200-share plan: TP1 at 105, TP2 at 110, a runner, all over a stop at
/// 90. Breakeven's entry is 100, so the fire tightens 90 -> 100.
fn long_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(200) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(50), d(105), d(90)),
            Tranche::take("tp2", d(50), d(110), d(90)),
            Tranche::runner("run", d(100), d(90)),
        ],
    )
    .expect("the fixture conserves")
}

/// The SAME rail, drawn over an ORDER: three tranches, three entry slices, two
/// of them brackets carrying their own pair.
fn order_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(200) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(50), d(105), d(90)),
            Tranche::take("tp2", d(50), d(110), d(90)),
            Tranche::runner("run", d(100), d(90)),
        ],
    )
    .expect("the order-anchored fixture conserves")
}

fn plan_state() -> PlanState {
    plan_state_with(None)
}

/// The same 200-share POSITION plan, with the venue-minted group its tranches
/// sit in named. A Position-anchored plan carries no entry of its own -- the
/// shares are already held -- so a fixture that wants the pair-seat route hand-
/// binds one, which is exactly the shape a caller that placed the order itself
/// takes.
fn plan_state_with(entry: Option<(Uuid, Vec<String>)>) -> PlanState {
    let plan = long_plan();
    let binding = PlanBinding::mint(&plan, entry);
    PlanState::attach(plan, binding)
}

/// One acked entry holding every tranche that could take the single seat
/// depth 1 admits -- which tranche actually takes it is what the fire decides.
fn one_group(entry: Uuid) -> Option<(Uuid, Vec<String>)> {
    Some((entry, ["tp1", "tp2", "run"].map(str::to_string).to_vec()))
}

fn breakeven() -> Rule {
    Rule::breakeven_at(RuleRef("be".into()), "tp1", d(100))
}

fn trail() -> Rule {
    Rule::trail_after(RuleRef("tr".into()), "tp2", d(2)).expect("a positive offset trails")
}

/// Every protection fact defaults to `Unverified`, which the residency compile
/// reads as SUPERVISED-ONLY: no leg rests at the venue.
fn supervised_only() -> ProtectionCapability {
    ProtectionCapability::default()
}

/// A venue that declares it WILL hold a standalone resting protective. On the
/// `sim` arm this declaration is counterfactual and the test says so; it is how
/// the venue-resident branch is reached at all.
fn resting_only() -> ProtectionCapability {
    ProtectionCapability {
        resting_protective: RestingProtective::Yes,
        ..ProtectionCapability::default()
    }
}

/// A venue that seats ONE protective pair per position, at the venue, with
/// cancel-on-fill -- and refuses two protectives over the same shares, which is
/// what both wired equity venues declare.
fn native_pair() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(1),
        oco: true,
        duplicate_protective_ok: Tri::No,
        ..ProtectionCapability::default()
    }
}

fn ctx() -> ResidencyCtx {
    ResidencyCtx {
        class: InstrumentClass::Equity,
        structure: PositionStructure::SingleLeg,
        placement_et_min: None,
    }
}

fn driver(root: &Arc<TradingRoot>, cap: ProtectionCapability) -> RulesDriver {
    driver_with(root, cap, Tri::Unverified, None)
}

/// The same driver, with the two facts the replace route is adjudicated from
/// said out loud: what the venue declares about replacing, and which acked
/// intent holds the venue-minted group each pair seat would be moved through,
/// which rides the plan's own binding.
fn driver_with(
    root: &Arc<TradingRoot>,
    cap: ProtectionCapability,
    replace_support: Tri,
    entry: Option<(Uuid, Vec<String>)>,
) -> RulesDriver {
    let mut driver = RulesDriver::new(root, ACCOUNT, SYMBOL, cap, replace_support, ctx())
        .expect("the booted account has a handle");
    driver.arm_plan(plan_state_with(entry), vec![breakeven(), trail()]);
    driver
}

fn now() -> jiff::Timestamp {
    taji_types::clock::now()
}

async fn events(root: &TradingRoot) -> Vec<Event> {
    root.read_model()
        .events(ACCOUNT)
        .await
        .expect("the account stream reads")
}

/// Every `SeatDecision` row on the account stream, in commit order.
fn decisions(events: &[Event]) -> Vec<(OrderSource, String, String, FireDetail)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::SeatDecision {
                source,
                decision_id,
                decision,
                detail,
            } => Some((
                source.clone(),
                decision_id.clone(),
                decision.clone(),
                serde_json::from_value::<FireDetail>(detail.clone())
                    .expect("the detail deserializes into the producer's own struct"),
            )),
            _ => None,
        })
        .collect()
}

fn intents(events: &[Event]) -> Vec<&OrderIntent> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::IntentReceived { intent } => Some(intent),
            _ => None,
        })
        .collect()
}

fn target_intent(state: &PlanState, tranche: &str) -> Uuid {
    *state
        .binding
        .legs
        .get(&(tranche.to_string(), Leg::Take))
        .expect("the binding mints a target leg for every tranche that has one")
}

fn human_order() -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_types::ids::mint("intent"),
        account: ACCOUNT.to_string(),
        source: OrderSource::Human,
        ref_price: d(100),
        ref_price_asof: now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: SYMBOL.into(),
            },
            side: Side::Buy,
            qty: d(10),
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

// ── the breakeven rule ──────────────────────────────────────────────────────

#[tokio::test]
async fn a_breakeven_fire_writes_its_own_event_citing_definition_at_digest() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver(&root, supervised_only());
    let want_id = format!(
        "rule:breakeven:{}",
        target_intent(driver.plan().unwrap(), "tp1")
    );

    let fired = driver
        .on_target_fill("tp1", now())
        .await
        .expect("the fill was applied");
    assert_eq!(fired.len(), 1, "TP1's fill fires the breakeven: {fired:?}");

    let rows = events(&root).await;
    let rows = decisions(&rows);
    assert_eq!(rows.len(), 1, "exactly one decision row: {rows:?}");
    let (source, decision_id, decision, detail) = &rows[0];
    assert_eq!(*source, OrderSource::Exit(Box::new(OrderSource::Human)));
    assert_eq!(decision, "breakeven_fired");
    assert_eq!(*decision_id, want_id);
    assert_eq!(detail.trigger_tranche, "tp1");
    assert_eq!(detail.moved_to, d(100));
    assert_eq!(
        detail.definition,
        breakeven().definition.cite(),
        "the row cites the rule's own digest, reproducible from the rule"
    );
    assert!(
        detail.definition.starts_with("inline:breakeven@sha256:"),
        "the citation names the namespace it can actually prove: {}",
        detail.definition
    );
    assert_eq!(
        detail.definition.rsplit(':').next().unwrap().len(),
        64,
        "a sha256 renders as 64 hex characters: {}",
        detail.definition
    );
}

#[tokio::test]
async fn the_decision_row_and_the_books_rows_are_one_stream() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    root.handle(ACCOUNT)
        .unwrap()
        .submit(human_order())
        .await
        .expect("the actor answered");

    let mut driver = driver(&root, supervised_only());
    driver.on_target_fill("tp1", now()).await.expect("applied");

    let rows = events(&root).await;
    assert!(
        rows.iter().all(|e| e.stream_id == ACCOUNT),
        "one read, one stream"
    );
    assert_eq!(decisions(&rows).len(), 1, "the rule's act log is here");
    assert!(
        rows.iter()
            .any(|e| matches!(e.kind, EventKind::IntentReceived { .. }))
            && rows
                .iter()
                .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "and so is the book's, in the same substrate: {rows:#?}"
    );
}

#[tokio::test]
async fn re_delivering_the_same_fill_appends_no_second_decision_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver(&root, supervised_only());

    let first = driver.on_target_fill("tp1", now()).await.expect("applied");
    assert_eq!(first.len(), 1);
    let again = driver.on_target_fill("tp1", now()).await.expect("applied");
    assert!(
        again.is_empty(),
        "a fired breakeven is Done and emits nothing: {again:?}"
    );
    assert_eq!(
        decisions(&events(&root).await).len(),
        1,
        "one decision, one row"
    );
}

/// The structural half of the same property, reached past the book: a driver
/// that lost its memory (a crash, a relaunch) re-takes the decision, and the
/// journal's own `(source, decision:{stream}:{id})` key keeps one row.
#[tokio::test]
async fn a_refire_after_a_relaunch_dedupes_on_the_deterministic_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");

    let state = plan_state();
    let want_id = format!("rule:breakeven:{}", target_intent(&state, "tp1"));
    for _ in 0..2 {
        let mut driver = RulesDriver::new(
            &root,
            ACCOUNT,
            SYMBOL,
            supervised_only(),
            Tri::Unverified,
            ctx(),
        )
        .expect("handle");
        driver.arm_plan(state.clone(), vec![breakeven(), trail()]);
        driver.on_target_fill("tp1", now()).await.expect("applied");
    }

    let rows = events(&root).await;
    let rows = decisions(&rows);
    assert_eq!(rows.len(), 1, "the deterministic id deduped: {rows:?}");
    assert_eq!(rows[0].1, want_id);
}

// ── the trail rule ──────────────────────────────────────────────────────────

#[tokio::test]
async fn the_trail_writes_one_row_per_ratchet_step_and_none_for_a_retreat() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver(&root, supervised_only());
    let tp2 = target_intent(driver.plan().unwrap(), "tp2");

    let armed = driver.on_target_fill("tp2", now()).await.expect("applied");
    assert!(armed.is_empty(), "the fill activates; it does not price");

    assert_eq!(
        driver.on_tick(SYMBOL, d(110), now()).await.unwrap().len(),
        1
    );
    assert_eq!(
        driver.on_tick(SYMBOL, d(115), now()).await.unwrap().len(),
        1
    );
    assert!(
        driver
            .on_tick(SYMBOL, d(111), now())
            .await
            .unwrap()
            .is_empty(),
        "a retreat moves nothing and says nothing"
    );
    assert!(
        driver
            .on_tick("MSFT", d(200), now())
            .await
            .unwrap()
            .is_empty(),
        "a price for another symbol is not this driver's"
    );

    let rows = events(&root).await;
    let rows = decisions(&rows);
    assert_eq!(
        rows.iter()
            .map(|(_, id, decision, detail)| (id.clone(), decision.clone(), detail.moved_to))
            .collect::<Vec<_>>(),
        vec![
            (
                format!("rule:trail:{tp2}:108"),
                "trail_moved".into(),
                d(108)
            ),
            (
                format!("rule:trail:{tp2}:113"),
                "trail_moved".into(),
                d(113)
            ),
        ],
        "each ratchet step is its own fact, keyed by the price it reached"
    );
    assert_eq!(
        driver
            .plan()
            .unwrap()
            .plan
            .stop_lines()
            .first()
            .map(|l| l.price),
        Some(d(113)),
        "and the model carries the tightest stop"
    );
}

#[tokio::test]
async fn a_supervised_stop_move_places_no_venue_order_and_rebuilds_the_level_set() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver(&root, supervised_only());

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert!(
        fire.submitted.is_none() && fire.cancelled.is_none(),
        "no venue holds these legs, so no order and no cancel: {fire:?}"
    );
    assert!(fire.detail.replaced.is_empty());
    assert!(fire.pairs_unmoved.is_empty());
    assert_eq!(
        fire.supervised, 3,
        "TP2's two legs and the runner's stop, off the moved plan: {fire:?}"
    );
    assert!(
        intents(&events(&root).await).is_empty(),
        "a supervised stop move reaches no wire at all"
    );
}

// ── the venue-resident branch ───────────────────────────────────────────────

#[tokio::test]
async fn a_venue_resident_stop_is_replaced_through_the_existing_submit_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    // RESTING-ONLY is counterfactual on this arm; see the module doc.
    let mut driver = driver(&root, resting_only());

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert!(
        fire.cancelled.is_none(),
        "the first protective this driver places replaces nothing: {fire:?}"
    );
    let replaced = &fire.detail.replaced;
    assert!(
        !replaced.is_empty() && replaced.iter().all(|r| r.leg == Leg::Stop),
        "the resident stop moved, over the covered tranches: {replaced:?}"
    );
    let new_intent = replaced[0].new_intent;
    assert!(replaced.iter().all(|r| r.old_intent.is_none()));

    let rows = events(&root).await;
    let submitted = intents(&rows);
    assert_eq!(
        submitted.len(),
        1,
        "one replacement, one intent: {submitted:?}"
    );
    assert_eq!(submitted[0].intent_id, new_intent);
    assert_eq!(
        submitted[0].source,
        OrderSource::Exit(Box::new(OrderSource::Human))
    );
    assert_eq!(
        submitted[0].kind,
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: SYMBOL.into()
            },
            side: Side::Sell,
            qty: d(150),
            entry: Some(Exec::Stop(d(100))),
            exits: vec![],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None
        },
        "a long's protective sells, at the price the rule asked for, over the covered shares"
    );

    // The binding is re-pointed at the new order: a reprice is a new order.
    let state = driver.plan().unwrap();
    for r in replaced {
        assert_eq!(
            state.binding.legs.get(&(r.tranche.clone(), Leg::Stop)),
            Some(&new_intent)
        );
    }

    // The measured venue answer on this arm: the sim rests a standalone stop.
    assert!(
        matches!(
            fire.submitted.as_ref().expect("a submit was attempted"),
            Ok(SubmitOutcome::Accepted { intent_id }) if *intent_id == new_intent
        ),
        "the sim rests the stop: {:?}",
        fire.submitted
    );
}

/// A stop move is protective, so it survives a suspended plan — the disposition
/// `PlanAction::CancelSibling` already has.
#[tokio::test]
async fn a_fire_against_a_suspended_plan_still_moves_the_stop() {
    use taji_brokerage::fsm::{BasisCause, Standing};

    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = RulesDriver::new(
        &root,
        ACCOUNT,
        SYMBOL,
        supervised_only(),
        Tri::Unverified,
        ctx(),
    )
    .expect("handle");
    let mut suspended = plan_state();
    suspended.standing = Standing::Suspended(BasisCause::ExternalFill);
    driver.arm_plan(suspended, vec![breakeven(), trail()]);

    let fired: Vec<RuleFired> = driver.on_target_fill("tp1", now()).await.expect("applied");
    assert_eq!(fired.len(), 1, "a protective move is not new exposure");
    assert_eq!(
        driver
            .plan()
            .unwrap()
            .plan
            .stop_lines()
            .first()
            .map(|l| l.price),
        Some(d(100))
    );
}

// ── the replace route ───────────────────────────────────────────────────────
//
// What the `sim` arm can and cannot serve, said once: `SimBroker` declares
// `supports_replace: No` and the trait default refuses the verb, so no replace
// on this arm can come back `Replaced`. What IS provable here is everything
// above the wire -- which route the driver adjudicated, whether it issued the
// PATCH at all, what ask it journaled, and that a non-`Replaced` outcome leaves
// the residual loud. The venue half is the paper arm's and is run by hand.

/// The acked, still-working entry a pair seat is addressed through: a limit far
/// below the market, so the pass a write's answer triggers does not fill it,
/// holding one exit per tranche of [`one_group`] (`tp1`, `tp2`, the runner).
async fn working_entry(root: &TradingRoot) -> Uuid {
    let mut entry = human_order();
    if let OrderKind::Order {
        entry: exec, exits, ..
    } = &mut entry.kind
    {
        *exec = Some(Exec::Limit(d(1)));
        *exits = [(d(3), Some(d(105))), (d(3), Some(d(110))), (d(4), None)]
            .map(|(qty, take)| intent::Tranche {
                qty,
                take,
                stop: intent::Stop {
                    price: Decimal::new(5, 1),
                    limit: None,
                    adjust: None,
                },
                oca: intent::OcaMode::default(),
            })
            .to_vec();
    }
    let id = entry.intent_id;
    root.handle(ACCOUNT)
        .expect("the booted account has a handle")
        .submit_working(entry)
        .await
        .expect("the actor answered");
    id
}

#[allow(clippy::type_complexity)] // a test helper read once
fn replace_requests(events: &[Event]) -> Vec<(String, Option<Leg>, Option<Decimal>, Option<u32>)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ReplaceRequested {
                order_id,
                leg,
                stop_price,
                tranche,
                ..
            } => Some((order_id.clone(), *leg, *stop_price, *tranche)),
            _ => None,
        })
        .collect()
}

/// A venue that declares the verb, a pair seat whose stop moved, and an armed
/// entry to address: the driver issues ONE stop-only replace through the group's
/// entry intent, and the ask it journals is the price the model moved to.
#[tokio::test]
async fn a_native_pair_route_issues_one_stop_only_replace_through_the_armed_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let entry = working_entry(&root).await;
    let mut driver = driver_with(&root, native_pair(), Tri::Yes, one_group(entry));

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert_eq!(
        fire.pair_replaces.len(),
        1,
        "the adjudicated route was Native and one seat moved: {fire:?}"
    );
    assert_eq!(fire.pair_replaces[0].0, "tp2");
    assert!(
        fire.cancelled.is_none() && fire.submitted.is_none(),
        "a native move re-prices; it does not retract and re-place: {fire:?}"
    );

    let rows = events(&root).await;
    let asks = replace_requests(&rows);
    assert_eq!(asks.len(), 1, "one seat moved, one ask: {asks:?}");
    assert_eq!(
        (asks[0].1, asks[0].2),
        (Some(Leg::Stop), Some(d(100))),
        "prices only, the stop axis, at the price the model moved to"
    );

    // `SimBroker` declares `No` and the trait default refuses, so the ask cannot
    // come back `Replaced` here -- and the residual is loud about exactly that
    // rather than reporting a move that did not happen.
    assert_eq!(
        fire.pairs_unmoved,
        vec!["tp2".to_string()],
        "a non-Replaced outcome leaves the seat unmoved at the venue: {fire:?}"
    );
}

/// The venue says nothing about replacing. `Unverified` routes like `No` -- one
/// leg of a venue-minted group cannot be retracted without invoking the group's
/// own semantics -- so the seat is `Unmovable`, no wire is touched, and the
/// residual carries it.
#[tokio::test]
async fn an_unmovable_pair_seat_touches_no_wire_and_lands_in_the_residual() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let entry = working_entry(&root).await;
    let mut driver = driver_with(&root, native_pair(), Tri::Unverified, one_group(entry));

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert!(fire.pair_replaces.is_empty(), "nothing was asked: {fire:?}");
    assert!(fire.cancelled.is_none() && fire.submitted.is_none());
    assert_eq!(fire.pairs_unmoved, vec!["tp2".to_string()]);
    assert!(
        replace_requests(&events(&root).await).is_empty(),
        "an Unmovable seat reaches no wire at all"
    );
}

/// The verb is declared but the binding names no group for the seat that moved.
/// Honestly unroutable rather than guessed at: no ask, and the residual says so.
#[tokio::test]
async fn a_native_route_with_no_bound_entry_asks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver_with(&root, native_pair(), Tri::Yes, None);

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert!(fire.pair_replaces.is_empty());
    assert_eq!(fire.pairs_unmoved, vec!["tp2".to_string()]);
    assert!(replace_requests(&events(&root).await).is_empty());
}

/// THE COMPOSITE, the shape the plan tests consume: the plan is drawn over an
/// ORDER, so every target tranche sits in its own member of one multibracket
/// and the depth-1 declaration no longer caps the seating. TP1's fill moves
/// TP2's stop and the runner's: one PATCH per tranche, each naming its member.
#[tokio::test]
async fn a_multibracket_plan_patches_one_member_per_moved_tranche() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let entry = working_entry(&root).await;
    let plan = order_plan();
    let tranches: Vec<String> = plan.tranches.iter().map(|t| t.id.clone()).collect();
    let at = |id: &str| tranches.iter().position(|t| t == id).map(|i| i as u32);
    let (tp2, run) = (at("tp2"), at("run"));
    let mut driver = RulesDriver::new(&root, ACCOUNT, SYMBOL, native_pair(), Tri::Yes, ctx())
        .expect("the booted account has a handle");
    driver.arm_plan(
        PlanState::attach(
            plan.clone(),
            PlanBinding::mint(&plan, Some((entry, tranches.clone()))),
        ),
        vec![breakeven(), trail()],
    );

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert_eq!(
        fire.pair_replaces
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>(),
        vec!["tp2", "run"],
        "one row per seat that moved: {fire:?}"
    );

    let asks = replace_requests(&events(&root).await);
    assert_eq!(asks.len(), 2, "two seats, two asks: {asks:?}");
    for ask in &asks {
        assert_eq!((ask.1, ask.2), (Some(Leg::Stop), Some(d(100))));
    }
    assert_eq!(
        asks.iter().map(|a| a.3).collect::<Vec<_>>(),
        [tp2, run],
        "each ask names its tranche's member"
    );
    // `SimBroker` refuses the verb, so the ask cannot come back `Replaced` --
    // and the residual is per tranche rather than all-or-nothing.
    assert_eq!(
        fire.pairs_unmoved,
        vec!["tp2".to_string(), "run".to_string()]
    );
}

/// The degraded route: a resting-only venue that
/// declares nothing about replacing still retracts and re-places, mints a new
/// intent, and re-points the binding -- and records no native move.
#[tokio::test]
async fn a_degraded_resident_move_still_cancels_and_re_places() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut driver = driver_with(&root, resting_only(), Tri::Unverified, None);

    let fired = driver.on_target_fill("tp1", now()).await.expect("applied");
    let fire = &fired[0];
    assert!(
        fire.submitted.is_some(),
        "the degraded route places a fresh protective: {fire:?}"
    );
    assert!(fire.resident_replace.is_none(), "nothing was re-priced");
    assert!(
        !fire.detail.replaced.is_empty() && fire.detail.native_moves.is_empty(),
        "a retract-and-re-place is a Replacement row, not a native move: {fire:?}"
    );
}
