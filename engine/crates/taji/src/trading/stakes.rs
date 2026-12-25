//! What an act a person lets through puts at stake, in their words: the act's
//! verb, one sentence with its dollars, share of buying power, stops and risk,
//! and kernel-labelled rows. Every approval and the chat's permission prompt
//! for a Taji tool that reaches a venue carry one; a client draws it verbatim
//! (0001).

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::intent::{Exec, NetPrice, OrderKind, Side};
use taji_brokerage::{InstrumentClass, Money};
use taji_trading::{buying_power_of, funds_pct};

use super::ticket::{px, shares, side, usd, words};

/// The side of the account an act acts on, as a strategy's row names it.
pub type StakeSide = crate::strategies::registry::Side;

/// What an act puts at stake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stakes {
    /// The act's own verb in the imperative, sentence case: the card's title and its approve button (`Place order`, `Arm strategy`).
    pub verb: String,
    /// The stakes in one sentence (`Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.8% of buying power · no stop`); never a handle, route or id.
    pub sentence: String,
    /// The side of the account it acts on; `null` for an act on no account (a link, a setting, an agent).
    pub side: Option<StakeSide>,
    /// Whether approving it lets something keep acting without asking again: a strategy's arm or resume, a row's auto-routing.
    pub standing: bool,
    /// The order's size in dollars, a strategy's cap; `null` for any other act and where Taji knows no price or point value.
    pub notional: Option<Decimal>,
    /// `notional` as a percent of the account's buying power for the order's class, two decimals; `null` with no `notional`, no buying power in dollars, for an order that reduces the position and for a strategy.
    pub buying_power_pct: Option<Decimal>,
    /// Each stop price that protects the order, tranche order; `[]` for none and any act but a place.
    pub stops: Vec<Decimal>,
    /// Dollars lost if every stop fills at its price; with no stop a spread's bounded max loss; else `null`.
    pub risk: Option<Decimal>,
    /// The preview's estimated fee; `null` where it states none or the act is not a place.
    pub fee: Option<Decimal>,
    /// The reason the agent gave on the draft it staged; `null` for none.
    pub rationale: Option<String>,
    /// Rows the kernel labelled, drawn verbatim.
    pub details: Vec<StakeRow>,
}

/// One labelled row of a `Stakes`'s `details`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StakeRow {
    /// What the row names, in sentence case (`Cost`, `Stop`).
    pub label: String,
    /// Its value as the card prints it (`$1,850.00`, `None`).
    pub value: String,
    /// A row a person should not miss: no stop on an opening order, an unbounded loss.
    pub warn: bool,
}

fn row(label: &str, value: impl Into<String>) -> StakeRow {
    StakeRow {
        label: label.into(),
        value: value.into(),
        warn: false,
    }
}

fn warned(label: &str, value: &str) -> StakeRow {
    StakeRow {
        warn: true,
        ..row(label, value)
    }
}

/// What an order's stakes are read from.
pub struct OrderInputs<'a> {
    pub kind: &'a OrderKind,
    /// A `Previewed`, or `Null`.
    pub preview: &'a Value,
    /// The account read's `money`, or `Null`.
    pub money: &'a Value,
    pub side: Option<StakeSide>,
    /// The account's signed net in the instrument, where read.
    pub net: Option<Decimal>,
    pub rationale: Option<String>,
    /// The draft replaces a working order.
    pub replaces: bool,
}

/// The side of a `link.accounts` row: the in-process book's `sim`, else live
/// or paper.
#[must_use]
pub fn side_of_row(row: &Value) -> Option<StakeSide> {
    row.get("id")?;
    Some(if row["brokerage"] == "sim" {
        StakeSide::Sim
    } else if row["live"] == true {
        StakeSide::Live
    } else {
        StakeSide::Paper
    })
}

/// The act's verb by its route target (no leading `verb/`) and body.
#[must_use]
pub fn verb_of(target: &str, body: &Value) -> &'static str {
    let parts: Vec<&str> = target.split('/').collect();
    match parts[..] {
        ["trading", "orders", _, "place"]
        | ["trading", _, "account", "market"]
        | ["trading", _, "draft", "place"] => "Place order",
        ["trading", _, "orders", _, "reprice"] => "Reprice order",
        ["trading", _, "orders", _, "cancel"] => "Cancel order",
        ["trading", _, "orders", "cancel_all"] => "Cancel all orders",
        ["trading", _, "positions", _, "close"] => "Close position",
        ["trading", _, "positions", _, "reverse"] => "Reverse position",
        ["trading", _, "positions", _, "exercise"] if body["action"] == "do_not_exercise" => {
            "Do not exercise"
        }
        ["trading", _, "positions", _, "exercise"] => "Exercise option",
        ["trading", _, "plans", "arm"] => "Arm plan",
        ["trading", _, "plans", "disarm"] => "Disarm plan",
        ["trading", _, "plans", "discard"] => "Discard plan",
        ["trading", _, "plans", "open"] => "Open plan",
        ["trading", _, "plans", "legs", "create"] => "Add plan leg",
        ["trading", _, "breaks", _, "adopt"] => "Adopt position",
        ["trading", _, "groups", "create"] => "Group positions",
        ["trading", _, "groups", "update"] => "Change position group",
        ["trading", _, "groups", "split"] => "Split position group",
        ["trading", _, "groups", "merge"] => "Merge position groups",
        ["trading", ..] => "Send to account",
        ["strategies", _, _, _, "arm"] => "Arm strategy",
        ["strategies", _, _, _, "resume"] => "Resume strategy",
        ["link", "accounts", _, "approve"] => "Allow auto-routing",
        ["link", "venue", "link" | "oauth" | "start" | "redirect"] => "Link account",
        ["link", "venue", "unlink"] => "Unlink account",
        ["link", "venue", "cancel"] => "Cancel sign-in",
        ["link", "venue", "redetect"] => "Find brokerages again",
        ["link", "data", "link"] => "Link data source",
        ["link", "data", "unlink"] => "Unlink data source",
        ["link", "data", "reopen"] => "Reopen data source",
        ["link", "data", "sign_out"] => "Sign out of data source",
        ["link", "prefer"] => "Change routing preference",
        ["link", "account", "alias"] => "Rename account",
        ["link", "vault", "ttl"] => "Change vault timeout",
        ["link", "vault", "lock"] => "Lock vault",
        ["agent", "detect"] => "Find agents",
        ["agent", "connect"] => "Connect agent",
        ["agent", "disconnect"] => "Disconnect agent",
        ["ui", "settings", "set"] => "Change setting",
        _ => "Approve request",
    }
}

/// The price an order's size is figured at: its limit, a stop order's stop;
/// `None` for one the venue prices.
pub(super) fn sized_at(exec: &Exec) -> Option<Decimal> {
    match *exec {
        Exec::Limit(p) | Exec::Loo(p) | Exec::Loc(p) | Exec::Auction(p) => Some(p),
        Exec::StopLimit { limit, .. } | Exec::Lit { limit, .. } => Some(limit),
        Exec::Stop(p) | Exec::Mit(p) => Some(p),
        _ => None,
    }
}

/// `at 185.00 limit`, `at market`: where the entry rests, in words.
fn resting(exec: &Exec, at: impl Fn(Decimal) -> String) -> String {
    match *exec {
        Exec::Limit(p) | Exec::Loo(p) | Exec::Loc(p) | Exec::Auction(p) => {
            format!("at {} limit", at(p))
        }
        Exec::Stop(p) | Exec::Mit(p) => format!("at {} stop", at(p)),
        Exec::StopLimit { stop, .. } | Exec::Lit { trigger: stop, .. } => {
            format!("at {} stop limit", at(stop))
        }
        Exec::Moc => "at the close".into(),
        Exec::Moo => "at the open".into(),
        Exec::TrailingStop(_) => "on a trailing stop".into(),
        Exec::TrailingStopLimit { .. } => "on a trailing stop limit".into(),
        Exec::Vol { .. } => "on a volatility order".into(),
        Exec::Market | Exec::Mtl => "at market".into(),
    }
}

/// Whether the order is itself a stop: it protects, and needs none.
const fn stops_itself(exec: &Exec) -> bool {
    matches!(
        exec,
        Exec::Stop(_)
            | Exec::StopLimit { .. }
            | Exec::TrailingStop(_)
            | Exec::TrailingStopLimit { .. }
    )
}

fn decimal(value: &Value) -> Option<Decimal> {
    value.as_str()?.parse().ok()
}

/// A percent, `1.8%`.
fn pct(value: Decimal) -> String {
    format!("{}%", value.normalize())
}

/// An order's stakes: its size, share of buying power, stops and risk, off its
/// kind, its preview and the account's money.
#[must_use]
pub fn of_order(inputs: &OrderInputs<'_>) -> Stakes {
    let kind = inputs.kind;
    let item = kind.item();
    let class = item.class();
    let preview = inputs.preview;
    let point = decimal(&preview["contract"]["multiplier"]).or(match class {
        Some(InstrumentClass::Equity | InstrumentClass::Crypto) => Some(Decimal::ONE),
        _ => None,
    });
    let spread = !kind.legs().is_empty();
    let entry = kind.entry();
    let qty = kind.qty();
    let side = side(kind);
    let priced = match kind {
        OrderKind::Spread { net, .. } => Some(match *net {
            NetPrice::Debit(p) | NetPrice::Credit(p) => p,
            NetPrice::Even => Decimal::ZERO,
        }),
        OrderKind::Order { .. } => entry.and_then(sized_at),
    };
    let dollars = match kind {
        OrderKind::Order {
            notional: Some(n), ..
        } => Some(*n),
        _ => None,
    };
    let at_market = dollars.is_none() && priced.is_none();
    let notional = dollars
        .or_else(|| Some(qty * priced? * point?))
        .or_else(|| decimal(&preview["notional"]).filter(|_| at_market));
    let reduces = !spread
        && inputs.net.is_some_and(|net| match side {
            Side::Buy => net < Decimal::ZERO && qty <= -net,
            Side::Sell => net > Decimal::ZERO && qty <= net,
        });
    let protective = entry.is_some_and(stops_itself) || entry.is_none();
    let opens = !spread && !reduces && !protective;
    let buying_power_pct = notional.filter(|_| !reduces && !protective).and_then(|n| {
        let money = Money::deserialize(inputs.money)
            .ok()
            .filter(Money::in_dollars)?;
        let power = buying_power_of(&money, class?)?;
        funds_pct(Decimal::ONE, n, Decimal::ONE, power)
    });
    let stops: Vec<Decimal> = kind.tranches().iter().map(|t| t.stop.price).collect();
    let anchor = priced.or_else(|| {
        let whole = notional?;
        whole.checked_div(qty.checked_mul(point?)?)
    });
    let stop_risk = (!stops.is_empty())
        .then(|| {
            let anchor = anchor?;
            let point = point?;
            kind.tranches().iter().try_fold(Decimal::ZERO, |sum, t| {
                sum.checked_add(t.qty.checked_mul((anchor - t.stop.price).abs())? * point)
            })
        })
        .flatten();
    let payoff = &preview["payoff"];
    let max_loss =
        (spread && stops.is_empty() && payoff.is_object()).then(|| decimal(&payoff["max_loss"]));
    let risk = stop_risk.or(max_loss.flatten()).map(|r| r.round_dp(2));
    let fee = decimal(&preview["fee"]);
    let at = |p: Decimal| px(&item, p);
    let symbol = kind.instrument().id();

    let mut clauses = Vec::new();
    let line = words(kind, &item);
    if spread {
        clauses.extend(line.clone());
    } else {
        let lead = match (dollars, entry) {
            (Some(n), _) => format!("{} {} of {symbol}", side_case(side), usd(n)),
            (None, _) => format!("{} {} {symbol}", side_case(side), shares(qty)),
        };
        clauses.push(match entry {
            Some(exec) => format!("{lead} {}", resting(exec, at)),
            None => format!("{lead} on its exits"),
        });
    }
    if let Some(n) = notional {
        let about = if at_market { "about " } else { "" };
        clauses.push(format!("{about}{}", usd(n.round_dp(2))));
    }
    if let Some(p) = buying_power_pct {
        clauses.push(format!("{} of buying power", pct(p)));
    }
    if spread {
        match max_loss {
            Some(Some(_)) => clauses.extend(risk.map(|r| format!("max loss {}", usd(r)))),
            Some(None) => clauses.push("max loss unbounded".into()),
            None => clauses.extend(risk.map(|r| format!("risk {}", usd(r)))),
        }
    } else if reduces {
        clauses.push("reduces your position".into());
    } else if !protective {
        match stops.as_slice() {
            [] => clauses.push("no stop".into()),
            [one] => clauses.push(format!("stop {}", at(*one))),
            many => clauses.push(format!(
                "stops {}",
                many.iter().map(|p| at(*p)).collect::<Vec<_>>().join(", ")
            )),
        }
        clauses.extend(risk.map(|r| format!("risk {}", usd(r))));
    }

    let mut details = Vec::new();
    details.extend(line.map(|line| row("Order", line)));
    if let Some(n) = notional {
        let label = match (class, side) {
            (Some(InstrumentClass::Future), _) => "Notional",
            (_, Side::Buy) => "Cost",
            (_, Side::Sell) => "Proceeds",
        };
        details.push(row(label, usd(n.round_dp(2))));
    }
    if let Some(p) = buying_power_pct {
        details.push(row("Buying power", pct(p)));
    }
    if !stops.is_empty() {
        let at: Vec<String> = stops.iter().map(|p| at(*p)).collect();
        details.push(row("Stop", at.join(", ")));
    } else if opens {
        details.push(warned("Stop", "None"));
    }
    match max_loss {
        Some(None) => details.push(warned("Max loss", "Unbounded")),
        Some(Some(_)) => details.extend(risk.map(|r| row("Max loss", usd(r)))),
        None => details.extend(risk.map(|r| row("Risk to stop", usd(r)))),
    }
    details.extend(fee.map(|f| row("Estimated fee", usd(f))));

    Stakes {
        verb: if inputs.replaces {
            "Replace order"
        } else {
            "Place order"
        }
        .into(),
        sentence: clauses.join(" · "),
        side: inputs.side,
        standing: false,
        notional,
        buying_power_pct,
        stops,
        risk,
        fee,
        rationale: inputs.rationale.clone().filter(|r| !r.trim().is_empty()),
        details,
    }
}

const fn side_case(side: Side) -> &'static str {
    match side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    }
}

/// A word as a person reads it: its first letter upper-cased.
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A window setting by the name a person reads, for the keys an agent's
/// change of always waits on; `None` for any other key.
fn setting_label(key: &str) -> Option<&'static str> {
    Some(match key {
        "taji.trading" => "One-click trading",
        "taji.plugins.registry" => "Plugin registry",
        "taji.keys" => "Keyboard shortcuts",
        "taji.open_at_login" => "Open at login",
        crate::update::URL_SETTING => "Update page",
        crate::report::SETTING => "Report site",
        _ => return None,
    })
}

/// `a` or `an` before `word`.
fn article(word: &str) -> &'static str {
    if word.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// The brokerage `word` names by the name a person reads, its row pushed on
/// `details`; `brokerage` where the body names none.
fn brokerage(word: &str, details: &mut Vec<StakeRow>) -> String {
    if word.is_empty() {
        return "brokerage".into();
    }
    let name = named(word);
    details.push(row("Brokerage", name.clone()));
    name
}

/// A brokerage or data source by the name a person reads.
fn named(word: &str) -> String {
    crate::wire::events::venue_name(word)
}

/// An act's stakes with no figures: its verb, a sentence saying what it acts
/// on, and rows naming it. `words` is what the act reaches as the gate read
/// it (`BUY 10 AAPL at 185.00, placed outside Taji`, `withdraws …`), empty
/// for none.
#[must_use]
pub fn of_act(target: &str, body: &Value, side: Option<StakeSide>, words: &str) -> Stakes {
    let parts: Vec<&str> = target.split('/').collect();
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
    let symbol = text("symbol");
    let symbol = symbol.rsplit(':').next().unwrap_or_default();
    let on = |what: &str| {
        if symbol.is_empty() {
            what.to_string()
        } else {
            format!("{what} on {symbol}")
        }
    };
    let env = |row: &mut Vec<StakeRow>| {
        let live = body["live"] == true || body["env"] == "live";
        if body["env"].is_string() || body["live"].is_boolean() {
            row.push(self::row(
                "Account type",
                if live { "Live" } else { "Paper" },
            ));
        }
    };
    let bare = |word: &str| {
        let word = taji_trading::unescape(word);
        word.rsplit(':').next().unwrap_or_default().to_string()
    };
    let mut details = Vec::new();
    let mut standing = false;
    let lead = match parts[..] {
        ["trading", _, "orders", _, "cancel"] => "Cancel an order on this account".into(),
        ["trading", _, "orders", "cancel_all"] => {
            "Cancel every working order on this account".into()
        }
        ["trading", _, "orders", _, "reprice"] => match decimal(&body["price"]) {
            Some(p) => format!("Move an order on this account to {}", p.normalize()),
            None => "Move an order on this account".into(),
        },
        ["trading", _, "positions", held, "close"] => {
            format!("Close all {} at market", bare(held))
        }
        ["trading", _, "positions", held, "reverse"] => {
            format!("Reverse {} at market", bare(held))
        }
        ["trading", _, "positions", held, "exercise"] => {
            let held = bare(held);
            if body["action"] == "do_not_exercise" {
                format!("Let {held} expire unexercised")
            } else {
                match decimal(&body["qty"]) {
                    Some(qty) => format!("Exercise {} {held}", shares(qty)),
                    None => format!("Exercise every {held} held"),
                }
            }
        }
        ["trading", _, "plans", "arm"] => on("Arm the plan"),
        ["trading", _, "plans", "disarm"] => on("Disarm the plan"),
        ["trading", _, "plans", "discard"] => on("Discard the plan"),
        ["trading", _, "plans", "open"] => on("Open the plan"),
        ["trading", _, "plans", "legs", "create"] => on("Add a leg to the plan"),
        ["trading", _, "breaks", _, "adopt"] => {
            "Take what the venue holds as this account's position".into()
        }
        ["trading", _, "groups", "create"] => "Hold these positions as one group".into(),
        ["trading", _, "groups", "update"] => "Change what a position group holds".into(),
        ["trading", _, "groups", "split"] => "Split a position group apart".into(),
        ["trading", _, "groups", "merge"] => "Merge position groups into one".into(),
        ["trading", ..] => "Send this to the account".into(),
        ["link", "accounts", _, "approve"] => {
            standing = true;
            "Let Taji send orders that name no account to this live account".into()
        }
        ["link", "venue", "link" | "oauth" | "start"] => {
            let venue = brokerage(&text("venue"), &mut details);
            env(&mut details);
            let kind = if body["env"] == "live" || body["live"] == true {
                "live"
            } else {
                "paper"
            };
            format!("Link {} {venue} {kind} account", article(&venue))
        }
        ["link", "venue", "redirect"] => "Finish the brokerage sign-in in flight".into(),
        ["link", "venue", "unlink"] => {
            let venue = brokerage(&text("venue"), &mut details);
            env(&mut details);
            format!("Unlink {} {venue} account", article(&venue))
        }
        ["link", "venue", "cancel"] => "Stop the brokerage sign-in in flight".into(),
        ["link", "venue", "redetect"] => "Look for brokerage apps on this machine again".into(),
        ["link", "data", verb @ ("link" | "unlink")] => match text("provider").as_str() {
            "" => format!("{} a data source", capital(verb)),
            word => {
                let source = named(word);
                details.push(row("Data source", source.clone()));
                format!("{} {source} as a data source", capital(verb))
            }
        },
        ["link", "prefer"] => {
            details.push(row("Applies to", text("class")));
            details.push(row("Sends to", text("value")));
            "Change which account orders go to".into()
        }
        ["link", "account", "alias"] => {
            details.push(row("New name", text("alias")));
            format!("Rename an account to {}", text("alias"))
        }
        ["link", "vault", "ttl"] => {
            let hours = body["hours"].as_u64();
            details.extend(hours.map(|h| row("Stays unlocked", format!("{h} hours"))));
            match hours {
                Some(h) => format!("Keep the vault unlocked for {h} hours"),
                None => "Change how long the vault stays unlocked".into(),
            }
        }
        ["link", "vault", "lock"] => {
            "Lock the vault: live accounts stop until it is unlocked".into()
        }
        ["agent", verb @ ("connect" | "disconnect")] => {
            let platforms: Vec<&str> = (body["platforms"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect();
            for platform in &platforms {
                details.push(row("Agent", *platform));
            }
            let which = if platforms.is_empty() {
                "every agent found".to_string()
            } else {
                platforms.join(", ")
            };
            format!("{} {which}", capital(verb))
        }
        ["agent", "detect"] => "Look for agent apps on this machine".into(),
        ["ui", "settings", "set"] => {
            let label = setting_label(&text("key"));
            details.extend(label.map(|label| row("Setting", label)));
            if label.is_some() && !body["value"].is_null() {
                details.push(row("New value", value_words(&body["value"])));
            }
            match label {
                Some(label) => format!("Change {label}"),
                None => "Change a window setting".into(),
            }
        }
        _ => "Let this request through".into(),
    };
    let sentence = if words.is_empty() {
        lead
    } else {
        format!("{lead} · {words}")
    };
    Stakes {
        verb: verb_of(target, body).into(),
        sentence,
        side,
        standing,
        notional: None,
        buying_power_pct: None,
        stops: Vec::new(),
        risk: None,
        fee: None,
        rationale: None,
        details,
    }
}

/// A setting's new value in words: `On`, `Off`, a word as given.
fn value_words(value: &Value) -> String {
    match value {
        Value::Bool(true) => "On".into(),
        Value::Bool(false) => "Off".into(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A strategy's arm or resume: it places orders on its own until stopped.
#[must_use]
pub fn of_strategy(
    arm: bool,
    name: &str,
    side: StakeSide,
    notional_cap: Option<Decimal>,
    rows: Vec<StakeRow>,
) -> Stakes {
    let money = match side {
        StakeSide::Live => "with real money",
        StakeSide::Paper => "on paper",
        StakeSide::Sim => "in the simulator",
    };
    let lead = if arm {
        format!("Let {name} place orders on its own {money}")
    } else {
        format!("Let {name} trade again on its own {money}")
    };
    let sentence = match notional_cap {
        Some(cap) => format!("{lead} · up to {} at a time", usd(cap)),
        None => lead,
    };
    Stakes {
        verb: if arm {
            "Arm strategy"
        } else {
            "Resume strategy"
        }
        .into(),
        sentence,
        side: Some(side),
        standing: true,
        notional: notional_cap,
        buying_power_pct: None,
        stops: Vec::new(),
        risk: None,
        fee: None,
        rationale: None,
        details: rows,
    }
}

/// A `StakeRow` a strategy's stakes carry.
#[must_use]
pub fn strategy_row(label: &str, value: impl Into<String>) -> StakeRow {
    row(label, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kind(kind: Value) -> OrderKind {
        serde_json::from_value(kind).expect("an order kind")
    }

    fn aapl(entry: Value, side: &str, qty: &str, exits: Value) -> OrderKind {
        kind(json!({ "Order": {
            "instrument": { "Equity": { "symbol": "AAPL" } }, "side": side, "qty": qty,
            "entry": entry, "exits": exits, "tif": "Day" } }))
    }

    fn inputs<'a>(kind: &'a OrderKind, preview: &'a Value, money: &'a Value) -> OrderInputs<'a> {
        OrderInputs {
            kind,
            preview,
            money,
            side: Some(StakeSide::Live),
            net: None,
            rationale: None,
            replaces: false,
        }
    }

    fn d(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    fn labelled(stakes: &Stakes) -> Vec<(&str, &str, bool)> {
        (stakes.details.iter())
            .map(|r| (r.label.as_str(), r.value.as_str(), r.warn))
            .collect()
    }

    /// A figure Taji does not know leaves its clause and its row out, and an
    /// opening order with no stop is warned of.
    #[test]
    fn an_orders_stakes_read_its_dollars_share_stop_and_risk() {
        let limit =
            |price: &str, side: &str| aapl(json!({ "Limit": price }), side, "10", json!([]));
        let market = || aapl(json!("Market"), "Buy", "10", json!([]));
        let bracket = aapl(
            json!({ "Limit": "185" }),
            "Buy",
            "10",
            json!([{ "qty": "10", "take": "195", "stop": { "price": "182.10" } }]),
        );
        let future = kind(json!({ "Order": {
            "instrument": { "Future": { "root": "ES", "year": 2026, "month": 12 } },
            "side": "Buy", "qty": "1", "entry": { "Limit": "6000" }, "tif": "Day" } }));
        // The figures: notional, share of buying power, risk, fee.
        for (case, order, net, preview, money, sentence, figures, stops, details) in [
            (
                "a limit buy with no stop",
                limit("185", "Buy"),
                None,
                json!({ "fee": "0" }),
                json!({ "buying_power": "102777.78", "equity": "0", "asof_utc": 0 }),
                "Buy 10 AAPL at 185.00 limit · $1,850.00 · 1.8% of buying power · no stop",
                [Some("1850"), Some("1.80"), None, Some("0")],
                vec![],
                vec![
                    (
                        "Order",
                        "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY",
                        false,
                    ),
                    ("Cost", "$1,850.00", false),
                    ("Buying power", "1.8%", false),
                    ("Stop", "None", true),
                    ("Estimated fee", "$0.00", false),
                ],
            ),
            (
                "a bracket",
                bracket,
                None,
                Value::Null,
                Value::Null,
                "Buy 10 AAPL at 185.00 limit · $1,850.00 · stop 182.10 · risk $29.00",
                [Some("1850"), None, Some("29.00"), None],
                vec!["182.10"],
                vec![
                    (
                        "Order",
                        "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY",
                        false,
                    ),
                    ("Cost", "$1,850.00", false),
                    ("Stop", "182.10", false),
                    ("Risk to stop", "$29.00", false),
                ],
            ),
            (
                "a market order, about its preview's notional",
                market(),
                None,
                json!({ "notional": "1849.50" }),
                json!({ "buying_power": "100000", "equity": "0", "asof_utc": 0 }),
                "Buy 10 AAPL at market · about $1,849.50 · 1.85% of buying power · no stop",
                [Some("1849.50"), Some("1.85"), None, None],
                vec![],
                vec![
                    ("Order", "AAPL · BUY · MARKET · 10 shares · DAY", false),
                    ("Cost", "$1,849.50", false),
                    ("Buying power", "1.85%", false),
                    ("Stop", "None", true),
                ],
            ),
            (
                "a limit buy on an account kept in yen",
                limit("185", "Buy"),
                None,
                Value::Null,
                json!({ "currency": "JPY", "buying_power": "30000000", "equity": "0", "asof_utc": 0 }),
                "Buy 10 AAPL at 185.00 limit · $1,850.00 · no stop",
                [Some("1850"), None, None, None],
                vec![],
                vec![
                    (
                        "Order",
                        "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY",
                        false,
                    ),
                    ("Cost", "$1,850.00", false),
                    ("Stop", "None", true),
                ],
            ),
            (
                "a sell that reduces the position",
                limit("190", "Sell"),
                Some(d("25")),
                Value::Null,
                json!({ "buying_power": "100000", "equity": "0", "asof_utc": 0 }),
                "Sell 10 AAPL at 190.00 limit · $1,900.00 · reduces your position",
                [Some("1900"), None, None, None],
                vec![],
                vec![
                    (
                        "Order",
                        "AAPL · SELL · LIMIT 190.00 · 10 shares · DAY",
                        false,
                    ),
                    ("Proceeds", "$1,900.00", false),
                ],
            ),
            (
                "a market order with every figure unknown",
                market(),
                None,
                Value::Null,
                Value::Null,
                "Buy 10 AAPL at market · no stop",
                [None, None, None, None],
                vec![],
                vec![
                    ("Order", "AAPL · BUY · MARKET · 10 shares · DAY", false),
                    ("Stop", "None", true),
                ],
            ),
            (
                "a future with no multiplier",
                future,
                None,
                Value::Null,
                json!({ "buying_power": "100000", "equity": "0", "asof_utc": 0 }),
                "Buy 1 ESZ26 at 6000.00 limit · no stop",
                [None, None, None, None],
                vec![],
                vec![
                    (
                        "Order",
                        "ESZ26 · BUY · LIMIT 6000.00 · 1 contracts · DAY",
                        false,
                    ),
                    ("Stop", "None", true),
                ],
            ),
            (
                "an exit pair over shares held",
                aapl(
                    Value::Null,
                    "Sell",
                    "10",
                    json!([{ "qty": "10", "take": "195", "stop": { "price": "182" } }]),
                ),
                Some(d("10")),
                Value::Null,
                Value::Null,
                "Sell 10 AAPL on its exits · reduces your position",
                [None, None, None, None],
                vec!["182"],
                vec![("Stop", "182.00", false)],
            ),
        ] {
            let stakes = of_order(&OrderInputs {
                net,
                ..inputs(&order, &preview, &money)
            });
            assert_eq!(stakes.verb, "Place order", "{case}");
            assert_eq!(stakes.sentence, sentence, "{case}");
            assert_eq!(
                [
                    stakes.notional,
                    stakes.buying_power_pct,
                    stakes.risk,
                    stakes.fee
                ],
                figures.map(|figure| figure.map(d)),
                "{case}"
            );
            let stops: Vec<Decimal> = stops.into_iter().map(d).collect();
            assert_eq!(stakes.stops, stops, "{case}");
            assert_eq!(labelled(&stakes), details, "{case}");
        }

        let order = limit("185", "Buy");
        let stakes = of_order(&OrderInputs {
            replaces: true,
            rationale: Some("Breakout over 184".into()),
            ..inputs(&order, &Value::Null, &Value::Null)
        });
        assert_eq!(stakes.verb, "Replace order", "a replacing draft");
        assert_eq!(stakes.rationale.as_deref(), Some("Breakout over 184"));
    }

    fn spread() -> OrderKind {
        kind(json!({ "Spread": {
            "legs": [
                { "instrument": "option:SPY261016P00500000", "side": "Sell", "ratio": 1 },
                { "instrument": "option:SPY261016P00495000", "side": "Buy", "ratio": 1 },
            ],
            "qty": "2", "net": { "Credit": "1.25" }, "tif": "Day" } }))
    }

    #[test]
    fn a_spread_reads_its_max_loss_bounded_or_not() {
        let order = spread();
        let preview = json!({ "contract": { "multiplier": "100" },
            "payoff": { "max_loss": "750", "max_gain": "250" } });
        let stakes = of_order(&inputs(&order, &preview, &Value::Null));
        let line = words(&order, &order.item()).expect("words");
        assert_eq!(
            stakes.sentence,
            format!("{line} · $250.00 · max loss $750.00")
        );
        assert_eq!(stakes.risk, Some(d("750")));
        assert!(labelled(&stakes).contains(&("Max loss", "$750.00", false)));

        let unbounded = json!({ "contract": { "multiplier": "100" },
            "payoff": { "max_loss": null } });
        let stakes = of_order(&inputs(&order, &unbounded, &Value::Null));
        assert_eq!(
            stakes.sentence,
            format!("{line} · $250.00 · max loss unbounded")
        );
        assert_eq!(stakes.risk, None);
        assert!(labelled(&stakes).contains(&("Max loss", "Unbounded", true)));
    }

    #[test]
    fn each_act_has_its_verb() {
        let cases = [
            ("trading/orders/equity/place", json!({}), "Place order"),
            ("trading/a/account/market", json!({}), "Place order"),
            ("trading/a/orders/x/reprice", json!({}), "Reprice order"),
            (
                "trading/a/orders/cancel_all",
                json!({}),
                "Cancel all orders",
            ),
            (
                "trading/a/positions/c/exercise",
                json!({ "action": "do_not_exercise" }),
                "Do not exercise",
            ),
            (
                "trading/a/positions/c/exercise",
                json!({}),
                "Exercise option",
            ),
            ("strategies/d/p/n/arm", json!({}), "Arm strategy"),
            ("link/accounts/h/approve", json!({}), "Allow auto-routing"),
            ("link/venue/oauth", json!({}), "Link account"),
            ("agent/connect", json!({}), "Connect agent"),
            ("ui/settings/set", json!({}), "Change setting"),
            ("desk/d/delete", json!({}), "Approve request"),
        ];
        for (target, body, verb) in cases {
            assert_eq!(verb_of(target, &body), verb, "{target}");
        }
    }

    #[test]
    fn a_link_reads_its_venue_and_account_type() {
        let stakes = of_act(
            "link/venue/link",
            &json!({ "venue": "alpaca", "env": "paper", "key": "PK-SECRET" }),
            None,
            "",
        );
        assert_eq!(stakes.verb, "Link account");
        assert_eq!(stakes.sentence, "Link an Alpaca paper account");
        assert_eq!(
            labelled(&stakes),
            [
                ("Brokerage", "Alpaca", false),
                ("Account type", "Paper", false)
            ]
        );
    }

    #[test]
    fn a_strategy_arm_is_standing_and_names_its_cap() {
        let stakes = of_strategy(
            true,
            "Momentum",
            StakeSide::Live,
            Some(d("1000")),
            Vec::new(),
        );
        assert_eq!(
            stakes.sentence,
            "Let Momentum place orders on its own with real money · up to $1,000.00 at a time"
        );
        assert!(stakes.standing);
        assert_eq!(stakes.notional, Some(d("1000")));
    }
}
