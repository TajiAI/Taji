//! What the strategy example decides, with no lane: its two proposals, the
//! orders and policy it sends, and the scheduled buy's plan, which a closed
//! bar, a sight and a fact move. `main.rs` is the plugin's process, which
//! proposes both rows and trades `on_call`; `bin/scheduled-buy.rs` is the
//! armed child Taji starts for `scheduled_buy`. Sim or paper only: the
//! proposals name a sim account unless told another.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::Duration;

use serde_json::{Map, Value, json};
use taji_sdk::Decimal;
use taji_sdk::automation::{Caps, Hours, Orders, Proposal, Runner};

/// The account a proposal names unless the verb is told another.
pub const SIM: &str = "taji_sim";
/// The child's program, as it ships in the package.
pub const PROGRAM: &str = "code/bin/scheduled-buy";
/// The scheduled buy's row and its symbol.
pub const SCHEDULED: &str = "scheduled_buy";
pub const SCHEDULED_SYMBOL: &str = "SPY";
/// The on-call row and its symbol.
pub const ON_CALL: &str = "on_call";
pub const ON_CALL_SYMBOL: &str = "QQQ";
/// The bars the scheduled buy reads, and their width in seconds.
pub const TIMEFRAME: &str = "1m";
pub const WIDTH: i64 = 60;
/// Closed bars after the place before the reprice, and before the cancel.
pub const REPRICE_AFTER: u32 = 2;
pub const CANCEL_AFTER: u32 = 5;

/// The longest wait before a feed the kernel refused or ended is opened again.
pub const BACKOFF_CAP: Duration = Duration::from_secs(30);

/// The wait after `failures` attempts in a row that read no bar: 1 s, doubling, at most [`BACKOFF_CAP`].
#[must_use]
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs(1u64 << failures.min(5)).min(BACKOFF_CAP)
}

/// A row on `desk` trading `symbol` alone, one share an order, at most one held.
fn row(desk: &str, account: &str, name: &str, symbol: &str, runner: Runner) -> Proposal {
    Proposal {
        desk: desk.into(),
        name: name.into(),
        account: account.into(),
        runner,
        program: None,
        params: Map::new(),
        caps: Caps {
            notional_cap: Decimal::from(200),
            max_contracts: Decimal::ONE,
            max_future_contracts: Decimal::ZERO,
            max_intents_per_minute: 6,
            max_ref_price_age_ms: 60_000,
            position_limits: BTreeMap::from([(symbol.into(), Decimal::ONE)]),
        },
        hours: Some(Hours::Rth),
        expires: None,
        capital_usd: Decimal::from(200),
        reads: vec!["bars".into()],
        orders: Orders {
            classes: vec!["equity".into()],
            kinds: vec!["limit".into()],
            reprice: false,
        },
        says: String::new(),
    }
}

/// The desk's two strategies on `account`: `scheduled_buy`, due at `at`
/// (UTC seconds), and `on_call`.
#[must_use]
pub fn proposals(desk: &str, account: &str, at: i64) -> [Proposal; 2] {
    let mut scheduled = row(desk, account, SCHEDULED, SCHEDULED_SYMBOL, Runner::Child);
    scheduled.program = Some(PROGRAM.into());
    scheduled.params = Map::from_iter([
        ("at".into(), json!(at)),
        ("symbol".into(), json!(SCHEDULED_SYMBOL)),
    ]);
    scheduled.orders.reprice = true;
    scheduled.says = format!(
        "Buys one {SCHEDULED_SYMBOL} share at the last one-minute close once a bar closes at or after {at}, unless the account already holds it; moves the limit to the last close after {REPRICE_AFTER} more bars and cancels it after {CANCEL_AFTER}."
    );
    let mut on_call = row(desk, account, ON_CALL, ON_CALL_SYMBOL, Runner::Process);
    on_call.says = format!(
        "Buys one {ON_CALL_SYMBOL} share at its newest one-minute bar's close each time you call strategy/buy on this desk."
    );
    [scheduled, on_call]
}

/// A day limit buy of one `symbol` share at `price`, as the kernel's `OrderKind`.
#[must_use]
pub fn limit_buy(symbol: &str, price: Decimal) -> Value {
    json!({ "Order": {
        "instrument": { "Equity": { "symbol": symbol } }, "side": "Buy", "qty": "1",
        "entry": { "Limit": price.to_string() }, "exits": [], "tif": "Day", "session": "regular",
        "notional": null, "effect": null, "constraints": null, "chase": null,
    } })
}

/// The discrepancy policy both rows declare: halt and page on any break.
#[must_use]
pub fn policy() -> Value {
    let rule = json!({ "action": "Halt", "page": "Critical" });
    json!({
        "sign_flipped": rule, "position_missing": rule, "quantity_short": rule,
        "quantity_excess": rule, "order_missing": rule, "unconfirmed_quantity": rule,
    })
}

/// Whether `positions` (the kernel's `Position`s) hold `symbol`.
#[must_use]
pub fn holds(positions: &[Value], symbol: &str) -> bool {
    positions.iter().any(|p| {
        p["instrument"]["Equity"]["symbol"] == symbol
            && p["qty"]
                .as_str()
                .and_then(|q| Decimal::from_str(q).ok())
                .is_some_and(|q| !q.is_zero())
    })
}

/// A bar, by its window's open (UTC seconds) and its close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub t: i64,
    pub close: Decimal,
}

impl Bar {
    /// A bars line's `bar`, `{t, o, h, l, c, v}` with decimal strings.
    #[must_use]
    pub fn of(bar: &Value) -> Option<Self> {
        Some(Self {
            t: bar["t"].as_i64()?,
            close: Decimal::from_str(bar["c"].as_str()?).ok()?,
        })
    }
}

/// A fact of the row's feed, as the plan hears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// One of its orders filled.
    Filled(String),
    /// One of its orders ended.
    Ended(String),
    Other,
}

impl Fact {
    /// The kernel's fact: `{"Filled": Event}`, `{"Ended": Event}`, or another.
    #[must_use]
    pub fn of(fact: &Value) -> Self {
        let intent = |event: &Value| event["kind"]["intent_id"].as_str().map(str::to_owned);
        if let Some(intent) = intent(&fact["Filled"]) {
            return Self::Filled(intent);
        }
        if let Some(intent) = intent(&fact["Ended"]) {
            return Self::Ended(intent);
        }
        Self::Other
    }
}

/// What the scheduled buy does on a closed bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Due: take a sight, then buy at this close unless the account holds the symbol.
    Buy(Decimal),
    /// Move the working limit to this close.
    Reprice(Decimal),
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Waiting,
    Working { intent: String, bars: u32 },
    Done,
}

/// The scheduled buy, clocked by its bars alone: due on the first bar
/// closing at or after `at`, its order repriced after [`REPRICE_AFTER`]
/// closed bars and cancelled after [`CANCEL_AFTER`], done once it fills,
/// ends, is cancelled or is not needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    at: i64,
    state: State,
    /// The newest bar stepped: a feed opened again reads its bars again.
    last: i64,
}

impl Plan {
    #[must_use]
    pub fn new(at: i64) -> Self {
        Self {
            at,
            state: State::Waiting,
            last: i64::MIN,
        }
    }

    /// Where its bars are read from: the bar closing at `at`, else past the newest stepped.
    #[must_use]
    pub fn from(&self) -> i64 {
        (self.at - WIDTH).max(self.last.saturating_add(WIDTH))
    }

    /// The step a closed `bar` calls for; one it stepped already calls for none.
    pub fn bar(&mut self, bar: Bar) -> Step {
        if bar.t <= self.last {
            return Step::Wait;
        }
        self.last = bar.t;
        match &mut self.state {
            State::Waiting if bar.t + WIDTH >= self.at => Step::Buy(bar.close),
            State::Working { bars, .. } => {
                *bars += 1;
                match *bars {
                    n if n >= CANCEL_AFTER => Step::Cancel,
                    REPRICE_AFTER => Step::Reprice(bar.close),
                    _ => Step::Wait,
                }
            }
            State::Waiting | State::Done => Step::Wait,
        }
    }

    /// Its order, `intent`, works: placed now, or found working at a start.
    pub fn working(&mut self, intent: &str) {
        self.state = State::Working {
            intent: intent.into(),
            bars: 0,
        };
    }

    /// Nothing more to do: bought, held already, or cancelled.
    pub fn done(&mut self) {
        self.state = State::Done;
    }

    /// A fact of its feed: its order's fill or end finishes it.
    pub fn fact(&mut self, fact: &Fact) {
        if let (State::Working { intent, .. }, Fact::Filled(of) | Fact::Ended(of)) =
            (&self.state, fact)
            && intent == of
        {
            self.state = State::Done;
        }
    }

    /// The order it works, if any.
    #[must_use]
    pub fn intent(&self) -> Option<&str> {
        match &self.state {
            State::Working { intent, .. } => Some(intent),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }
}

#[cfg(test)]
mod tests;
