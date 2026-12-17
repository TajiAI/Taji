//! One order's whole life, driven the way the app drives it, with no
//! agent process, no agent runtime type, and no credentials.
//!
//! The manual path is the speed floor: it must work when nothing else is
//! running. This test boots the real trading root on the sim arm into a
//! temporary state dir, drives the model the way the wire's routes do, and
//! reads the order back through the same fold the chart lines are built from.
//! Its second act does the same for an order the agent proposed and the human
//! approved — still no agent process, because a proposal is data and the click
//! is what sends it. Its third is the exit plan: the ticket's stop and targets
//! become the plan when the entry fills, and the confirm refuses the legs only
//! Taji would hold, which the window has no control to accept. Its fourth is
//! the market path: the order that opens a position, and the one that closes
//! it. Its fifth is the reprice: a working line moved by the venue's native
//! replace — the same intent at the new price.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use taji::trading::TradingState;
use taji::trading::objects::EchoChip;
use taji::trading::objects::OrderLine;
use taji_brokerage::intent::{OrderSource, Side};
use taji_brokerage::order::Leg;
use taji_trading::{Actor, Draft, LineState, ModelEvent, SymbolView, TradingModel};
use taji_types::DeskId;

const SYMBOL: &str = "AMD";

/// `SYMBOL` as the item a chart binding holds.
fn item() -> taji_brokerage::Subject {
    format!("equity:{SYMBOL}").parse().unwrap()
}
const SPOT: f64 = 213.10;
/// Below spot with a long armed — the quadrant that infers a resting limit.
const RESTING: f64 = 205.00;
/// The exit plan the ticket carries: where the trade is wrong, and the two
/// prices it is right at.
const STOP: f64 = 211.85;
const TP1: f64 = 214.20;
const TP2: f64 = 215.50;
/// Generous: the sim arm answers in milliseconds; this only bounds a hang.
const SETTLE: Duration = Duration::from_secs(10);

fn dec(price: f64) -> Decimal {
    Decimal::try_from(price)
        .expect("a representable price")
        .round_dp(2)
}

/// The seated model, as the wire's routes reach it.
fn model(state: &TradingState) -> TradingModel {
    state.book_model().expect("the model").clone()
}

/// Stage `draft` and arm it: the ticket's `Send`, awaited.
fn send(state: &mut TradingState, handle: &tokio::runtime::Handle, draft: Draft) {
    let model = model(state);
    model.stage(draft).expect("the draft seats");
    handle
        .block_on(model.place(false))
        .expect("the draft is placed");
}

/// Cancel every working order on `SYMBOL`, awaited.
fn cancel_all(state: &TradingState, handle: &tokio::runtime::Handle) -> usize {
    handle.block_on(model(state).cancel_working(SYMBOL))
}

/// Poll the fold until `f` accepts it. The read model refolds on its own task,
/// so a state read straight after a command may be one refold behind.
fn settle(
    state: &mut TradingState,
    desk_id: DeskId,
    what: &str,
    f: impl Fn(&SymbolView) -> bool,
) -> SymbolView {
    let deadline = Instant::now() + SETTLE;
    loop {
        state.rebuild(SYMBOL, desk_id, Some(SPOT));
        let view = model(state).symbol(SYMBOL);
        if f(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {view:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Poll the model's plan until `f` accepts it. Arming is a spawn, as every verb
/// that touches the venue is, so the plan the confirm asked for lands a beat
/// after the call returns.
fn settle_plan(
    state: &TradingState,
    what: &str,
    f: impl Fn(&taji_trading::Plan) -> bool,
) -> taji_trading::Plan {
    let deadline = Instant::now() + SETTLE;
    loop {
        if let Some(plan) = state.plan(SYMBOL).filter(&f) {
            return plan;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            state.plan(SYMBOL)
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// What the venue said, queued the way `bridge::boot`'s sink queues it for the
/// kernel loop.
type Answers = Arc<Mutex<Vec<ModelEvent>>>;

/// Drain the venue's answers into the state and refold, exactly as the loop's
/// `UserEvent::Trading` arm does.
fn pump(state: &mut TradingState, answers: &Answers, desk_id: DeskId) {
    let drained = std::mem::take(&mut *answers.lock().expect("the answer queue"));
    for event in &drained {
        state.on_event(event);
    }
    state.rebuild(SYMBOL, desk_id, Some(SPOT));
}

/// The receipts drawn on `SYMBOL` right now — one at most, by construction.
fn receipts(state: &TradingState) -> Vec<String> {
    state
        .objects
        .get(SYMBOL)
        .into_iter()
        .flat_map(|s| s.objects.values())
        .filter_map(|o| o.as_any().downcast_ref::<EchoChip>())
        .map(|chip| chip.text.clone())
        .collect()
}

/// Pump until the chart carries a receipt beginning `word`.
fn settle_receipt(state: &mut TradingState, answers: &Answers, desk_id: DeskId, word: &str) {
    let deadline = Instant::now() + SETTLE;
    loop {
        pump(state, answers, desk_id);
        let drawn = receipts(state);
        if drawn.iter().any(|t| t.starts_with(word)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the {word} receipt, drawn: {drawn:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The reprice the wire's `orders/reprice` makes, awaited.
fn reprice(
    state: &TradingState,
    handle: &tokio::runtime::Handle,
    intent_id: uuid::Uuid,
    price: f64,
) {
    let model = state.book_model().expect("the model");
    handle
        .block_on(model.reprice(intent_id, None, dec(price), false, Actor::Human))
        .expect("the reprice is answered");
}

/// The order lines the chart holds for `SYMBOL`, as of the caller's last
/// rebuild. What a trader would see, not what the fold says.
fn order_lines(state: &TradingState) -> Vec<OrderLine> {
    state
        .objects
        .get(SYMBOL)
        .expect("the symbol's objects")
        .objects
        .values()
        .filter_map(|o| o.as_any().downcast_ref::<OrderLine>())
        .cloned()
        .collect()
}

#[test]
fn the_manual_order_and_the_approved_proposal_both_reach_the_sim_arm() {
    let dir = tempfile::tempdir().expect("a temp state dir");
    // The app's state root, redirected so the test never writes the real one.
    // SAFETY: this binary's other two tests only read source files, so no other thread reads the environment.
    unsafe { std::env::set_var("TAJI_STATE_DIR", dir.path()) };

    // The same runtime shape `main()` builds.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let handle = rt.handle().clone();
    let desk_id = DeskId::new();

    // The app hears every venue answer on this channel; the test holds the
    // same queue and pumps it by hand.
    let answers: Answers = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::clone(&answers);
    // The kernel loop takes each wake; the test takes them by hand.
    let (wake, woken) = std::sync::mpsc::channel();
    // The manual path, not where a price comes from: the sim prices nothing,
    // so a Market fills at the `ref_price` the test marks, `SPOT`.
    taji_trading::config::unprice_sims();
    let mut state = TradingState::boot(
        &handle,
        move |event| {
            queue.lock().expect("the answer queue").push(event);
        },
        // The hub the exit plan and the reads stream from.
        Some(taji_trading::hub::Hub::sourced(
            vec![(
                taji_tradestation::provider(),
                taji_trading::hub::fake::FakeStream::new() as _,
            )],
            vec![Arc::new(taji_tradestation::source::TradeStation::default())],
            handle.clone(),
            taji_trading::hub::store::Store::temp(),
        )),
        taji_trading::hub::Vendors::builtin(),
        taji::strategies::Strategies::empty(),
        move |woke| {
            let _ = wake.send(woke);
        },
    );
    while !state.woke(
        woken.recv_timeout(SETTLE).expect("the boot lands"),
        &handle,
        |_| {},
    ) {}
    assert!(
        state.bridge.is_some(),
        "the sim arm boots with no credentials, no network and no agent"
    );

    // The kernel marks the model from the pane's last bar before any order.
    state.mark(SYMBOL, SPOT, taji_types::clock::now());

    // A long staged below spot is a resting limit, sized to the clip.
    let model = model(&state);
    model
        .stage(Draft::human(item(), dec(RESTING), dec(SPOT), Side::Buy))
        .expect("the draft seats");
    let staged = state.draft().expect("the stage seated one order");
    assert_eq!(
        staged.qty,
        Decimal::new(100, 0),
        "the clip, unclamped at flat"
    );
    assert_eq!(staged.actor, Actor::Human, "a human draft composes Human");

    // `Send` arms it.
    handle
        .block_on(model.place(false))
        .expect("the staged order is placed");

    let view = settle(&mut state, desk_id, "the order to rest at the venue", |v| {
        v.orders
            .iter()
            .any(|o| matches!(o.state, LineState::Working))
    });
    let working = view
        .orders
        .iter()
        .find(|o| matches!(o.state, LineState::Working))
        .expect("the working order");
    assert_eq!(working.qty, Decimal::new(100, 0));
    assert_eq!(
        working.price,
        dec(RESTING),
        "the line rests at the price the stage named"
    );

    // Cancel every working order.
    assert_eq!(cancel_all(&state, &handle), 1);
    let view = settle(&mut state, desk_id, "the order to reach terminal", |v| {
        v.orders.is_empty()
    });
    assert!(
        view.position_qty.is_zero(),
        "a cancelled order fills nothing"
    );

    // Act two — the same life, for an order the agent proposed and the human
    // approved. Still no agent process: the proposal is data, and the click is
    // what sends it.
    let mut draft = Draft::human(item(), dec(RESTING), dec(SPOT), Side::Buy);
    draft.actor = Actor::Agent {
        session_id: "sess-e7".to_string(),
        rationale: "third test of this shelf; the prior two held".to_string(),
    };
    model.stage(draft).expect("the proposal seats a draft");
    state.rebuild(SYMBOL, desk_id, Some(SPOT));

    assert_eq!(
        model
            .draft_intent()
            .expect("the intent the face shows is the intent the click arms")
            .intent()
            .source,
        OrderSource::Agent(taji_trading::AGENT_SOURCE.to_string()),
        "an approved proposal routes as the ONE fixed agent source"
    );
    handle
        .block_on(model.place(false))
        .expect("the ticket's Send arms the seated draft");

    let view = settle(&mut state, desk_id, "the agent order to rest", |v| {
        v.orders
            .iter()
            .any(|o| matches!(o.state, LineState::Working))
    });
    assert_eq!(view.orders.len(), 1, "one order, agent-sourced");
    assert_eq!(cancel_all(&state, &handle), 1);
    settle(&mut state, desk_id, "the book to go flat again", |v| {
        v.orders.is_empty() && v.position_qty.is_zero()
    });

    // Act three — the exit plan. The ticket's pairs ride the draft, the entry
    // fills, and they become the plan over the shares it bought.
    let mut draft = Draft::human(item(), dec(SPOT), dec(SPOT), Side::Buy);
    draft.pairs = taji_trading::ladder(dec(STOP), &[dec(TP1), dec(TP2)], true);
    model
        .stage(draft)
        .expect("the ticket's bracket seats with the draft");

    // The market order is the only entry that can fill: a sim limit never does
    // — the sim has no quote plane to be marketable against — so the plan needs
    // this one to have a FILL to be written over.
    let clip = taji_trading::clip(&format!("equity:{SYMBOL}").parse().unwrap());
    handle
        .block_on(model.place_at_market(&item(), Side::Buy, clip, false))
        .expect("the market order is placed");
    let view = settle(&mut state, desk_id, "the entry to fill", |v| {
        v.position_qty == clip
    });
    assert_eq!(view.basis, Some(dec(SPOT)), "filled at the price it saw");

    // The fill is what the seeded pairs were for.
    let plan = settle_plan(&state, "the fill to open the plan", |_| true);
    assert!(!plan.armed, "writing a plan arms nothing");
    assert_eq!(plan.plan.anchor.qty(), clip, "written over the shares held");
    assert_eq!(plan.plan.rail().len(), 3, "two targets and the runner");
    assert_eq!(
        plan.plan.rail().iter().map(|t| t.qty).sum::<Decimal>(),
        clip,
        "the tranches sum to the position"
    );
    let legs = plan.legs();
    assert_eq!(
        legs.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(),
        vec!["TP1", "SL1", "TP2", "SL2", "SL3"]
    );
    assert_eq!(
        legs[0].price,
        dec(TP1),
        "the ticket's own target, not a default"
    );
    assert!(
        legs.iter()
            .filter(|l| l.leg == Leg::Stop)
            .all(|l| l.price == dec(STOP)),
        "and each pair's own stop, the ticket's: {legs:?}"
    );
    assert!(
        legs.iter().all(|l| l.state == LineState::Draft),
        "nothing has left the app yet: {legs:?}"
    );

    // The one confirm. The sim holds one pair over a held position, so the
    // rest would be Taji's to hold, and the window states no opt-in: nothing
    // arms, and the plan says why.
    let _ = handle.block_on(model.arm_plan(SYMBOL, false, false));
    let deadline = Instant::now() + SETTLE;
    let refused = loop {
        let heard = answers
            .lock()
            .expect("the answer queue")
            .iter()
            .find_map(|e| match e {
                ModelEvent::Failed { path, err }
                    if path.ends_with(&format!("/plans/equity:{SYMBOL}")) =>
                {
                    Some(err.clone())
                }
                _ => None,
            });
        if let Some(err) = heard {
            break err;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the refusal"
        );
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(refused.contains("held: true"), "{refused}");
    assert!(
        !state.plan(SYMBOL).expect("the plan").armed,
        "nothing armed"
    );
    assert!(model.discard_plan(SYMBOL).unwrap(), "the draft plan drops");

    // Act four — the close. There is no verb that reads a net and closes it, so
    // the shares go out the way they came in: an order on the opposing side,
    // through the same market path.
    let held = model.symbol(SYMBOL).position_qty;
    handle
        .block_on(model.place_at_market(&item(), Side::Sell, held, false))
        .expect("the opposing order is placed");
    settle(&mut state, desk_id, "the opposing order to close it", |v| {
        v.position_qty.is_zero()
    });

    // Act five — the reprice. A working line is repriced at the venue — one
    // native replace on the sim's Limit, cancel + place on its Stop.
    send(
        &mut state,
        &handle,
        Draft::human(item(), dec(RESTING), dec(SPOT), Side::Buy),
    );
    let view = settle(
        &mut state,
        desk_id,
        "the line to rest before the reprice",
        |v| {
            v.orders
                .iter()
                .any(|o| matches!(o.state, LineState::Working))
        },
    );
    let row = view
        .orders
        .iter()
        .find(|o| matches!(o.state, LineState::Working))
        .expect("the working order")
        .clone();

    // The release is the money. The sim declares a native replace for an equity
    // Limit, so the ask is ONE PATCH on the same intent, and the line is drawn
    // PENDING at the asked price until the fold rests a row there.
    reprice(&state, &handle, row.intent_id, RESTING + 1.0);
    state.rebuild(SYMBOL, desk_id, Some(SPOT));
    let rested = model
        .symbol(SYMBOL)
        .orders
        .iter()
        .any(|o| o.intent_id == row.intent_id && o.price == dec(RESTING + 1.0));
    let receipt = order_lines(&state)
        .into_iter()
        .find(|line| line.intent_id == Some(row.intent_id))
        .expect("the repriced line");
    assert!(
        (receipt.price - (RESTING + 1.0)).abs() < 0.005,
        "the receipt is drawn where the hand asked, got {}",
        receipt.price
    );
    if rested {
        assert!(
            matches!(receipt.state, LineState::Working),
            "the fold already rests the row, so the line is WORKING there"
        );
    } else {
        assert!(
            matches!(receipt.state, LineState::Pending),
            "the venue is still out, so the line is PENDING there, got {:?}",
            receipt.state
        );
    }
    settle(&mut state, desk_id, "the native replace", |v| {
        v.orders.len() == 1
            && v.orders[0].intent_id == row.intent_id
            && matches!(v.orders[0].state, LineState::Working)
            && v.orders[0].price == dec(RESTING + 1.0)
    });
    state.rebuild(SYMBOL, desk_id, Some(SPOT));
    let drawn = order_lines(&state);
    assert_eq!(drawn.len(), 1, "one line, the same one: {drawn:?}");
    assert!(
        matches!(drawn[0].state, LineState::Working) && drawn[0].intent_id == Some(row.intent_id),
        "the same intent rests at the new price — no second order was minted: {drawn:?}"
    );

    // The other route — cancel + place — is tested in `taji-trading`, against
    // a double that refuses the PATCH.
    assert_eq!(cancel_all(&state, &handle), 1);
    settle(
        &mut state,
        desk_id,
        "the book to go flat after the reprice",
        |v| v.orders.is_empty() && v.position_qty.is_zero(),
    );

    // Act six — the receipt. Every venue answer says so on the chart for two
    // seconds. The app draws it from the events the bridge posts, so this act
    // drives the same pump the kernel loop runs.
    pump(&mut state, &answers, desk_id);
    send(
        &mut state,
        &handle,
        Draft::human(item(), dec(RESTING), dec(SPOT), Side::Buy),
    );
    settle_receipt(&mut state, &answers, desk_id, "PLACED");

    let view = settle(
        &mut state,
        desk_id,
        "the order to rest for the reprice",
        |v| {
            v.orders
                .iter()
                .any(|o| matches!(o.state, LineState::Working))
        },
    );
    let row = view
        .orders
        .iter()
        .find(|o| matches!(o.state, LineState::Working))
        .expect("the working order")
        .clone();
    reprice(&state, &handle, row.intent_id, RESTING + 1.0);
    settle_receipt(&mut state, &answers, desk_id, "REPRICED");

    assert_eq!(cancel_all(&state, &handle), 1);
    settle(&mut state, desk_id, "the book to go flat once more", |v| {
        v.orders.is_empty() && v.position_qty.is_zero()
    });
}

/// The compile-time edge the manual path must not have: the agent runtime's
/// crates and the wire types that would drag them in. `Actor::Agent` is not one
/// — it is a session id and a rationale the agent's draft carries, plain data
/// with no edge behind it, and the ticket needs it to say who drafted the
/// order it is about to send.
const AGENT_RUNTIME: &[&str] = &["taji_pane_layout", "taji-pane-layout"];

/// The module that makes trading work must not name the agent runtime: the
/// manual path is the floor, and a compile-time edge to the agent would make it
/// a ceiling. Same technique as `taji-trading/tests/dependency_audit.rs`.
#[test]
fn the_trading_module_never_names_the_agent_runtime() {
    let dir = Path::new(concat!(
        env!("TAJI_CHECKOUT"),
        "/engine/crates/taji/src/trading"
    ));
    let mut hits = Vec::new();
    for entry in std::fs::read_dir(dir).expect("the trading module directory") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable source file");
        for (n, line) in text.lines().enumerate() {
            if let Some(name) = AGENT_RUNTIME.iter().find(|n| line.contains(**n)) {
                hits.push(format!("{}:{}: {name} in {line}", path.display(), n + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the agent runtime must not be named under src/trading:\n{}",
        hits.join("\n")
    );
}

/// The guard on the guard: the deny-list still matches something.
#[test]
fn the_agent_runtime_deny_list_still_matches() {
    let violation = "use taji_pane_layout::Desks;";
    assert!(AGENT_RUNTIME.iter().any(|n| violation.contains(n)));
}
