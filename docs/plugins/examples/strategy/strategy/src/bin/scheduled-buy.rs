//! `scheduled_buy`'s armed child, which Taji starts in the sandbox from the
//! bytes you armed. It declares the row's policy when seated, finishes any
//! decision a restart left, reads what the row stands on, follows its feed,
//! then reads one-minute bars of its symbol and steps its [`Plan`] on each
//! closed one: a sight, a decision and a limit buy when due, a reprice, a
//! cancel. A park waits for the step in progress; asks refused meanwhile are
//! tried again on the next bar. A feed the kernel refuses or ends is opened
//! again after [`backoff`], one log line an attempt.

#![forbid(unsafe_code)]

use serde_json::json;
use std::sync::{Arc, Mutex, PoisonError};
use strategy::{Bar, Fact, Plan, Step, TIMEFRAME, backoff, holds, limit_buy, policy};
use taji_sdk::Decimal;
use taji_sdk::automation::{BarsAsk, BarsLine, Decision, Error, Lane, Program};

type Shared = Arc<Mutex<Plan>>;

fn main() {
    let (lane, hello) = Program::new()
        .on_park(|park| eprintln!("scheduled-buy: parked for {} ms", park.deadline_ms))
        .on_seated(|t, _| {
            if let Err(e) = t.policy(&policy()) {
                eprintln!("scheduled-buy: its policy was not declared: {e}");
            }
        })
        .start();
    let at = hello.params["at"].as_i64().unwrap_or_default();
    let symbol = hello.params["symbol"].as_str().unwrap_or("SPY").to_owned();
    let plan: Shared = Arc::new(Mutex::new(Plan::new(at)));

    for d in lane.pending() {
        if let Err(e) = lane.turn(|t| {
            let d = t.decide(&d)?;
            d.unplaced().try_for_each(|i| t.place(i).map(drop))
        }) {
            eprintln!("scheduled-buy: decision {} left unplaced: {e}", d.id());
        }
    }
    match lane.turn(|t| t.facts()) {
        Ok(facts) if holds(&facts.positions, &symbol) => lock(&plan).done(),
        Ok(facts) => {
            if let Some(working) = facts.working.first() {
                lock(&plan).working(working);
            }
        }
        Err(e) => eprintln!("scheduled-buy: its facts were not read: {e}"),
    }

    let fed = (lane.clone(), plan.clone());
    std::thread::spawn(move || follow(&fed.0, &fed.1));
    let mut failures = 0u32;
    loop {
        let from = lock(&plan).from();
        let ask = BarsAsk::of(format!("equity:{symbol}"), TIMEFRAME).from(from);
        let why = match lane.bars(&ask) {
            Ok(bars) => {
                let mut why = "ended".to_owned();
                for line in bars {
                    match line {
                        BarsLine::Bar { bar, forming, .. } => {
                            if let (false, Some(bar)) = (forming, Bar::of(&bar))
                                && bar.t >= from
                            {
                                failures = 0;
                                step(&lane, &plan, &symbol, at, bar);
                            }
                        }
                        BarsLine::State { state, why: said } => why = format!("{state:?}: {said}"),
                    }
                    if lock(&plan).is_done() {
                        break;
                    }
                }
                why
            }
            Err(e) => format!("refused: {e}"),
        };
        if lock(&plan).is_done() {
            break;
        }
        let wait = backoff(failures);
        eprintln!("scheduled-buy: bars {why}; open again in {wait:?}");
        std::thread::sleep(wait);
        failures = failures.saturating_add(1);
    }
    // Done: it idles, since an exit would be counted and restarted; Taji ends it.
    loop {
        std::thread::park();
    }
}

/// The row's own facts, each told to the plan, the feed opened again after
/// the kernel ends it.
fn follow(lane: &Lane, plan: &Shared) -> ! {
    let mut failures = 0u32;
    loop {
        let why = match lane.feed() {
            Ok(mut feed) => {
                (&mut feed).for_each(|fed| {
                    failures = 0;
                    lock(plan).fact(&Fact::of(&fed.fact));
                });
                feed.ended().map_or("ended".to_owned(), ToString::to_string)
            }
            Err(e) => format!("refused: {e}"),
        };
        let wait = backoff(failures);
        eprintln!("scheduled-buy: feed {why}; open again in {wait:?}");
        std::thread::sleep(wait);
        failures = failures.saturating_add(1);
    }
}

/// A closed bar steps the plan.
fn step(lane: &Lane, plan: &Shared, symbol: &str, at: i64, bar: Bar) {
    let next = lock(plan).bar(bar);
    let intent = lock(plan).intent().map(str::to_owned);
    let done = match (next, intent) {
        (Step::Wait, _) => return,
        (Step::Buy(price), _) => buy(lane, plan, symbol, at, price),
        (Step::Reprice(price), Some(intent)) => {
            lane.turn(|t| t.reprice(&intent, None, price)).map(drop)
        }
        (Step::Cancel, Some(intent)) => lane.turn(|t| t.cancel(&intent)).map(|_| lock(plan).done()),
        (Step::Reprice(_) | Step::Cancel, None) => Ok(()),
    };
    if let Err(e) = done {
        eprintln!("scheduled-buy: {next:?} refused: {e}");
    }
}

/// The due buy: a sight first, then one decision a schedule (`buy-<at>`),
/// placed unless the account already holds `symbol`.
fn buy(lane: &Lane, plan: &Shared, symbol: &str, at: i64, price: Decimal) -> Result<(), Error> {
    let id = format!("buy-{at}");
    let decision = (lane.pending().into_iter().find(|d| d.id() == id)).unwrap_or_else(|| {
        Decision::new(&id, "buy")
            .detail(json!({ "close": price, "at": at }))
            .order(limit_buy(symbol, price))
    });
    let placed = lane.turn(|t| {
        if holds(&t.sight()?.positions, symbol) {
            return Ok(None);
        }
        let d = t.decide(&decision)?;
        for intent in d.unplaced() {
            t.place(intent)?;
        }
        Ok(Some(d.intents()[0].id().to_owned()))
    });
    match placed {
        Ok(Some(intent)) => lock(plan).working(&intent),
        // Held already, or decided by an earlier run under other intents: this schedule is spent.
        Ok(None) | Err(Error::Decision(_)) => lock(plan).done(),
        Err(e) => return Err(e),
    }
    Ok(())
}

fn lock(plan: &Shared) -> std::sync::MutexGuard<'_, Plan> {
    plan.lock().unwrap_or_else(PoisonError::into_inner)
}
