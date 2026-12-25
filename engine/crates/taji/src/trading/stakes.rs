//! What an act a person lets through puts at stake, in their words: the act's
//! verb, one sentence with its account, what it does to the position, its
//! dollars, share of buying power, stops and risk, and kernel-labelled rows. Every approval and the chat's permission prompt
//! for a Taji tool that reaches a venue carry one; a client draws it verbatim
//! (0001).

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::intent::{
    ChaseEnd, Exec, Instrument, Leg, NetPrice, OcaMode, OptionRight, OrderKind,
    PositionIntentEffect, Side, Stop, Tif, Trail,
};
use taji_brokerage::{EquitySession, InstrumentClass, Subject, calendar};
use taji_trading::{Moved, Track, TradingModel};
use taji_trading::{buying_power_of, funds_pct, next_open_words, sells_calls, waits_for_open};
use uuid::Uuid;

use super::ticket::{break_notice, combos_of, face, px, shares, sized, usd, words};

/// The side of the account an act acts on, as a strategy's row names it.
pub type StakeSide = crate::strategies::registry::Side;

/// What an act puts at stake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stakes {
    /// The act's own verb in the imperative, sentence case: the card's title and its approve button (`Place order`, `Arm strategy`).
    pub verb: String,
    /// The stakes in one sentence (`Buy 10 AAPL at 185.00 limit on Alpaca (live) · $1,850.00 · 1.8% of buying power · no stop`); never a handle, route or id.
    pub sentence: String,
    /// The side of the account it acts on; `null` for an act on no account (a link, a setting, an agent).
    pub side: Option<StakeSide>,
    /// Whether approving it lets something keep acting without asking again: a strategy's arm or resume, a row's auto-routing.
    pub standing: bool,
    /// The order's size in dollars, a strategy's cap; `null` for any other act and where Taji knows no price or point value.
    pub notional: Option<Decimal>,
    /// `notional` as a percent of the account's buying power for the order's class, two decimals; `null` with no `notional`, no buying power, for an order that reduces the position and for a strategy.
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

/// What an order meets on its account as its card is made, off the account's
/// own book.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stands {
    /// [`TradingModel::moves`].
    pub moves: Option<Vec<Moved>>,
    /// Dollars per unit of its price, `None` where not known.
    pub per_point: Option<Decimal>,
    /// [`TradingModel::naked_call`].
    pub naked: Option<bool>,
    /// The ticket's line on each break open on what it trades.
    pub broken: Option<String>,
}

impl Stands {
    #[must_use]
    pub fn of(model: &TradingModel, kind: &OrderKind, replaces: Option<Uuid>) -> Self {
        let trades: Vec<String> = match kind {
            OrderKind::Order { instrument, .. } => vec![instrument.id()],
            OrderKind::Spread { legs, .. } => legs.iter().map(|l| l.instrument.id()).collect(),
        };
        let broken: Vec<String> = (trades.iter())
            .filter_map(|symbol| {
                (model.broken(symbol)).map(|row| break_notice(&row, symbol, model.account()))
            })
            .collect();
        Self {
            moves: model.moves(kind, replaces),
            per_point: model.per_point(&Subject::Instrument(kind.instrument().clone())),
            naked: model.naked_call(kind, replaces),
            broken: (!broken.is_empty()).then(|| broken.join(" ")),
        }
    }
}

/// What an order's stakes are read from: the order as it is sent, with every
/// exit on it.
pub struct OrderInputs<'a> {
    pub kind: &'a OrderKind,
    /// A `Previewed`, or why there is none.
    pub preview: &'a Result<Value, String>,
    /// The account read's `money`, or `Null`.
    pub money: &'a Value,
    /// The account's `link.accounts` row, or `Null`.
    pub account: &'a Value,
    pub stands: &'a Stands,
    /// The legs only Taji would hold, by their labels (`SL1`).
    pub taji_holds: &'a [String],
    /// What a staged draft's price follows until it is sent.
    pub track: Option<Track>,
    pub rationale: Option<String>,
    /// The draft replaces a working order.
    pub replaces: bool,
    pub now: jiff::Timestamp,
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
        Exec::Limit(p) => format!("at {} limit", at(p)),
        Exec::Loo(p) => format!("at {} limit at the open", at(p)),
        Exec::Loc(p) => format!("at {} limit at the close", at(p)),
        Exec::Auction(p) => format!("at {} limit in the pre-open auction", at(p)),
        Exec::Stop(p) => format!("at {} stop", at(p)),
        Exec::Mit(p) => format!("at market if {} trades", at(p)),
        Exec::StopLimit { stop, limit } => format!("at {} stop, {} limit", at(stop), at(limit)),
        Exec::Lit { trigger, limit } => {
            format!("at {} limit if {} trades", at(limit), at(trigger))
        }
        Exec::Moc => "at the close".into(),
        Exec::Moo => "at the open".into(),
        Exec::TrailingStop(trail) => format!("on a trailing stop of {}", trailing(trail)),
        Exec::TrailingStopLimit {
            trail,
            limit_offset,
        } => format!(
            "on a trailing stop of {}, limit {} from it",
            trailing(trail),
            exact(limit_offset)
        ),
        Exec::Vol { .. } => "on a volatility order".into(),
        Exec::Mtl => "at market, the rest at that price".into(),
        Exec::Market => "at market".into(),
    }
}

/// How far a trailing stop trails: `1.50`, `2%`, `8 ticks`.
fn trailing(trail: Trail) -> String {
    match trail {
        // A distance, on no price's tick.
        Trail::Amount(by) => exact(by),
        Trail::Percent(by) => pct(by),
        Trail::Ticks(by) => format!("{} ticks", shares(by)),
    }
}

/// An instrument as a sentence names it: a contract by its strike, right and
/// expiry, else its id.
fn contract(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option {
            root,
            expiry,
            strike,
            right,
        } => {
            let right = match right {
                OptionRight::Call => "call",
                OptionRight::Put => "put",
            };
            format!(
                "{root} {} {right} {}",
                strike.normalize(),
                expiry.strftime("%b %-d %Y")
            )
        }
        other => other.id(),
    }
}

/// ` to open`, ` to close`; nothing where the order states neither.
const fn to(effect: Option<PositionIntentEffect>) -> &'static str {
    match effect {
        Some(PositionIntentEffect::Open) => " to open",
        Some(PositionIntentEffect::Close) => " to close",
        None => "",
    }
}

/// What `moved` does to the position in `on`, naming what other orders it
/// counted, and how many are left where the order is `sized`, not in dollars;
/// `None` for a plain buy from flat.
fn moving(moved: &Moved, on: &str, sized: bool) -> Option<String> {
    let (held, after) = (moved.held, moved.after());
    let adds = held.is_sign_negative() == (moved.side == Side::Sell);
    let opens = || {
        let way = match moved.side {
            Side::Buy => "long",
            Side::Sell => "short",
        };
        match sized {
            false => format!("opens a {way}"),
            true => format!("opens a {way} of {}", shares(after.abs())),
        }
    };
    let does = if held.is_zero() {
        if moved.side == Side::Buy && moved.working.is_empty() {
            return None;
        }
        opens()
    } else if adds && held > Decimal::ZERO {
        format!("adds to {} {on}", shares(held))
    } else if adds {
        format!("adds to a short of {}", shares(held.abs()))
    } else if after.is_zero() && sized {
        "closes your position".into()
    } else if moved.reduces() {
        let what = if held > Decimal::ZERO {
            "position"
        } else {
            "short"
        };
        match sized {
            true => {
                let (from, left) = (shares(held.abs()), shares(after.abs()));
                format!("reduces your {what} from {from} to {left}")
            }
            false => format!("reduces your {what}"),
        }
    } else {
        format!("closes your position and {}", opens())
    };
    let side = match moved.side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    };
    Some(match moved.working.as_slice() {
        [] => does,
        [one] => format!("{does}; a {side} of {} is already working", shares(*one)),
        more => {
            let sum = more.iter().sum();
            format!("{does}; {side}s of {} are already working", shares(sum))
        }
    })
}

/// The account's name and what its orders spend: `Alpaca (live)`; its name
/// alone where that says it. `None` where its row did not read.
fn on_account(row: &Value) -> Option<String> {
    let stage = match side_of_row(row)? {
        StakeSide::Live => "live",
        StakeSide::Paper => "paper",
        StakeSide::Sim => "sim",
    };
    let name = match row["alias"].as_str() {
        Some(alias) if !alias.is_empty() => alias.to_string(),
        _ => named(row["brokerage"].as_str().unwrap_or_default()),
    };
    let says = (name.to_lowercase().split(|c: char| !c.is_alphanumeric())).any(|w| w == stage);
    Some(if says {
        name
    } else {
        format!("{name} ({stage})")
    })
}

/// How long the order stands, for any but a day's.
fn standing(tif: Tif) -> Option<String> {
    Some(match tif {
        Tif::Day => return None,
        Tif::Gtc => "Until cancelled".into(),
        Tif::Gtd(till) => format!("Until {till}"),
        Tif::Ioc => "Fills now, the rest cancelled".into(),
        Tif::Fok => "Fills whole now, or cancelled".into(),
        Tif::Dtc => "The day, then held inactive at the venue".into(),
        Tif::Gtx => "Until it would cross the market".into(),
        Tif::Minutes => "Five minutes".into(),
        Tif::EndOfWeek => "Until this week's close".into(),
        Tif::EndOfMonth => "Until this month's close".into(),
        Tif::NextEndOfMonth => "Until next month's close".into(),
    })
}

/// When the venue works the order, for any but regular hours that are open;
/// a session whose hours no calendar here holds, by its name.
fn hours(kind: &OrderKind, now: jiff::Timestamp) -> Option<String> {
    let symbol = kind.instrument().id();
    let equity = kind.class() == InstrumentClass::Equity;
    let window = |date| match kind.session() {
        EquitySession::Extended if equity => {
            calendar::extended(calendar::SessionCalendar::UsEquities, date)
        }
        EquitySession::Extended => calendar::option_extended(&symbol, date),
        EquitySession::H24 if equity => calendar::h24(date),
        _ => None,
    };
    let ny = jiff::tz::TimeZone::get("America/New_York").ok()?;
    let at = |t: jiff::Timestamp| t.to_zoned_datetime(ny.clone());
    let name = match kind.session() {
        EquitySession::Regular => {
            // An option may trade on past the stocks' close.
            let trades = calendar::us_session(kind.class(), &symbol, at(now).date())
                .is_some_and(|day| day.open <= now && now < day.close);
            return (!trades && waits_for_open(kind, calendar::equity_session(now)))
                .then(|| format!("Regular hours, from {}", next_open_words(now)));
        }
        EquitySession::Extended => "Extended hours",
        EquitySession::H24 => "24 hours",
        EquitySession::Pre => "Pre-market",
        EquitySession::Post => "After hours",
    };
    let next = (at(now).date().series(jiff::ToSpan::days(1)))
        .take(10)
        .find_map(|date| window(date).filter(|(_, close)| *close > now));
    Some(match next {
        Some((open, close)) => {
            let from = (open > now).then(|| at(open).strftime(", from %a").to_string());
            format!(
                "{name}, {} to {} ET{}",
                at(open).strftime("%H:%M"),
                at(close).strftime("%H:%M"),
                from.unwrap_or_default()
            )
        }
        None => name.into(),
    })
}

/// A wire value in words, every member of it: `price 180, trigger last`.
fn spelled(value: &Value) -> String {
    match value {
        Value::Object(members) => (members.iter())
            .filter(|(_, member)| !unset(member))
            .map(|(name, member)| format!("{} {}", name.replace('_', " "), spelled(member)))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Array(values) => values.iter().map(spelled).collect::<Vec<_>>().join("; "),
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        Value::String(text) => match text.as_str() {
            "Lt" => "below".into(),
            "Lte" => "at or below".into(),
            "Gt" => "above".into(),
            "Gte" => "at or above".into(),
            _ => uncased(text),
        },
        other => other.to_string(),
    }
}

/// A wire word apart: `double_bid_ask` and `DoubleBidAsk` as `double bid ask`,
/// a symbol as it is.
fn uncased(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars() {
        let inner = out.ends_with(|before: char| before.is_ascii_lowercase());
        if c == '_' || (c.is_ascii_uppercase() && inner) {
            out.push(' ');
        }
        if c != '_' {
            out.push(c);
        }
    }
    if word.contains(|c: char| c.is_ascii_lowercase()) {
        out = out.to_lowercase();
    }
    out
}

/// A member that states nothing.
fn unset(member: &Value) -> bool {
    matches!(member, Value::Null | Value::Bool(false))
        || member.as_array().is_some_and(Vec::is_empty)
}

/// Each of the order's own conditions under its name.
fn conditions(kind: &OrderKind) -> Vec<StakeRow> {
    let Ok(Value::Object(set)) = serde_json::to_value(kind.constraints()) else {
        return Vec::new();
    };
    (set.iter())
        .filter(|(_, value)| !unset(value))
        .map(|(name, value)| row(&capital(&name.replace('_', " ")), capital(&spelled(value))))
        .collect()
}

/// A stop as its row says it: its price, a stop limit's limit, what moves it.
fn stopping(stop: &Stop, oca: OcaMode, at: impl Fn(Decimal) -> String) -> String {
    let limit = (stop.limit).map(|limit| format!(", {} limit", at(limit)));
    let moves = (stop.adjust.as_ref())
        .map(|adjust| format!(", moved by {}", spelled(&serde_json::json!(adjust))));
    let oca = (!oca.is_cancel()).then(|| {
        let mode = spelled(&serde_json::json!(oca));
        format!(", its pair on {mode}")
    });
    [Some(at(stop.price)), limit, moves, oca]
        .into_iter()
        .flatten()
        .collect()
}

/// `SL1`, `TP2` as the card's own rows name them.
fn held_leg(label: &str, alone: bool) -> String {
    let (word, n) = match (label.strip_prefix("SL"), label.strip_prefix("TP")) {
        (Some(n), _) => ("stop", n),
        (_, Some(n)) => ("take profit", n),
        _ => return label.to_string(),
    };
    if alone {
        word.into()
    } else {
        format!("exit {n} {word}")
    }
}

/// `price` as it is, to two decimals at least: a net, or what an option's strike and
/// premium come to, is on no contract's tick.
fn exact(price: Decimal) -> String {
    let price = price.normalize();
    format!("{price:.0$}", price.scale().max(2) as usize)
}

fn decimal(value: &Value) -> Option<Decimal> {
    value.as_str()?.parse().ok()
}

/// A percent, `1.8%`.
fn pct(value: Decimal) -> String {
    format!("{}%", value.normalize())
}

/// An order's stakes: what it does, on which account and to which position,
/// its size, share of buying power, stops and risk, and a row for each term
/// that is not plain. Every card of an order is this one.
#[must_use]
pub fn of_order(inputs: &OrderInputs<'_>) -> Stakes {
    let (kind, stands) = (inputs.kind, inputs.stands);
    let item = kind.item();
    let class = item.class();
    let none = Value::Null;
    let (preview, refused) = match inputs.preview {
        Ok(preview) => (preview, None),
        Err(why) => (&none, Some(why.as_str()).filter(|why| !why.is_empty())),
    };
    let point = decimal(&preview["contract"]["multiplier"])
        .or(stands.per_point)
        .or(match class {
            Some(InstrumentClass::Equity | InstrumentClass::Crypto) => Some(Decimal::ONE),
            _ => None,
        });
    // What a pair not quoted in dollars is paid in.
    let quoted = match kind.instrument() {
        Instrument::Crypto { pair } | Instrument::Forex { pair } => {
            (pair.split_once('/').map(|(_, quote)| quote)).filter(|quote| *quote != "USD")
        }
        _ => None,
    };
    let spread = !kind.legs().is_empty();
    let entry = kind.entry();
    let qty = kind.qty();
    let side = face(kind).map_or(Side::Buy, |face| face.side);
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
    let cost = dollars
        .or_else(|| Some(qty * priced? * point?))
        .or_else(|| decimal(&preview["notional"]).filter(|_| at_market));
    let quoted = quoted.filter(|_| dollars.is_none());
    let notional = cost.filter(|_| quoted.is_none());
    let money = |n: Decimal| match quoted {
        Some(quote) => format!("{} {quote}", shares(n)),
        None => usd(n.round_dp(2)),
    };
    let moves = stands.moves.as_deref().unwrap_or_default();
    let moved = moves.first().filter(|_| !spread);
    let reduces = moved.is_some_and(Moved::reduces);
    // A stop protects, and needs none.
    let protective = entry.is_none_or(Exec::is_stop);
    let opens = !spread && !reduces && !protective;
    let effect = match kind {
        OrderKind::Order { effect, .. } => *effect,
        OrderKind::Spread { .. } => None,
    };
    // It says it closes, or sells what may be held: no opening order as far as is known.
    let unsure = opens
        && stands.moves.is_none()
        && match effect {
            Some(PositionIntentEffect::Open) => false,
            Some(PositionIntentEffect::Close) => true,
            None => side == Side::Sell,
        };
    let spends = !reduces && !protective && !unsure;
    let buying_power_pct = notional.filter(|_| spends).and_then(|n| {
        let power = buying_power_of(inputs.money, class?)?;
        funds_pct(Decimal::ONE, n, Decimal::ONE, power)
    });
    let (OrderKind::Order { exits, .. } | OrderKind::Spread { exits, .. }) = kind;
    let stops: Vec<Decimal> = exits.iter().map(|t| t.stop.price).collect();
    let anchor = priced.or_else(|| {
        let whole = cost?;
        whole.checked_div(qty.checked_mul(point?)?)
    });
    let stop_risk = (!stops.is_empty())
        .then(|| {
            let anchor = anchor?;
            let point = point?;
            exits.iter().try_fold(Decimal::ZERO, |sum, t| {
                sum.checked_add(t.qty.checked_mul((anchor - t.stop.price).abs())? * point)
            })
        })
        .flatten();
    let payoff = &preview["payoff"];
    // A stop bounds no loss: what can be lost is said beside the risk to the stop.
    let max_loss = (spread && payoff.is_object()).then(|| decimal(&payoff["max_loss"]));
    let unstated =
        spread && stops.is_empty() && payoff.is_null() && class == Some(InstrumentClass::Option);
    let risk = stop_risk.or(max_loss.flatten()).map(|r| r.round_dp(2));
    let fee = decimal(&preview["fee"]);
    // A net moves by its own tick, not a leg's.
    let at = |p: Decimal| if spread { exact(p) } else { px(&item, p) };
    let on = contract(kind.instrument());
    let naked = (stands.naked == Some(true)).then(|| match (kind.instrument(), priced) {
        (Instrument::Option { strike, .. }, Some(premium)) => {
            format!("unlimited above {}", exact(strike + premium))
        }
        _ => "unlimited".into(),
    });
    // Why a figure a trader would look for is not there.
    let unknown = |why: &str| format!("Not known: {}", why.trim_end_matches('.'));
    let unpriced = if point.is_none() {
        Some(unknown(&format!("no point value stated for {on}")))
    } else if at_market && entry.is_some() && inputs.preview.is_ok() {
        Some(unknown(&format!("no quote for {on}")))
    } else {
        refused.map(unknown)
    };

    // An order that follows the quote is priced again as it is sent, and its exits
    // with it: a figure is said as it stood.
    let stood = inputs.track.map_or("", |_| "about ");
    let as_stood = |n: Decimal| capital(&format!("{stood}{}", money(n)));

    let mut clauses = Vec::new();
    let line = words(kind, &item);
    let lead = match (spread, &line) {
        (true, Some(line)) => line.clone(),
        _ => {
            let what = match dollars {
                Some(n) => format!("{} of {on}", usd(n)),
                None => format!("{} {on}", shares(qty)),
            };
            let rests = entry.map_or("on its exits".into(), |exec| resting(exec, at));
            format!("{} {what}{} {rests}", side_case(side), to(effect))
        }
    };
    clauses.push(match on_account(inputs.account) {
        Some(account) => format!("{lead} on {account}"),
        None => lead,
    });
    let position = moved.and_then(|moved| moving(moved, &on, dollars.is_none()));
    clauses.extend(position.clone());
    if unsure {
        clauses.push(format!("what the account holds of {on} is not known"));
    }
    clauses.extend(legs_effect(kind.legs()));
    if let Some(n) = cost {
        let about = if at_market { "about " } else { stood };
        clauses.push(format!("{about}{}", money(n)));
    }
    if let Some(p) = buying_power_pct {
        clauses.push(format!("{} of buying power", pct(p)));
    }
    if spread {
        match max_loss {
            Some(Some(loss)) => clauses.push(format!("max loss {stood}{}", money(loss))),
            Some(None) => clauses.push("max loss unbounded".into()),
            None if unstated => clauses.push("max loss not known".into()),
            None => {}
        }
        clauses.extend(stop_risk.map(|r| format!("risk {stood}{}", money(r))));
    } else if opens {
        match stops.as_slice() {
            [] if unsure => {}
            [] => clauses.push("no stop".into()),
            [one] => clauses.push(format!("stop {}", at(*one))),
            many => clauses.push(format!(
                "stops {}",
                many.iter().map(|p| at(*p)).collect::<Vec<_>>().join(", ")
            )),
        }
        clauses.extend(risk.map(|r| format!("risk {stood}{}", money(r))));
        clauses.extend(naked.as_ref().map(|words| format!("risk {words}")));
    }

    let mut details = Vec::new();
    details.extend(line.map(|line| row("Order", line)));
    for (i, leg) in kind.legs().iter().enumerate() {
        let does = moves.get(i).filter(|moved| {
            !moved.held.is_zero()
                || !moved.working.is_empty()
                || leg.effect == Some(PositionIntentEffect::Close)
        });
        let contract = contract(&leg.instrument);
        let traded = shares(qty * Decimal::from(leg.ratio));
        let head = format!(
            "{} {traded} {contract}{}",
            side_case(leg.side),
            to(leg.effect)
        );
        details.push(StakeRow {
            // It says it closes, and would not.
            warn: does
                .is_some_and(|m| leg.effect == Some(PositionIntentEffect::Close) && !m.reduces()),
            ..row(
                &format!("Leg {}", i + 1),
                match does.and_then(|moved| moving(moved, &contract, true)) {
                    Some(does) => format!("{head} · {does}"),
                    None => head,
                },
            )
        });
    }
    if unsure {
        let why = unknown(&format!("what the account holds of {on}"));
        details.push(warned("Position", &why));
    }
    if let (Some(position), Some(moved)) = (position, moved) {
        // It leaves the account on the other side of flat, or short from it.
        let turns = match moved.side {
            Side::Buy => moved.held < Decimal::ZERO && moved.after() > Decimal::ZERO,
            Side::Sell => moved.held >= Decimal::ZERO && moved.after() < Decimal::ZERO,
        };
        details.push(StakeRow {
            warn: turns,
            ..row("Position", capital(&position))
        });
    }
    match entry {
        Some(Exec::StopLimit { limit, .. } | Exec::Lit { limit, .. }) => {
            details.push(row("Limit", at(*limit)));
        }
        Some(Exec::TrailingStop(trail)) => details.push(row("Trail", trailing(*trail))),
        Some(Exec::TrailingStopLimit {
            trail,
            limit_offset,
        }) => {
            details.push(row("Trail", trailing(*trail)));
            details.push(row(
                "Limit",
                format!("{} from the stop", exact(*limit_offset)),
            ));
        }
        Some(vol @ Exec::Vol { .. }) => {
            details.push(row("Volatility", spelled(&serde_json::json!(vol)["Vol"])));
        }
        _ => {}
    }
    details.extend(kind.chase().map(|chase| {
        let then = match chase.then {
            ChaseEnd::Hold => "rests there",
            ChaseEnd::Cancel => "is cancelled",
            ChaseEnd::Cross => "crosses the market",
        };
        let (step, cap) = (at(chase.step), at(chase.cap));
        let every = chase.every_secs;
        row(
            "Walk",
            format!("{step} every {every} s to {cap}, then {then}"),
        )
    }));
    let label = match (class, side) {
        (Some(InstrumentClass::Future), _) => "Notional",
        (_, Side::Buy) => "Cost",
        (_, Side::Sell) => "Proceeds",
    };
    match cost {
        Some(n) => details.push(row(label, as_stood(n))),
        None => details.extend((unpriced.clone()).map(|why| row(label, why))),
    }
    if let Some(p) = buying_power_pct {
        details.push(row("Buying power", pct(p)));
    }
    let alone = matches!(exits.as_slice(), [one] if one.qty == qty);
    if let ([one], true) = (exits.as_slice(), alone) {
        details.push(row("Stop", stopping(&one.stop, one.oca, at)));
        details.extend(one.take.map(|take| row("Take profit", at(take))));
    }
    for (i, t) in exits.iter().enumerate().filter(|_| !alone) {
        let of = if spread {
            combos_of(t.qty)
        } else {
            sized(t.qty, &item)
        };
        let take = t.take.map_or("no take profit".into(), |take| {
            format!("take profit {}", at(take))
        });
        let stop = stopping(&t.stop, t.oca, at);
        let exit = format!("{of}: {take}, stop {stop}");
        details.push(row(&format!("Exit {}", i + 1), exit));
    }
    if stops.is_empty() && opens && !unsure {
        details.push(warned("Stop", "None"));
    }
    match max_loss {
        Some(None) => details.push(warned("Max loss", "Unbounded")),
        Some(Some(loss)) => details.push(row("Max loss", as_stood(loss))),
        None if unstated => details.push(warned(
            "Max loss",
            &refused.map_or_else(|| "Not known".into(), unknown),
        )),
        None => {}
    }
    match stop_risk {
        Some(r) => details.push(row("Risk to stop", as_stood(r))),
        None if stops.is_empty() => {}
        None => details.extend(unpriced.map(|why| row("Risk to stop", why))),
    }
    if stands.naked.is_none() && sells_calls(kind) {
        let why = unknown("what the account holds to cover it");
        details.push(warned("Risk", &why));
    }
    details.extend(naked.map(|words| warned("Risk", &capital(&words))));
    details.extend(hours(kind, inputs.now).map(|hours| row("Session", hours)));
    details.extend(standing(kind.tif()).map(|tif| row("Time in force", tif)));
    details.extend(conditions(kind));
    if !inputs.taji_holds.is_empty() {
        let legs: Vec<String> = (inputs.taji_holds.iter())
            .map(|label| held_leg(label, alone))
            .collect();
        let held = format!("{}, only while Taji runs", legs.join(", "));
        details.push(warned("Held by Taji", &capital(&held)));
    }
    details.extend(inputs.track.map(|track| {
        let side = match track {
            Track::Bid => "bid",
            Track::Mid => "mid",
            Track::Ask => "ask",
        };
        // A spread's exits are at nets of their own.
        let exits = if spread || exits.is_empty() {
            ""
        } else {
            ", and its exits with it"
        };
        row("Price", format!("Follows the {side} until sent{exits}"))
    }));
    details.extend((stands.broken.as_deref()).map(|line| warned("Notice", line)));
    details.extend(fee.map(|f| row("Estimated fee", usd(f))));

    Stakes {
        verb: if inputs.replaces {
            "Replace order"
        } else {
            "Place order"
        }
        .into(),
        sentence: clauses.join(" · "),
        side: side_of_row(inputs.account),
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

/// How many of a spread's legs open and close; `None` where one does not say.
fn legs_effect(legs: &[Leg]) -> Option<String> {
    let closes = legs
        .iter()
        .map(|leg| Some(leg.effect? == PositionIntentEffect::Close))
        .collect::<Option<Vec<bool>>>()?;
    let closing = closes.iter().filter(|closes| **closes).count();
    match (closing, closes.len() - closing) {
        (0, 0) => None,
        (0, opens) => Some(format!("opens {opens} legs")),
        (closes, 0) => Some(format!("closes {closes} legs")),
        (closes, opens) => Some(format!("closes {closes} legs, opens {opens}")),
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
            details.push(row("Applies to", text("class") + &text("product")));
            if text("kind") == "data" {
                let listed = (body["value"].as_array().into_iter().flatten())
                    .filter_map(Value::as_str)
                    .map(named)
                    .collect::<Vec<_>>()
                    .join(", ");
                details.push(row("Asks first", listed));
                "Change which data sources are asked first".into()
            } else {
                details.push(row("Sends to", text("value")));
                "Change which account orders go to".into()
            }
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

    /// What a card is made from beside its order: a preview that states
    /// nothing, on an account and a position nothing read, at noon in New York.
    struct Beside {
        preview: Result<Value, String>,
        money: Value,
        account: Value,
        stands: Stands,
        taji_holds: Vec<String>,
        track: Option<Track>,
        rationale: Option<String>,
        replaces: bool,
        now: &'static str,
    }

    const NOON: &str = "2026-11-17T17:00:00Z";

    impl Default for Beside {
        fn default() -> Self {
            Self {
                preview: Ok(Value::Null),
                money: Value::Null,
                account: Value::Null,
                stands: Stands::default(),
                taji_holds: Vec::new(),
                track: None,
                rationale: None,
                replaces: false,
                now: NOON,
            }
        }
    }

    fn card(kind: &OrderKind, beside: Beside) -> Stakes {
        of_order(&OrderInputs {
            kind,
            preview: &beside.preview,
            money: &beside.money,
            account: &beside.account,
            stands: &beside.stands,
            taji_holds: &beside.taji_holds,
            track: beside.track,
            rationale: beside.rationale,
            replaces: beside.replaces,
            now: beside.now.parse().expect("an instant"),
        })
    }

    fn figured(kind: &OrderKind, preview: &Value, money: &Value) -> Stakes {
        let (preview, money) = (Ok(preview.clone()), money.clone());
        card(
            kind,
            Beside {
                preview,
                money,
                ..Beside::default()
            },
        )
    }

    fn moves(held: &str, side: Side, qty: &str, working: &[&str]) -> Stands {
        Stands {
            moves: Some(vec![Moved {
                held: d(held),
                side,
                qty: d(qty),
                working: working.iter().map(|qty| d(qty)).collect(),
            }]),
            ..Stands::default()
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
    /// opening order with no stop is warned of. The sentence names the account
    /// by its name, never its handle, and whether it is live, once. A pair not
    /// quoted in dollars costs its quote's currency, never dollars.
    #[test]
    fn an_orders_stakes_read_its_account_dollars_share_stop_and_risk() {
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
        for (case, order, stands, preview, money, sentence, figures, stops, details) in [
            (
                "a limit buy with no stop",
                limit("185", "Buy"),
                Stands::default(),
                json!({ "fee": "0" }),
                json!({ "buying_power": "102777.78" }),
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
                bracket.clone(),
                Stands::default(),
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
                    ("Take profit", "195.00", false),
                    ("Risk to stop", "$29.00", false),
                ],
            ),
            (
                "a market order, about its preview's notional",
                market(),
                Stands::default(),
                json!({ "notional": "1849.50" }),
                json!({ "buying_power": "100000" }),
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
                "a sell that reduces the position",
                limit("190", "Sell"),
                moves("25", Side::Sell, "10", &[]),
                Value::Null,
                json!({ "buying_power": "100000" }),
                "Sell 10 AAPL at 190.00 limit · reduces your position from 25 to 15 · $1,900.00",
                [Some("1900"), None, None, None],
                vec![],
                vec![
                    (
                        "Order",
                        "AAPL · SELL · LIMIT 190.00 · 10 shares · DAY",
                        false,
                    ),
                    ("Position", "Reduces your position from 25 to 15", false),
                    ("Proceeds", "$1,900.00", false),
                ],
            ),
            (
                "a market order with every figure unknown",
                market(),
                Stands::default(),
                Value::Null,
                Value::Null,
                "Buy 10 AAPL at market · no stop",
                [None, None, None, None],
                vec![],
                vec![
                    ("Order", "AAPL · BUY · MARKET · 10 shares · DAY", false),
                    ("Cost", "Not known: no quote for AAPL", false),
                    ("Stop", "None", true),
                ],
            ),
            (
                "a future with no multiplier",
                future,
                Stands::default(),
                Value::Null,
                json!({ "buying_power": "100000" }),
                "Buy 1 ESZ26 at 6000.00 limit · no stop",
                [None, None, None, None],
                vec![],
                vec![
                    (
                        "Order",
                        "ESZ26 · BUY · LIMIT 6000.00 · 1 contract · DAY",
                        false,
                    ),
                    (
                        "Notional",
                        "Not known: no point value stated for ESZ26",
                        false,
                    ),
                    ("Stop", "None", true),
                ],
            ),
        ] {
            let stakes = card(
                &order,
                Beside {
                    preview: Ok(preview),
                    money,
                    stands,
                    ..Beside::default()
                },
            );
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
        let stakes = card(
            &bracket,
            Beside {
                track: Some(Track::Mid),
                ..Beside::default()
            },
        );
        assert_eq!(
            stakes.sentence,
            "Buy 10 AAPL at 185.00 limit · about $1,850.00 · stop 182.10 · risk about $29.00",
            "it follows the quote"
        );
        let order = limit("185", "Buy");
        let stakes = card(
            &order,
            Beside {
                replaces: true,
                rationale: Some("Breakout over 184".into()),
                ..Beside::default()
            },
        );
        assert_eq!(stakes.verb, "Replace order", "a replacing draft");
        assert_eq!(stakes.rationale.as_deref(), Some("Breakout over 184"));

        for (row, said) in [
            (
                json!({ "id": "a1", "brokerage": "alpaca", "live": true }),
                "Alpaca (live)",
            ),
            (
                json!({ "id": "a1", "brokerage": "alpaca", "alias": "IRA", "live": false }),
                "IRA (paper)",
            ),
            (
                json!({ "id": "a1", "brokerage": "alpaca", "alias": "Alpaca paper ····0007", "live": false }),
                "Alpaca paper ····0007",
            ),
        ] {
            let beside = Beside {
                account: row,
                ..Beside::default()
            };
            let sentence = card(&order, beside).sentence;
            let head = format!("Buy 10 AAPL at 185.00 limit on {said} · $1,850.00");
            assert!(sentence.starts_with(&head), "{sentence}");
        }

        for (pair, cost, dollars) in [
            ("BTC/USD", "$1,000.00", Some(d("1000.00"))),
            ("ETH/BTC", "1,000 BTC", None),
        ] {
            let order = kind(json!({ "Order": {
                "instrument": { "Crypto": { "pair": pair } }, "side": "Buy", "qty": "2",
                "entry": { "Limit": "500.00" }, "tif": "Gtc" } }));
            let stakes = card(&order, Beside::default());
            assert_eq!(stakes.notional, dollars, "{pair}");
            assert!(
                labelled(&stakes).contains(&("Cost", cost, false)),
                "{stakes:?}"
            );
        }
    }

    /// The sentence and `Position` say what the order does to the position in
    /// shares, what else working on its side it counted among them; one that
    /// reduces it has no stop clause and no share of buying power, and one past
    /// flat has both and is marked.
    #[test]
    fn the_position_is_said_in_shares_with_what_else_is_working() {
        for (held, side, qty, working, said, reduces, marked) in [
            ("0", Side::Buy, "60", &[][..], None, false, false),
            (
                "0",
                Side::Buy,
                "60",
                &["40"],
                Some("opens a long of 100; a buy of 40 is already working"),
                false,
                false,
            ),
            (
                "0",
                Side::Sell,
                "50",
                &[],
                Some("opens a short of 50"),
                false,
                true,
            ),
            (
                "100",
                Side::Buy,
                "10",
                &[],
                Some("adds to 100 AAPL"),
                false,
                false,
            ),
            (
                "-50",
                Side::Sell,
                "10",
                &[],
                Some("adds to a short of 50"),
                false,
                false,
            ),
            (
                "100",
                Side::Sell,
                "60",
                &[],
                Some("reduces your position from 100 to 40"),
                true,
                false,
            ),
            (
                "-50",
                Side::Buy,
                "30",
                &[],
                Some("reduces your short from 50 to 20"),
                true,
                false,
            ),
            (
                "100",
                Side::Sell,
                "100",
                &[],
                Some("closes your position"),
                true,
                false,
            ),
            (
                "100",
                Side::Sell,
                "150",
                &[],
                Some("closes your position and opens a short of 50"),
                false,
                true,
            ),
            (
                "-50",
                Side::Buy,
                "80",
                &[],
                Some("closes your position and opens a long of 30"),
                false,
                true,
            ),
            (
                "100",
                Side::Sell,
                "60",
                &["30"],
                Some("reduces your position from 100 to 10; a sell of 30 is already working"),
                true,
                false,
            ),
            (
                "100",
                Side::Sell,
                "100",
                &["60", "40"],
                Some(
                    "closes your position and opens a short of 100; sells of 100 are already working",
                ),
                false,
                true,
            ),
        ] {
            let word = if side == Side::Buy { "Buy" } else { "Sell" };
            let order = aapl(json!({ "Limit": "190" }), word, qty, json!([]));
            let stakes = card(
                &order,
                Beside {
                    money: json!({ "buying_power": "100000" }),
                    stands: moves(held, side, qty, working),
                    ..Beside::default()
                },
            );
            let dollars = usd(d(qty) * d("190"));
            let at = format!("{word} {qty} AAPL at 190.00 limit");
            let said = said.map(str::to_string);
            let head = match &said {
                Some(said) => format!("{at} · {said} · {dollars}"),
                None => format!("{at} · {dollars}"),
            };
            let sentence = &stakes.sentence;
            assert!(sentence.starts_with(&head), "{held} held: {sentence}");
            let row = labelled(&stakes)
                .into_iter()
                .find(|row| row.0 == "Position");
            let drawn = said.map(|said| capital(&said));
            assert_eq!(
                row,
                drawn.as_deref().map(|said| ("Position", said, marked)),
                "{held} held: {sentence}"
            );
            assert_eq!(
                (
                    sentence.contains("no stop"),
                    stakes.buying_power_pct.is_some()
                ),
                (!reduces, !reduces),
                "{held} held: {sentence}"
            );
        }
    }

    /// Each thing that is not plain has its row, and what a trader would look
    /// for and Taji does not know says why.
    #[test]
    fn a_term_that_is_not_plain_has_its_row() {
        let limit = || aapl(json!({ "Limit": "185" }), "Buy", "10", json!([]));
        let session = |word: &str| {
            let mut order = json!(limit());
            order["Order"]["session"] = json!(word);
            kind(order)
        };
        let call = || {
            kind(json!({ "Order": {
                "instrument": { "Option": { "root": "SPY", "expiry": "2026-12-18",
                    "strike": "100", "right": "Call" } },
                "side": "Sell", "qty": "1", "entry": { "Limit": "5" }, "tif": "Day" } }))
        };
        let bracket = |qty: &str, exits| aapl(json!({ "Limit": "185" }), "Buy", qty, exits);
        let one = || {
            bracket(
                "10",
                json!([{ "qty": "10", "take": "195", "stop": { "price": "182" } }]),
            )
        };
        let two = || {
            bracket(
                "10",
                json!([
                    { "qty": "6", "take": "190", "stop": { "price": "182", "limit": "181.50" } },
                    { "qty": "4", "stop": { "price": "180" } },
                ]),
            )
        };
        let held = |legs: &[&str]| Beside {
            taji_holds: legs.iter().map(ToString::to_string).collect(),
            ..Beside::default()
        };
        let at = |now| Beside {
            now,
            ..Beside::default()
        };
        let refused = || Beside {
            preview: Err("no market data.".into()),
            ..Beside::default()
        };
        let follows = || Beside {
            track: Some(Track::Bid),
            ..Beside::default()
        };
        let stands = |stands| Beside {
            stands,
            ..Beside::default()
        };
        let market = || aapl(json!("Market"), "Buy", "10", json!([]));
        let naked = || Stands {
            naked: Some(true),
            ..moves("0", Side::Sell, "1", &[])
        };
        for (order, beside, want) in [
            (
                market(),
                at(NOON),
                ("Cost", "Not known: no quote for AAPL", false),
            ),
            (
                aapl(
                    json!({ "StopLimit": { "stop": "185", "limit": "186" } }),
                    "Buy",
                    "10",
                    json!([]),
                ),
                at(NOON),
                ("Limit", "186.00", false),
            ),
            (
                limit(),
                at("2026-11-21T02:00:00Z"),
                ("Session", "Regular hours, from Mon 09:30 ET", false),
            ),
            (
                call(),
                at("2026-11-20T21:20:00Z"),
                ("Session", "Regular hours, from Mon 09:30 ET", false),
            ),
            (
                session("extended"),
                at(NOON),
                ("Session", "Extended hours, 04:00 to 20:00 ET", false),
            ),
            (
                session("extended"),
                at("2026-11-21T17:00:00Z"),
                (
                    "Session",
                    "Extended hours, 04:00 to 20:00 ET, from Mon",
                    false,
                ),
            ),
            (
                session("24h"),
                at(NOON),
                ("Session", "24 hours, 20:00 to 20:00 ET", false),
            ),
            (
                one(),
                held(&["TP1", "SL1"]),
                (
                    "Held by Taji",
                    "Take profit, stop, only while Taji runs",
                    true,
                ),
            ),
            (
                two(),
                held(&["SL2"]),
                ("Held by Taji", "Exit 2 stop, only while Taji runs", true),
            ),
            (
                two(),
                at(NOON),
                (
                    "Exit 1",
                    "6 shares: take profit 190.00, stop 182.00, 181.50 limit",
                    false,
                ),
            ),
            (
                two(),
                at(NOON),
                ("Exit 2", "4 shares: no take profit, stop 180.00", false),
            ),
            (one(), at(NOON), ("Take profit", "195.00", false)),
            (
                limit(),
                Beside {
                    track: Some(Track::Mid),
                    ..Beside::default()
                },
                ("Price", "Follows the mid until sent", false),
            ),
            (
                one(),
                follows(),
                (
                    "Price",
                    "Follows the bid until sent, and its exits with it",
                    false,
                ),
            ),
            (one(), follows(), ("Cost", "About $1,850.00", false)),
            (one(), follows(), ("Risk to stop", "About $30.00", false)),
            (
                limit(),
                stands(Stands {
                    broken: Some("Taji shows 100 AAPL, Alpaca shows 90.".into()),
                    ..Stands::default()
                }),
                ("Notice", "Taji shows 100 AAPL, Alpaca shows 90.", true),
            ),
            (
                call(),
                stands(naked()),
                ("Risk", "Unlimited above 105.00", true),
            ),
            (
                call(),
                at(NOON),
                (
                    "Risk",
                    "Not known: what the account holds to cover it",
                    true,
                ),
            ),
            (
                market(),
                refused(),
                ("Cost", "Not known: no market data", false),
            ),
            (
                spread(),
                refused(),
                ("Max loss", "Not known: no market data", true),
            ),
        ] {
            let stakes = card(&order, beside);
            assert!(
                labelled(&stakes).contains(&want),
                "no {want:?} in {stakes:?}"
            );
        }
        // Options on SPY trade a quarter hour past the stocks' close, half days too.
        for now in ["2026-11-20T21:05:00Z", "2026-12-24T18:05:00Z"] {
            let stakes = card(&call(), at(now));
            let session = (labelled(&stakes).into_iter()).find(|(label, ..)| *label == "Session");
            assert_eq!(session, None, "{now}: it trades now");
        }
    }

    /// A card's prices and its worst case are the order's own: a spread's exits and a
    /// chase's step at the net's tick, not a leg's, and a trail and its limit as they are
    /// sent; the most a spread can lose said over whatever stop; a naked call's break-even
    /// to the cent; a sale in dollars of what is held no opening order, of no size it opens,
    /// and one of what is not known to be held neither, unless it says it opens, nor one
    /// that says it closes.
    #[test]
    fn a_card_rounds_no_net_and_hides_no_unbounded_loss() {
        let spread = |root: &str, right: &str, (first, second): (u32, u32), ratio: u32, exits| {
            kind(json!({ "Spread": {
                "legs": [
                    { "instrument": format!("option:{root}261016{right}0{first}000"), "side": "Buy", "ratio": 1 },
                    { "instrument": format!("option:{root}261016{right}0{second}000"), "side": "Sell", "ratio": ratio },
                ],
                "qty": "2", "net": { "Credit": "2.15" }, "tif": "Day", "exits": [exits],
                "chase": { "every_secs": 5, "step": "0.01", "cap": "2.01", "then": "hold" } } }))
        };
        for (root, take, stop) in [("SPXW", "1.05", "4.35"), ("RUTW", "1.07", "4.29")] {
            let exits = json!({ "qty": "2", "take": take, "stop": { "price": stop } });
            let order = spread(root, "P", (4950, 5000), 1, exits);
            let stakes = card(&order, Beside::default());
            let rows = labelled(&stakes);
            for want in [
                ("Stop", stop, false),
                ("Take profit", take, false),
                ("Walk", "0.01 every 5 s to 2.01, then rests there", false),
            ] {
                assert!(rows.contains(&want), "{root}: {rows:?}");
            }
        }

        let exits = json!({ "qty": "2", "take": "0.60", "stop": { "price": "2.50" } });
        let ratio = spread("SPY", "C", (5000, 5100), 2, exits);
        for (max_loss, said, row) in [
            (Value::Null, "max loss unbounded · risk $70.00", "Unbounded"),
            (
                json!("1000"),
                "max loss $1,000.00 · risk $70.00",
                "$1,000.00",
            ),
        ] {
            let preview =
                json!({ "contract": { "multiplier": "100" }, "payoff": { "max_loss": max_loss } });
            let stakes = figured(&ratio, &preview, &Value::Null);
            assert!(stakes.sentence.ends_with(said), "{}", stakes.sentence);
            let rows = labelled(&stakes);
            let worst = rows.iter().find(|(label, ..)| *label == "Max loss");
            assert_eq!(
                worst.map(|(_, value, warn)| (*value, *warn)),
                Some((row, max_loss.is_null()))
            );
            assert!(
                rows.contains(&("Risk to stop", "$70.00", false)),
                "{rows:?}"
            );
        }

        for (strike, premium, above) in [("150", "1.23", "151.23"), ("152.5", "2.99", "155.49")] {
            let call = kind(json!({ "Order": {
                "instrument": { "Option": { "root": "AAPL", "expiry": "2026-12-18",
                    "strike": strike, "right": "Call" } }, "side": "Sell", "qty": "1",
                "entry": { "Limit": premium }, "tif": "Day" } }));
            let stands = Stands {
                naked: Some(true),
                ..Stands::default()
            };
            let said = card(
                &call,
                Beside {
                    stands,
                    ..Beside::default()
                },
            )
            .sentence;
            assert!(said.contains(&format!("unlimited above {above}")), "{said}");
        }

        for (held, working, does) in [
            (
                "100",
                &[][..],
                "Sell $500.00 of AAPL at market · reduces your position · $500.00",
            ),
            (
                "0",
                &[],
                "Sell $500.00 of AAPL at market · opens a short · $500.00",
            ),
            (
                "0",
                &["5"],
                "Sell $500.00 of AAPL at market · opens a short; a sell of 5 is already working · $500.00",
            ),
        ] {
            let dollars = kind(json!({ "Order": {
                "instrument": { "Equity": { "symbol": "AAPL" } }, "side": "Sell", "qty": "0",
                "notional": "500", "entry": "Market", "tif": "Day" } }));
            let stands = moves(held, Side::Sell, "0", working);
            let said = card(
                &dollars,
                Beside {
                    stands,
                    ..Beside::default()
                },
            )
            .sentence;
            assert!(said.starts_with(does), "{said}");
            assert_eq!(said.contains("no stop"), held == "0", "{said}");
        }

        let unheard = card(
            &aapl(json!({ "Limit": "190" }), "Sell", "10", json!([])),
            Beside {
                money: json!({ "buying_power": "100000" }),
                ..Beside::default()
            },
        );
        assert_eq!(
            unheard.sentence,
            "Sell 10 AAPL at 190.00 limit · what the account holds of AAPL is not known · $1,900.00"
        );
        let row = (
            "Position",
            "Not known: what the account holds of AAPL",
            true,
        );
        assert!(labelled(&unheard).contains(&row), "{unheard:?}");

        let option = |right: &str, entry: Value| {
            kind(json!({ "Order": {
                "instrument": { "Option": { "root": "SPXW", "expiry": "2026-12-18",
                    "strike": "6900", "right": right } }, "side": "Sell", "qty": "1",
                "entry": entry, "effect": "Open", "tif": "Day" } }))
        };
        let put = card(
            &option("Put", json!({ "Limit": "3.05" })),
            Beside::default(),
        );
        assert!(labelled(&put).contains(&("Stop", "None", true)), "{put:?}");
        let trail = json!({ "TrailingStop": { "Amount": "3.05" } });
        let trail = card(&option("Call", trail), Beside::default()).sentence;
        assert!(trail.contains("on a trailing stop of 3.05"), "{trail}");
        let limited = json!({ "TrailingStopLimit": { "trail": { "Amount": "3.05" },
            "limit_offset": "3.05" } });
        let limited = card(&option("Call", limited), Beside::default());
        let row = ("Limit", "3.05 from the stop", false);
        assert!(labelled(&limited).contains(&row), "{limited:?}");
        let mut closes = option("Put", json!({ "Limit": "3.00" }));
        if let OrderKind::Order { side, effect, .. } = &mut closes {
            (*side, *effect) = (Side::Buy, Some(PositionIntentEffect::Close));
        }
        let closes = card(&closes, Beside::default()).sentence;
        assert!(
            !closes.contains("no stop"),
            "it closes what it can: {closes}"
        );
    }

    /// Every member an order can differ in, down to a stop's limit and each
    /// condition a venue holds, changes the sentence or a row: one that does not
    /// is approved unseen. The members are the wire schema's, so a new one fails
    /// here until it is said. No two rows of a card share a label.
    #[test]
    fn every_term_of_an_order_is_on_its_card() {
        let order = json!({ "Order": {
            "instrument": { "Equity": { "symbol": "AAPL" } }, "side": "Buy", "qty": "10",
            "entry": { "Limit": "185" }, "tif": "Day", "session": "regular",
            "exits": [{ "qty": "10", "take": "195", "stop": { "price": "182" } }],
            "chase": { "every_secs": 5, "step": "0.01", "cap": "186", "then": "hold" } } });
        let leg = |strike: u32, side: &str| {
            json!({ "side": side, "ratio": 1, "effect": "Open",
            "instrument": format!("option:SPY261016P00{strike}000") })
        };
        let spread = json!({ "Spread": {
            "legs": [leg(500, "Sell"), leg(495, "Buy")], "qty": "2", "net": { "Credit": "1.25" },
            "tif": "Day", "session": "regular",
            "exits": [{ "qty": "2", "take": "0.60", "stop": { "price": "2.50" } }],
            "chase": { "every_secs": 5, "step": "0.05", "cap": "1.00", "then": "hold" } } });
        let entry = |exec: Value| {
            let mut order = order.clone();
            order["Order"]["entry"] = exec;
            order
        };
        let vol = json!({ "Vol": { "volatility": "0.25", "per": "annual" } });
        let trailing = json!({ "TrailingStopLimit": {
            "trail": { "Percent": "2" }, "limit_offset": "0.10" } });
        let mut rows: Vec<(String, Value, String, Value)> = Vec::new();
        for (name, at, to) in [
            (
                "instrument",
                "/instrument",
                json!({ "Equity": { "symbol": "MSFT" } }),
            ),
            ("side", "/side", json!("Sell")),
            ("qty", "/qty", json!("11")),
            ("entry", "/entry", json!("Market")),
            ("exits", "/exits", json!([])),
            ("tif", "/tif", json!("Gtc")),
            ("session", "/session", json!("extended")),
            ("notional", "/notional", json!("500")),
            ("effect", "/effect", json!("Open")),
            (
                "constraints",
                "/constraints",
                json!({ "all_or_none": true }),
            ),
            ("chase", "/chase", Value::Null),
        ] {
            rows.push((
                format!("Order.{name}"),
                order.clone(),
                format!("/Order{at}"),
                to,
            ));
        }
        for (name, at, to) in [
            ("legs", "/legs", json!([leg(500, "Sell"), leg(490, "Buy")])),
            ("qty", "/qty", json!("3")),
            ("net", "/net", json!({ "Credit": "1.255" })),
            ("tif", "/tif", json!("Gtc")),
            ("session", "/session", json!("24h")),
            (
                "constraints",
                "/constraints",
                json!({ "all_or_none": true }),
            ),
            ("chase", "/chase", Value::Null),
            ("exits", "/exits", json!([])),
        ] {
            rows.push((
                format!("Spread.{name}"),
                spread.clone(),
                format!("/Spread{at}"),
                to,
            ));
        }
        for (name, to) in [
            ("instrument", json!("option:SPY261016C00500000")),
            ("side", json!("Buy")),
            ("ratio", json!(2)),
            ("effect", json!("Close")),
        ] {
            let at = format!("/Spread/legs/0/{name}");
            rows.push((format!("Leg.{name}"), spread.clone(), at, to));
        }
        let adjust = json!({ "at": "190", "to": { "Stop": "186" } });
        for (name, at, to) in [
            ("Tranche.qty", "qty", json!("5")),
            ("Tranche.take", "take", json!("196")),
            ("Tranche.stop", "stop", json!({ "price": "181" })),
            ("Tranche.oca", "oca", json!("reduce_non_block")),
            ("TrancheStop.price", "stop/price", json!("181")),
            ("TrancheStop.limit", "stop/limit", json!("181.50")),
            ("TrancheStop.adjust", "stop/adjust", adjust),
        ] {
            rows.push((
                name.into(),
                order.clone(),
                format!("/Order/exits/0/{at}"),
                to,
            ));
        }
        for (name, to) in [
            ("every_secs", json!(6)),
            ("step", json!("0.02")),
            ("cap", json!("187")),
            ("then", json!("cross")),
        ] {
            let at = format!("/Order/chase/{name}");
            rows.push((format!("Chase.{name}"), order.clone(), at, to));
        }
        for (name, from, at, to) in [
            (
                "Exec.Limit",
                json!({ "Limit": "185" }),
                "/Limit",
                json!("184"),
            ),
            ("Exec.Stop", json!({ "Stop": "185" }), "/Stop", json!("184")),
            (
                "Exec.StopLimit",
                json!({ "StopLimit": { "stop": "185", "limit": "186" } }),
                "/StopLimit/stop",
                json!("184"),
            ),
            (
                "Exec.StopLimit",
                json!({ "StopLimit": { "stop": "185", "limit": "186" } }),
                "/StopLimit/limit",
                json!("187"),
            ),
            ("Exec.Mit", json!({ "Mit": "185" }), "/Mit", json!("184")),
            (
                "Exec.Lit",
                json!({ "Lit": { "trigger": "185", "limit": "186" } }),
                "/Lit/trigger",
                json!("184"),
            ),
            (
                "Exec.Lit",
                json!({ "Lit": { "trigger": "185", "limit": "186" } }),
                "/Lit/limit",
                json!("187"),
            ),
            ("Exec.Loo", json!({ "Loo": "185" }), "/Loo", json!("184")),
            ("Exec.Loc", json!({ "Loc": "185" }), "/Loc", json!("184")),
            (
                "Exec.Auction",
                json!({ "Auction": "185" }),
                "/Auction",
                json!("184"),
            ),
            (
                "Exec.TrailingStop",
                json!({ "TrailingStop": { "Percent": "2" } }),
                "/TrailingStop",
                json!({ "Amount": "2" }),
            ),
            (
                "Exec.TrailingStop",
                json!({ "TrailingStop": { "Ticks": "2" } }),
                "/TrailingStop",
                json!({ "Ticks": "3" }),
            ),
            (
                "Exec.TrailingStopLimit",
                trailing.clone(),
                "/TrailingStopLimit/trail",
                json!({ "Percent": "3" }),
            ),
            (
                "Exec.TrailingStopLimit",
                trailing.clone(),
                "/TrailingStopLimit/limit_offset",
                json!("0.20"),
            ),
            ("Exec.Market", json!("Market"), "", json!("Mtl")),
            ("Exec.Mtl", json!("Mtl"), "", json!("Moo")),
            ("Exec.Moo", json!("Moo"), "", json!("Moc")),
            ("Exec.Moc", json!("Moc"), "", json!("Market")),
            ("Exec.Vol", vol.clone(), "/Vol/volatility", json!("0.30")),
            ("Exec.Vol", vol.clone(), "/Vol/per", json!("daily")),
            ("Exec.Vol", vol.clone(), "/Vol/continuous", json!(true)),
            ("Exec.Vol", vol.clone(), "/Vol/reference", json!("nbbo")),
        ] {
            rows.push((name.into(), entry(from), format!("/Order/entry{at}"), to));
        }
        let window = json!({ "start": "2026-11-17T15:00:00Z", "end": "2026-11-17T16:00:00Z" });
        let rule = json!([{ "symbol": "SPY", "predicate": "Gte", "price": "500" }]);
        for (name, to) in [
            ("all_or_none", json!(true)),
            ("activate", rule),
            ("activate_at", json!("2026-11-17T15:00:00Z")),
            ("trigger", json!("last")),
            ("rules_cancel", json!(true)),
            ("rules_outside_rth", json!(true)),
            ("route", json!("ARCA")),
            ("peg", json!("mid")),
            ("peg_offset", json!({ "Amount": "0.01" })),
            ("peg_offset_half", json!("0.005")),
            ("peg_min_qty", json!(5)),
            ("peg_compete_size", json!(100)),
            ("show_only", json!("5")),
            ("non_display", json!(true)),
            ("add_liquidity", json!(true)),
            ("book_only", json!(true)),
            ("discretionary_price", json!("0.05")),
            ("discretionary_to_limit", json!(true)),
            ("min_qty", json!(5)),
            ("sweep_to_fill", json!(true)),
            ("not_held", json!(true)),
            ("active", window),
            ("inactive", json!(true)),
            ("randomize_size", json!(true)),
            ("randomize_price", json!(true)),
            ("price_mgmt", json!(true)),
            ("marketable_to_bbo", json!(true)),
            ("imbalance_only", json!(true)),
            ("post_to_ats", json!(30)),
            ("duration_secs", json!(60)),
            ("scale", json!({ "level_size": 5, "increment": "0.10" })),
            (
                "algo",
                json!({ "strategy": "adaptive", "priority": "urgent" }),
            ),
            ("block", json!(true)),
            ("delta_hedge", json!(true)),
            ("do_not_reduce", json!(true)),
            ("tax_lot", json!("fifo")),
            ("activation_price", json!("184")),
            ("stop_link", json!("last")),
            ("limit_link", json!({ "basis": "last", "unit": "value" })),
            ("all_shares", json!(true)),
        ] {
            let at = "/Order/constraints".to_string();
            rows.push((
                format!("Constraints.{name}"),
                order.clone(),
                at,
                json!({ name: to }),
            ));
        }

        let said = |order: Value, name: &str| {
            let order = serde_json::from_value(order).unwrap_or_else(|err| panic!("{name}: {err}"));
            let stakes = card(&order, Beside::default());
            let mut labels: Vec<&str> = labelled(&stakes).iter().map(|row| row.0).collect();
            labels.sort_unstable();
            let count = labels.len();
            labels.dedup();
            assert_eq!(
                labels.len(),
                count,
                "{name}: two rows share a label: {stakes:?}"
            );
            let rows: Vec<String> = (stakes.details.iter())
                .map(|row| format!("{}: {}", row.label, row.value))
                .collect();
            (stakes.sentence, rows)
        };
        let mut unsaid = Vec::new();
        for (name, base, at, to) in &rows {
            let mut changed = base.clone();
            let (parent, member) = at.rsplit_once('/').expect("a pointer");
            changed
                .pointer_mut(parent)
                .unwrap_or_else(|| panic!("{name}: no {parent}"))[member] = to.clone();
            if said(base.clone(), name) == said(changed, name) {
                unsaid.push(format!("{name} ({at})"));
            }
        }
        assert!(
            unsaid.is_empty(),
            "on no row, sentence or label: {unsaid:?}"
        );

        let schema = json!(schemars::schema_for!(OrderKind));
        let keys = |value: &Value| -> Vec<String> {
            (value["properties"].as_object().into_iter().flatten())
                .map(|(key, _)| key.clone())
                .collect()
        };
        let variants = |of: &Value| -> Vec<(String, Value)> {
            let one = of["oneOf"]
                .as_array()
                .or(of["anyOf"].as_array())
                .into_iter()
                .flatten();
            one.flat_map(|one| {
                let words = (one["enum"].as_array().into_iter().flatten()).chain(one.get("const"));
                let bare = words
                    .filter_map(Value::as_str)
                    .map(|w| (w.to_string(), Value::Null));
                let shaped = (one["properties"].as_object().into_iter().flatten())
                    .map(|(name, body)| (name.clone(), body.clone()));
                bare.chain(shaped).collect::<Vec<_>>()
            })
            .collect()
        };
        let mut members: Vec<String> = (variants(&schema).iter())
            .flat_map(|(name, body)| {
                keys(body)
                    .into_iter()
                    .map(move |key| format!("{name}.{key}"))
            })
            .collect();
        for name in ["Leg", "Tranche", "TrancheStop", "Chase", "Constraints"] {
            let of = keys(&schema["$defs"][name]);
            assert!(!of.is_empty(), "the schema names no {name}");
            members.extend(of.into_iter().map(|key| format!("{name}.{key}")));
        }
        let execs = variants(&schema["$defs"]["Exec"]);
        assert!(execs.len() > 10, "{execs:?}");
        members.extend(execs.into_iter().map(|(name, _)| format!("Exec.{name}")));
        let missing: Vec<&String> = (members.iter())
            .filter(|member| !rows.iter().any(|(name, ..)| name == *member))
            .collect();
        assert!(missing.is_empty(), "no row here changes {missing:?}");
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
        let stakes = figured(&order, &preview, &Value::Null);
        let line = words(&order, &order.item()).expect("words");
        assert_eq!(
            stakes.sentence,
            format!("{line} · $250.00 · max loss $750.00")
        );
        assert_eq!(stakes.risk, Some(d("750")));
        assert!(labelled(&stakes).contains(&("Max loss", "$750.00", false)));

        let unbounded = json!({ "contract": { "multiplier": "100" },
            "payoff": { "max_loss": null } });
        let stakes = figured(&order, &unbounded, &Value::Null);
        assert_eq!(
            stakes.sentence,
            format!("{line} · $250.00 · max loss unbounded")
        );
        assert_eq!(stakes.risk, None);
        assert!(labelled(&stakes).contains(&("Max loss", "Unbounded", true)));

        // Legs that end apart, a calendar's or an SPX leg's against an SPXW's: no payoff.
        for none in [
            json!({ "contract": { "multiplier": "100" }, "payoff": null }),
            Value::Null,
        ] {
            let stakes = figured(&order, &none, &Value::Null);
            assert!(stakes.sentence.ends_with("max loss not known"));
            assert!(labelled(&stakes).contains(&("Max loss", "Not known", true)));
        }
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

    /// A link names its venue and its account's type. A preference says which it
    /// changes: the data sources asked first, or the account orders go to.
    #[test]
    fn a_link_reads_its_venue_and_account_type_and_a_preference_what_it_changes() {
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

        let prefer = |body: Value| of_act("link/prefer", &body, None, "");
        for (over, word) in [("class", "equity"), ("product", "news")] {
            let data = prefer(json!({ "kind": "data", over: word, "value": ["alpaca", "toy"] }));
            assert_eq!(data.verb, "Change routing preference");
            assert_eq!(data.sentence, "Change which data sources are asked first");
            assert_eq!(
                labelled(&data),
                [
                    ("Applies to", word, false),
                    ("Asks first", "Alpaca, Toy", false)
                ]
            );
        }
        let orders =
            prefer(json!({ "kind": "orders", "class": "option", "value": "alpaca:paper:PA1" }));
        assert_eq!(orders.verb, "Change routing preference");
        assert_eq!(orders.sentence, "Change which account orders go to");
        assert_eq!(
            labelled(&orders),
            [
                ("Applies to", "option", false),
                ("Sends to", "alpaca:paper:PA1", false)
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
