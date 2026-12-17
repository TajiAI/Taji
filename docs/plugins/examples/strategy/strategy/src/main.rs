//! The plugin's process, from Taji's start (`start = "boot"`): `strategy/propose`
//! checks and proposes the desk's two strategies, `strategy/buy` trades the
//! `on_call` row it runs itself, and `strategy/hold` and `release` hold and
//! release either row as this plugin. It declares each of its rows' policy when
//! Taji seats it.

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use strategy::{Bar, ON_CALL, ON_CALL_SYMBOL, SIM, TIMEFRAME, limit_buy, policy, proposals};
use taji_sdk::automation::{BarsAsk, BarsLine, Decision, Error};
use taji_sdk::{Call, Cx, Refusal, serve};

fn main() {
    serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("desk/{desk}/strategy/propose", propose)
            .verb("desk/{desk}/strategy/buy", buy)
            .verb("desk/{desk}/strategy/hold", |cx, call| {
                let reason = text(&call, "reason")?;
                cx.hold(&row(&call, &text(&call, "name")?), &reason)
                    .map_err(refused)
            })
            .verb("desk/{desk}/strategy/release", |cx, call| {
                let released = cx.release(&row(&call, &text(&call, "name")?));
                Ok(json!({ "released": released.map_err(refused)? }))
            })
            .on_seated(|t, _| {
                if let Err(e) = t.policy(&policy()) {
                    eprintln!("strategy: its policy was not declared: {e}");
                }
            })
            .on_park(|park| eprintln!("strategy: {:?} parked", park.automation));
    })
}

/// Each row checked, then proposed where nothing would refuse its arm.
fn propose(cx: &Cx, call: Call) -> Result<Value, Refusal> {
    let at = (call.args.get("at").and_then(Value::as_i64))
        .ok_or_else(|| Refusal::new(400, "bad_args", "`at` is UTC seconds"))?;
    let account = call
        .args
        .get("account")
        .and_then(Value::as_str)
        .unwrap_or(SIM);
    let mut rows = Vec::new();
    for proposal in proposals(&desk(&call), account, at) {
        let refusals = cx.check(&proposal).map_err(refused)?;
        rows.push(if refusals.is_empty() {
            let proposed = cx.propose(&proposal).map_err(refused)?;
            json!({ "name": proposal.name, "key": proposed.key, "digest": proposed.digest })
        } else {
            let refusals: Vec<Value> = (refusals.iter())
                .map(|r| json!({ "error": r.error, "reason": r.reason }))
                .collect();
            json!({ "name": proposal.name, "refusals": refusals })
        });
    }
    Ok(json!({ "rows": rows }))
}

/// One QQQ share bought by the armed `on_call` row at the close of the newest
/// closed one-minute bar from `from`, read through the row's own `bars`.
fn buy(cx: &Cx, call: Call) -> Result<Value, Refusal> {
    let lane = cx.automation(&row(&call, ON_CALL));
    let from = (call.args.get("from").and_then(Value::as_i64))
        .ok_or_else(|| Refusal::new(400, "bad_args", "`from` is UTC seconds"))?;
    let ask = BarsAsk::of(format!("equity:{ON_CALL_SYMBOL}"), TIMEFRAME).from(from);
    let mut why = "its bars ended".to_owned();
    let mut last = None;
    // Its stored bars come first, oldest first; the first state line ends them.
    for line in lane.bars(&ask).map_err(refused)? {
        match line {
            BarsLine::Bar { bar, forming, .. } => {
                if !forming {
                    last = Bar::of(&bar).or(last);
                }
            }
            BarsLine::State { why: said, .. } => {
                why = said;
                break;
            }
        }
    }
    let last = last.ok_or_else(|| {
        Refusal::new(503, "no_bars", format!("no bar of {ON_CALL_SYMBOL}: {why}"))
    })?;
    // One decision a bar: a second call in the same minute is the kernel's 409 `decision`.
    let decision = Decision::new(format!("buy-{}", last.t), "buy")
        .detail(json!({ "close": last.close }))
        .order(limit_buy(ON_CALL_SYMBOL, last.close));
    let placed = lane
        .turn(|t| t.place(&t.decide(&decision)?.intents()[0]))
        .map_err(refused)?;
    Ok(json!({ "intent": placed.intent_id, "outcome": format!("{:?}", placed.outcome) }))
}

fn desk(call: &Call) -> String {
    (call.bindings.get("desk").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// `name` on the call's desk, as an ask names its strategy.
fn row(call: &Call, name: &str) -> String {
    format!("{}/{name}", desk(call))
}

fn text(call: &Call, name: &str) -> Result<String, Refusal> {
    (call.args.get(name).and_then(Value::as_str))
        .map(str::to_owned)
        .ok_or_else(|| Refusal::new(400, "bad_args", format!("`{name}` is a string")))
}

fn refused(e: Error) -> Refusal {
    e.refusal().clone()
}
