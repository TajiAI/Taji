//! Which account an order lands on, as a stated rule: capability, then price.
//!
//! One pure function over what the caller already reads — the account rows
//! (`link.accounts`), the classes each row's own adapter declares it trades
//! (`link.accounts[].classes`), what `data/coverage` says its venue can do with
//! this class, and the fee table (`config::venue_fee`). Nothing here touches
//! disk, a venue or the root, so the answer a client reads before Send is the
//! answer the order takes.
//!
//! The rule, in order: the live-intent rule is the paper/live line (`model::live_intent`, and
//! this refuses the same two ways); rule 2 sends anything that touches an
//! existing order or position to the row that owns it; rule 3 is the caller's
//! `account` (refused where the row does not trade the class), else the
//! standing preference; rules 2 and 3 also refuse, on the one row, what the
//! venue certainly refuses from the facts it serves (`venue_refusal`: a price
//! not above 0, a time in force, a step, a minimum, a tick, whole shares);
//! rule 4 drops the rows that cannot do the order — a live row the user has
//! not approved among them, and one whose known buying power is under what the
//! order states it spends — and takes the cheapest of what is left, the sim
//! row only when nothing else is; rule 5 is `no_route` with one line per bound
//! row. Every answer names each bound row's verdict. Under `explicit` routing
//! a choice rules 3 and 4 would make is `account_required` instead: the
//! caller names the row.

use crate::Word;
use rust_decimal::{Decimal, RoundingStrategy};
use taji_brokerage::facts::Facts;
use taji_brokerage::{Exec, InstrumentClass, OrderKind, PositionIntentEffect, Side};
use taji_plugin::vendor::Levy;
use taji_types::Venue;

use crate::config::Fee;
use crate::slippage::{MIN, Sample};

/// What the order asks for, as a route reads it. Everything a venue could
/// refuse it for, and nothing about how it is priced.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteIntent {
    pub class: InstrumentClass,
    /// Shares, for `per_share`.
    pub qty: Decimal,
    /// Contracts, for `per_contract`. Zero on an equity order.
    pub contracts: Decimal,
    /// A micro future, for `per_micro` ([`crate::instrument::Spec::micro`]).
    pub micro: bool,
    /// The shape's word (`taji_brokerage::OrderWord`), as `data/coverage`'s
    /// `order_kinds` spells it.
    pub order_type: String,
    /// The order carries protective legs the venue must hold as one group.
    pub bracket: bool,
    /// Exit pairs a draft carries beside a plain entry; a row skips them where
    /// [`drops`] says it cannot send them.
    pub pairs: usize,
    /// The kind carries exits (`OrderKind::tranches`), each with a stop.
    pub exits: bool,
    /// The price units a point is worth per contract or share, a spread's off
    /// its first leg; `None` where Taji's table does not know it.
    pub point_value: Option<Decimal>,
    /// An `EquitySession` wire word (`regular`, `extended`, `24h`, `pre`,
    /// `post`), as `sessions` spells them.
    pub session: String,
    /// A `taji_brokerage::TifWord`, as `tif` spells them.
    pub tif: String,
    /// How many legs on one expiry; 1 is a single leg.
    pub legs: usize,
    /// The order opens or adds to a SHORT.
    pub short: bool,
    /// Sized in dollars rather than shares.
    pub notional: bool,
    /// The dollars this order states it spends — an opening buy or a short —
    /// weighed against a row's buying power in rule 4. `None` where it spends
    /// nothing or states no price.
    pub cost: Option<Decimal>,
    /// The order sells: it owes each levy covering its class.
    pub sell: bool,
    /// The dollars that sell states it receives, `None` with no stated price
    /// (its levies are then not measured).
    pub sale: Option<Decimal>,
    /// A fractional share quantity.
    pub fractional: bool,
    /// Each `taji_brokerage::ConstraintWord` the kind sets
    /// (`OrderKind::words`), as `constraints` spells them.
    pub constraints: Vec<String>,
    /// The live-intent rule.
    pub live: bool,
    /// Rule 2: this order touches an order or a position that already exists,
    /// so it goes to whoever holds it.
    pub owned: bool,
    /// Rule 3: the caller named a row.
    pub account: Option<String>,
    /// Every price the kind states, each weighed against a row's tick size.
    pub prices: Vec<Decimal>,
}

impl RouteIntent {
    /// What `kind` asks of a row. `holders` are the rows holding its symbol
    /// (rule 2): an order there touches what exists. A sell with no `effect`
    /// is a short where nothing is held; an OCO is an exit and never one.
    #[must_use]
    pub fn of(kind: &OrderKind, holders: &[String], live: bool, account: Option<String>) -> Self {
        let owned = !holders.is_empty();
        let class = kind.class();
        let qty = kind.qty();
        // The side an order states: an equity entry's, and a future or future
        // option entry's with exits; an option's, an OCO's and a spread's
        // legs say none.
        let (side, crypto_side, effect, notional) = match kind {
            OrderKind::Order {
                side,
                entry,
                exits,
                effect,
                notional,
                ..
            } => {
                let stated = match class {
                    InstrumentClass::Equity => entry.is_some(),
                    InstrumentClass::Future | InstrumentClass::FutureOption => {
                        entry.is_some() && !exits.is_empty()
                    }
                    _ => false,
                };
                let crypto = (class == InstrumentClass::Crypto).then_some(*side);
                let side = stated.then_some(*side);
                (
                    side,
                    crypto.or(side),
                    effect.filter(|_| class == InstrumentClass::Equity),
                    notional.is_some(),
                )
            }
            OrderKind::Spread { .. } => (None, None, None, false),
        };
        let opening_buy =
            crypto_side == Some(Side::Buy) && effect != Some(PositionIntentEffect::Close);
        let short = side == Some(Side::Sell)
            && effect.map_or(!owned, |effect| effect == PositionIntentEffect::Open);
        let per_contract = matches!(
            class,
            InstrumentClass::Option | InstrumentClass::Future | InstrumentClass::FutureOption
        );
        Self {
            class,
            qty: if per_contract { Decimal::ZERO } else { qty },
            contracts: if per_contract { qty } else { Decimal::ZERO },
            micro: class == InstrumentClass::Future
                && crate::instrument::of_item(&taji_brokerage::Subject::Instrument(
                    kind.instrument().clone(),
                ))
                .is_some_and(|spec| spec.micro),
            order_type: kind.word().wire().to_string(),
            bracket: kind.tranches().iter().any(|t| t.take.is_some()),
            pairs: 0,
            exits: !kind.tranches().is_empty(),
            point_value: Facts::table(kind.instrument()).multiplier,
            session: kind.session().wire().to_string(),
            tif: kind.tif().word().to_string(),
            legs: match kind {
                OrderKind::Spread { legs, .. } if class == InstrumentClass::Option => {
                    legs.len().max(1)
                }
                _ => 1,
            },
            short,
            notional,
            cost: (opening_buy || short).then(|| cost_of(kind)).flatten(),
            sell: sells(kind),
            sale: sale_of(kind),
            fractional: !qty.fract().is_zero(),
            constraints: kind
                .words()
                .iter()
                .map(|word| word.wire().to_string())
                .collect(),
            live,
            owned,
            account,
            prices: kind.prices(),
        }
    }
}

/// What `kind` states it would spend: the notional, else qty × its limit price.
/// Per-contract classes carry no multiplier here, so they state nothing.
/// Unchecked on purpose: `validate`'s ceilings keep qty × limit inside Decimal,
/// and `None` would pass the buying-power screen.
fn cost_of(kind: &OrderKind) -> Option<Decimal> {
    match kind {
        OrderKind::Order {
            instrument,
            qty,
            entry: Some(exec),
            notional,
            ..
        } if matches!(
            instrument.class(),
            InstrumentClass::Equity | InstrumentClass::Crypto
        ) =>
        {
            notional.or_else(|| Some(*qty * limit_price(exec)?))
        }
        _ => None,
    }
}

/// An order that sells.
fn sells(kind: &OrderKind) -> bool {
    matches!(
        kind,
        OrderKind::Order {
            side: Side::Sell,
            ..
        }
    )
}

/// What a sell states it receives: the notional, else qty × limit price × the
/// multiplier. A bracket's exits are not counted.
fn sale_of(kind: &OrderKind) -> Option<Decimal> {
    match kind {
        OrderKind::Order {
            instrument,
            side: Side::Sell,
            qty,
            entry: Some(exec),
            notional,
            ..
        } => notional.or_else(|| {
            let multiplier = Facts::table(instrument).multiplier?;
            Some(*qty * limit_price(exec)? * multiplier)
        }),
        _ => None,
    }
}

/// The price an execution states, `None` where it states none.
fn limit_price(exec: &Exec) -> Option<Decimal> {
    match exec {
        Exec::Limit(px) | Exec::Loo(px) | Exec::Loc(px) | Exec::Auction(px) => Some(*px),
        Exec::StopLimit { limit, .. } | Exec::Lit { limit, .. } => Some(*limit),
        Exec::Market
        | Exec::Stop(_)
        | Exec::Moc
        | Exec::Moo
        | Exec::TrailingStop(_)
        | Exec::TrailingStopLimit { .. }
        | Exec::Mit(_)
        | Exec::Mtl
        | Exec::Vol { .. } => None,
    }
}

/// Whether the row's account trades this class, then what `data/coverage`'s
/// execution row says the venue can do with it. `None` on any field is a cell
/// nothing declares, which PASSES — never a guessed `false`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Capable {
    pub trade: Option<bool>,
    pub multi_leg: Option<bool>,
    /// The venue holds a protective pair itself (`protection: native_pair`).
    pub native_pair: Option<bool>,
    /// The venue holds a pair construct at all (`residency::holds_a_pair`),
    /// what [`drops`] reads.
    pub pair: Option<bool>,
    pub short: Option<bool>,
    pub notional: Option<bool>,
    pub fractional: Option<bool>,
    pub constraints: Option<Vec<String>>,
    pub order_kinds: Option<Vec<String>>,
    pub tifs: Option<Vec<String>>,
    pub sessions: Option<Vec<String>>,
}

/// The row's `data/instrument` flags and `facts` for its venue, what the
/// vendor states alone; `None` is unknown, which passes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetFacts {
    pub tradable: Option<bool>,
    pub shortable: Option<bool>,
    pub easy_to_borrow: Option<bool>,
    pub fractionable: Option<bool>,
    pub halted: Option<bool>,
    /// The smallest dollar order the venue takes.
    pub min_notional: Option<Decimal>,
    pub facts: Facts,
}

impl AssetFacts {
    #[must_use]
    pub fn of(row: &serde_json::Value) -> Self {
        Self {
            tradable: row["tradable"].as_bool(),
            shortable: row["shortable"].as_bool(),
            easy_to_borrow: row["easy_to_borrow"].as_bool(),
            fractionable: row["fractionable"].as_bool(),
            halted: row["halted"].as_bool(),
            min_notional: taji_types::px::from_json(&row["min_notional"]),
            facts: serde_json::from_value(row["facts"].clone()).unwrap_or_default(),
        }
    }

    /// `px` is a whole number of the venue's tick at `px`; an unknown tick
    /// passes.
    #[must_use]
    pub fn on_tick(&self, px: Decimal) -> bool {
        self.facts
            .ticks
            .as_ref()
            .is_none_or(|ticks| multiple_of(px, ticks.at(px)))
    }
}

/// One candidate: an account row as `link.accounts` reads it, plus what it
/// declares for this order's class.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteRow {
    /// The handle (`accounts::handle`).
    pub account: String,
    pub alias: String,
    /// `None` for the in-process sim row, which has no venue behind it.
    pub venue: Option<Venue>,
    pub live: bool,
    /// The running root brought this row up.
    pub bound: bool,
    /// The user let the router choose this row unnamed (`link.accounts[].approved`).
    /// Read on a live row only: a paper row is always approved.
    pub approved: bool,
    /// This row holds the order or the position the intent touches (rule 2).
    pub holds: bool,
    /// The book's `money.buying_power`; `None` is unknown, which passes.
    pub buying_power: Option<Decimal>,
    pub can: Capable,
    pub asset: AssetFacts,
    /// The account's own flags off its `money`; `None` is unknown, which passes.
    pub shorting_enabled: Option<bool>,
    pub options_level: Option<u8>,
    /// This row's measured sample for the order's class.
    pub sample: Sample,
}

/// The fee table, as `config::venue_fee` is: `None` is not measured, and an
/// unmeasured row ranks after every measured one.
pub type FeeTable = fn(Venue, InstrumentClass) -> Option<Fee>;

/// One bound row's part in a route: `chosen`, `passed` (it qualified and
/// lost; `reason` says to what) or `skipped` (it cannot take the order;
/// `reason` says why). `fee` is the row's estimate, `None` on a skipped row or
/// one whose fee is not measured.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "RouteVerdict")]
pub struct Verdict {
    /// The row's handle.
    pub account: String,
    /// The user's own name for the row.
    pub alias: String,
    pub verdict: Standing,
    /// `null` on the chosen row; a passed row's what it lost to (`account named: <acct>`, `<acct> owns it`, `link.prefer names <acct>`, `fee $0 tie: link order`, `fee $0.65 > $0`, `fee not measured`, `the sim row only when nothing else is`), a skipped row's why it cannot take the order.
    pub reason: Option<String>,
    /// The estimated cost of this order on this row, `null` on a skipped row or one whose fee is not measured.
    pub fee: Option<Decimal>,
    /// The order's all-in estimate on this row, `null` on a skipped row.
    pub cost: Option<RouteCost>,
}

/// One row's all-in estimate for an order: fees both ways plus exit slippage
/// measured off the row's own fills.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct RouteCost {
    /// `fee` both ways: again for the exit where the order carries a stop or take; `null` where the fee is not measured.
    pub fees: Option<Decimal>,
    /// Mean exit slippage over `fills`; `null` under 20 stop fills, on an order with no stop, or with no point value.
    pub slippage: Option<Slippage>,
    /// Stop-triggered fills of this class on this row sampled, the newest 40 at most.
    pub fills: u32,
    /// Of the newest `limits` ended limit entries of this class, the share that filled, 0–1; `null` under 20.
    pub fill_rate: Option<Decimal>,
    /// Ended limit entries of this class on this row sampled, the newest 40 at most.
    pub limits: u32,
    /// `fees` + `slippage.usd`, `fees` alone without slippage; `null` with `fees` null.
    pub all_in: Option<Decimal>,
    /// The row is paper: its fills are a simulator's.
    pub paper: bool,
    /// The estimate in words.
    pub basis: String,
}

/// A row's measured exit slippage on one order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "RouteSlippage")]
pub struct Slippage {
    /// Mean adverse gap between a stop and its fill, in price units.
    pub points: Decimal,
    /// For this order's contracts or shares.
    pub usd: Decimal,
}

/// A row's part in a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "RouteStanding")]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Chosen,
    /// It qualified and lost; `reason` says to what.
    Passed,
    /// It cannot take the order; `reason` says why.
    Skipped,
}

/// Which rule decided a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "RouteRule")]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    /// The order's `account`.
    Named,
    /// The row that holds the order's instrument.
    Owner,
    /// `link.prefer.orders` for the class.
    Prefer,
    /// The lowest measured fee.
    Auto,
    /// Under `link.prefer.routing: explicit`, where the choice would be the router's.
    Explicit,
}

fn skip(row: &RouteRow, reason: String) -> Verdict {
    Verdict {
        account: row.account.clone(),
        alias: row.alias.clone(),
        verdict: Standing::Skipped,
        reason: Some(reason),
        fee: None,
        cost: None,
    }
}

/// Where the order goes, and what decided it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "OrderRoute")]
pub struct Route {
    /// The chosen row's handle.
    pub account: String,
    /// The user's own name for the chosen row.
    pub alias: String,
    /// Whether the chosen row trades real money.
    pub live: bool,
    pub rule: Rule,
    /// The deciding rule's words alone.
    pub why: String,
    /// The estimated cost of this order on this row, `null` for a venue whose
    /// fee is not measured.
    pub fee: Option<Decimal>,
    /// Every bound row, the chosen one included, in link order.
    pub rows: Vec<Verdict>,
}

/// Why no row took the order. Each arm names the status the wire answers with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// 404 — a handle no row of this device has.
    #[error("{0}")]
    Unknown(String),
    /// 409 — a row this root did not bring up.
    #[error("{0} is not bound")]
    NotBound(String),
    /// 409 — the live-intent rule, on the named row.
    #[error("{detail}")]
    LiveIntent { word: Word, detail: String },
    /// 409 — rule 2 with two holders and no `account`.
    #[error("two accounts hold this; name one with `account`")]
    Ambiguous { holders: Vec<String> },
    /// 409 — rule 5, or a named row that does not trade the class.
    #[error("{detail}")]
    NoRoute { detail: String, rows: Vec<Verdict> },
    /// 409 — `explicit` routing: the user chooses, so the caller names one of
    /// `rows`. `would` is where `auto` would have sent it, for a preview.
    #[error("routing is explicit; name one of the bound accounts with `account`")]
    AccountRequired {
        rows: Vec<String>,
        would: Box<Route>,
    },
}

impl Refusal {
    /// The word the wire answers under `error`.
    #[must_use]
    pub fn word(&self) -> &'static str {
        match self {
            Refusal::Unknown(_) => "account",
            Refusal::NotBound(_) => "not_bound",
            Refusal::LiveIntent { word, .. } => word.as_str(),
            Refusal::Ambiguous { .. } => "ambiguous",
            Refusal::NoRoute { .. } => "no_route",
            Refusal::AccountRequired { .. } => "account_required",
        }
    }

    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Refusal::Unknown(_) => 404,
            _ => 409,
        }
    }
}

/// The route, by the rule at the top of this file.
///
/// `prefer` is `link.prefer.orders[class]`: `None` or `"intelligent"` leaves it
/// to rule 4, and a handle is taken only where it is on the intent's side,
/// approved and capable — a preference is a preference, never an override of
/// the rule that keeps paper and live apart. `explicit` is
/// `link.prefer.routing == "explicit"`.
///
/// # Errors
/// [`Refusal`], each arm carrying the status and the word the wire answers.
pub fn route(
    intent: &RouteIntent,
    rows: &[RouteRow],
    prefer: Option<&str>,
    explicit: bool,
    fees: FeeTable,
) -> Result<Route, Refusal> {
    let mut chosen = choose(intent, rows, prefer, fees)?;
    chosen.rows = verdicts(intent, rows, &chosen, fees);
    if explicit && matches!(chosen.rule, Rule::Prefer | Rule::Auto) {
        return Err(Refusal::AccountRequired {
            rows: rows
                .iter()
                .filter(|row| row.bound)
                .map(|row| row.account.clone())
                .collect(),
            would: Box::new(chosen),
        });
    }
    Ok(chosen)
}

fn choose(
    intent: &RouteIntent,
    rows: &[RouteRow],
    prefer: Option<&str>,
    fees: FeeTable,
) -> Result<Route, Refusal> {
    // Rule 3, first half: a named row is the whole answer or the whole refusal.
    if let Some(named) = &intent.account {
        let row = rows
            .iter()
            .find(|row| &row.account == named)
            .ok_or_else(|| Refusal::Unknown(named.clone()))?;
        if !row.bound {
            return Err(Refusal::NotBound(row.account.clone()));
        }
        side_of(row, intent.live)?;
        if row.can.trade == Some(false) {
            return Err(Refusal::NoRoute {
                detail: format!("{} {}", row.account, does_not_trade(intent)),
                rows: vec![skip(row, does_not_trade(intent))],
            });
        }
        refused_by_venue(row, intent)?;
        return Ok(answer(
            row,
            intent,
            fees,
            (Rule::Named, format!("account named: {}", row.account)),
        ));
    }

    // Rule 2: what already exists goes back to whoever holds it — whichever side
    // that row is on, because the position is where it is. Sending the order to
    // the other side's row would open a new one instead of touching this.
    if intent.owned {
        let holders: Vec<&RouteRow> = rows.iter().filter(|row| row.bound && row.holds).collect();
        match holders.as_slice() {
            // Owning a position is not approval to choose its row unnamed.
            [row] if row.live && !row.approved => {
                return Err(Refusal::NoRoute {
                    detail: NO_ROUTE.to_string(),
                    rows: vec![skip(
                        row,
                        "holds this but is not approved; name it with `account`".to_string(),
                    )],
                });
            }
            [row] => {
                side_of(row, intent.live)?;
                refused_by_venue(row, intent)?;
                return Ok(answer(
                    row,
                    intent,
                    fees,
                    (Rule::Owner, format!("{} owns it", row.account)),
                ));
            }
            [] => {}
            many => {
                return Err(Refusal::Ambiguous {
                    holders: many.iter().map(|row| row.account.clone()).collect(),
                });
            }
        }
    }

    // Rules 4 and 5: every bound row, each kept or skipped with its word.
    let mut candidates: Vec<&RouteRow> = Vec::new();
    let mut skipped: Vec<Verdict> = Vec::new();
    for row in rows.iter().filter(|row| row.bound) {
        match refusal_of(row, intent) {
            Some(reason) => skipped.push(skip(row, reason)),
            None => candidates.push(row),
        }
    }
    if candidates.is_empty() {
        return Err(Refusal::NoRoute {
            detail: NO_ROUTE.to_string(),
            rows: skipped,
        });
    }

    // Rule 3, second half: the standing preference, where it qualified.
    if let Some(handle) = prefer.filter(|word| *word != INTELLIGENT) {
        if let Some(row) = candidates.iter().find(|row| row.account == handle) {
            return Ok(answer(
                row,
                intent,
                fees,
                (Rule::Prefer, format!("link.prefer names {handle}")),
            ));
        }
        let ignored = rows.iter().find(|row| row.account == handle);
        let word = match ignored {
            Some(row) if row.live != intent.live => format!(
                "link.prefer names {handle}: {}, so the rule chose",
                wrong_side(row.live, intent.live)
            ),
            Some(row) if row.live && !row.approved => {
                format!("link.prefer names {handle}, which is not approved, so the rule chose")
            }
            Some(_) => format!(
                "link.prefer names {handle}, which cannot take this order, so the rule chose"
            ),
            None => format!("link.prefer names {handle}, which is not linked, so the rule chose"),
        };
        let won = cheapest(&candidates, intent, fees);
        return Ok(answer(won, intent, fees, (Rule::Auto, word)));
    }

    let won = cheapest(&candidates, intent, fees);
    let why = match estimate(won, intent, fees) {
        Some(_) if won.venue.is_none() => format!("{}: the sim charges no fee", won.account),
        Some((cost, fee)) => format!(
            "lowest fee: ${cost} on this order, {} {}",
            fee.source, fee.as_of
        ),
        None => format!("{}: fee not measured", won.account),
    };
    Ok(answer(won, intent, fees, (Rule::Auto, why)))
}

/// Every bound row's verdict on `chosen`: a passed row's `reason` is what it
/// lost to — the named row, the holder, the preference, or the price.
fn verdicts(
    intent: &RouteIntent,
    rows: &[RouteRow],
    chosen: &Route,
    fees: FeeTable,
) -> Vec<Verdict> {
    let won = rows.iter().find(|row| row.account == chosen.account);
    rows.iter()
        .filter(|row| row.bound)
        .map(|row| {
            if row.account == chosen.account {
                return Verdict {
                    account: row.account.clone(),
                    alias: row.alias.clone(),
                    verdict: Standing::Chosen,
                    reason: None,
                    fee: chosen.fee,
                    cost: Some(cost_of_row(row, intent, chosen.fee)),
                };
            }
            if let Some(reason) = refusal_of(row, intent) {
                return skip(row, reason);
            }
            let fee = estimate(row, intent, fees).map(|(cost, _)| cost);
            let reason = match chosen.rule {
                Rule::Named => format!("account named: {}", chosen.account),
                Rule::Owner => format!("{} owns it", chosen.account),
                Rule::Prefer => format!("link.prefer names {}", chosen.account),
                Rule::Auto | Rule::Explicit => lost_on_price(row, won, fee, chosen.fee),
            };
            Verdict {
                account: row.account.clone(),
                alias: row.alias.clone(),
                verdict: Standing::Passed,
                reason: Some(reason),
                fee,
                cost: Some(cost_of_row(row, intent, fee)),
            }
        })
        .collect()
}

/// Why `row` ranked after `won` in [`cheapest`].
fn lost_on_price(
    row: &RouteRow,
    won: Option<&RouteRow>,
    fee: Option<Decimal>,
    won_fee: Option<Decimal>,
) -> String {
    if row.venue.is_none() && won.is_some_and(|won| won.venue.is_some()) {
        return "the sim row only when nothing else is".to_string();
    }
    match (fee, won_fee) {
        (Some(fee), Some(won_fee)) if fee == won_fee => {
            format!("fee ${} tie: link order", fee.normalize())
        }
        (Some(fee), Some(won_fee)) => {
            format!("fee ${} > ${}", fee.normalize(), won_fee.normalize())
        }
        (None, Some(_)) => "fee not measured".to_string(),
        _ => "fee not measured: link order".to_string(),
    }
}

fn does_not_trade(intent: &RouteIntent) -> String {
    format!("does not trade {}", intent.class.wire())
}

/// `x` is a whole number of `step`s; a zero step weighs nothing.
fn multiple_of(x: Decimal, step: Decimal) -> bool {
    step.is_zero() || (x / step).fract().is_zero()
}

const NO_ROUTE: &str = "no bound account can take this order";

/// `link.prefer`'s own word for "leave it to the rule".
pub const INTELLIGENT: &str = "intelligent";

/// The sim row (no venue) after every other row, then cheapest first, an
/// unmeasured fee after every measured one, ties in link order — `rows`
/// arrives in it and this sort is stable.
fn cheapest<'a>(rows: &[&'a RouteRow], intent: &RouteIntent, fees: FeeTable) -> &'a RouteRow {
    let mut ranked: Vec<&'a RouteRow> = rows.to_vec();
    ranked.sort_by_key(|row| {
        let (measured, cost) = match estimate(row, intent, fees) {
            Some((cost, _)) => (0, cost),
            None => (1, Decimal::ZERO),
        };
        (row.venue.is_none(), measured, cost)
    });
    ranked[0]
}

const SIM_FEE: Fee = Fee {
    per_order: Decimal::ZERO,
    per_share: Decimal::ZERO,
    per_contract: Decimal::ZERO,
    per_micro: None,
    source: "taji_sim",
    as_of: "",
};

/// `per_order + per_share·qty + per_contract·contracts` (`per_micro` on a
/// micro future), and the row it came from so `why` can cite it. The sim row
/// (no venue) charges nothing: a measured $0.
fn estimate(row: &RouteRow, intent: &RouteIntent, fees: FeeTable) -> Option<(Decimal, Fee)> {
    let Some(venue) = row.venue else {
        return Some((Decimal::ZERO, SIM_FEE));
    };
    let fee = fees(venue, intent.class)?;
    let per_contract = fee
        .per_micro
        .filter(|_| intent.micro)
        .unwrap_or(fee.per_contract);
    Some((
        fee.per_order + fee.per_share * intent.qty + per_contract * intent.contracts,
        fee,
    ))
}

/// `row`'s [`RouteCost`] for `intent`, `fee` its estimate.
fn cost_of_row(row: &RouteRow, intent: &RouteIntent, fee: Option<Decimal>) -> RouteCost {
    let sample = &row.sample;
    let exits = intent.bracket || intent.exits || intent.pairs > 0;
    let stop = exits || matches!(intent.order_type.as_str(), "stop" | "stop_limit");
    let Levied {
        charged,
        unmeasured,
    } = levies(row, intent);
    let levied: Decimal = charged.iter().map(|(_, fee)| fee).sum();
    let fees = fee.map(|fee| dp(if exits { fee + fee } else { fee } + levied, 2));
    let size = if intent.contracts.is_zero() {
        intent.qty
    } else {
        intent.contracts
    };
    let slippage = sample
        .points
        .zip(intent.point_value)
        .filter(|_| stop)
        .map(|(points, value)| Slippage {
            points: dp(points, 4),
            usd: dp(points * value * size, 2),
        });
    let regulatory: String = charged
        .iter()
        .map(|(levy, fee)| format!(" ({} ${fee})", levy.name()))
        .collect();
    let mut basis = match fees {
        None if charged.is_empty() => "fee not measured".to_string(),
        None => {
            let charged: Vec<String> = charged
                .iter()
                .map(|(levy, fee)| format!("{} ${fee}", levy.name()))
                .collect();
            format!("commission not measured; {}", charged.join("; "))
        }
        Some(fees) if !stop => format!("fees ${fees}{regulatory}; no stop, no exit slippage"),
        Some(fees) => {
            let fees = format!(
                "fees ${fees}{}{regulatory}",
                if exits { " both ways" } else { "" }
            );
            match &slippage {
                Some(s) => format!(
                    "{fees} + exit slippage {} pts (${}), mean of the last {} stop fills{}",
                    s.points,
                    s.usd,
                    sample.fills,
                    if row.live { "" } else { ", paper" }
                ),
                None if intent.point_value.is_none() => {
                    format!("{fees}; exit slippage not measured: no point value")
                }
                None => format!(
                    "{fees}; exit slippage not measured: {} stop fills of {MIN}",
                    sample.fills
                ),
            }
        }
    };
    for (levy, why) in unmeasured {
        basis += &format!("; {} not measured{why}", levy.name());
    }
    if intent.short {
        basis += "; borrow not measured";
    }
    RouteCost {
        all_in: fees.map(|fees| dp(fees + slippage.as_ref().map_or(Decimal::ZERO, |s| s.usd), 2)),
        fees,
        slippage,
        fills: sample.fills,
        fill_rate: sample.fill_rate,
        limits: sample.limits,
        paper: !row.live,
        basis,
    }
}

/// The levies a sale owes at one row's venue.
struct Levied {
    /// Each levy charged, in dollars.
    charged: Vec<(Levy, Decimal)>,
    /// Each levy not measured, with why (empty, or `: <why>`).
    unmeasured: Vec<(Levy, &'static str)>,
}

/// Each levy `intent`'s sale owes at `row`'s venue. The sim row owes none.
fn levies(row: &RouteRow, intent: &RouteIntent) -> Levied {
    let (mut charged, mut unmeasured) = (Vec::new(), Vec::new());
    let Some(venue) = row.venue.filter(|_| intent.sell) else {
        return Levied {
            charged,
            unmeasured,
        };
    };
    let declared = crate::venues::facts(venue).levies;
    for &levy in Levy::ALL {
        if !levy.classes().contains(&intent.class) {
            continue;
        }
        if !declared.contains(&levy) {
            unmeasured.push((levy, ""));
            continue;
        }
        match intent
            .sale
            .map(|sale| crate::config::levy(levy, sale, taji_types::clock::now()))
        {
            Some(Some(fee)) => charged.push((levy, fee)),
            Some(None) => unmeasured.push((levy, ": no New York zone")),
            None => unmeasured.push((levy, ": no price")),
        }
    }
    Levied {
        charged,
        unmeasured,
    }
}

/// `x` rounded half away from zero to `places`, written with them all.
fn dp(x: Decimal, places: u32) -> Decimal {
    let mut x = x.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero);
    x.rescale(places);
    x
}

fn answer(
    row: &RouteRow,
    intent: &RouteIntent,
    fees: FeeTable,
    (rule, why): (Rule, String),
) -> Route {
    Route {
        account: row.account.clone(),
        alias: row.alias.clone(),
        live: row.live,
        rule,
        why,
        fee: estimate(row, intent, fees).map(|(cost, _)| cost),
        rows: Vec::new(),
    }
}

/// The live-intent rule on a NAMED row: the same two refusals the model answers, because a
/// route that crossed the line would place the order the model then refuses.
fn side_of(row: &RouteRow, live: bool) -> Result<(), Refusal> {
    crate::model::live_intent(&row.account, row.live, live).map_err(|refusal| Refusal::LiveIntent {
        word: refusal.word,
        detail: refusal.detail,
    })
}

fn wrong_side(row_live: bool, intent_live: bool) -> String {
    match (row_live, intent_live) {
        (false, true) => "paper row, order is live".to_string(),
        _ => "live row, order is not live".to_string(),
    }
}

/// Why exit pairs cannot ride `account`'s row beside this entry (`entry` and
/// `tif` in the coverage words), first reason first, or `None` when they can.
/// `draft/place` refuses beside it, the ticket shows it, and the route skips a
/// row for it.
#[must_use]
pub fn drops(
    account: &str,
    holds_pair: bool,
    entry: &str,
    tif: &str,
    extended: bool,
) -> Option<String> {
    if !holds_pair {
        return Some(format!("{account} does not send bracket"));
    }
    // Taji's bracket entry contract (`intent.rs`).
    if !["market", "limit", "stop", "stop_limit"]
        .iter()
        .any(|w| entry.eq_ignore_ascii_case(w))
    {
        return Some("a bracket's entry is market, limit, stop or stop limit".to_string());
    }
    // The venue's bracket rule: "time_in_force must be day or gtc".
    if !["day", "gtc"].iter().any(|w| tif.eq_ignore_ascii_case(w)) {
        return Some("a bracket is day or gtc".to_string());
    }
    // The venue's bracket rule: "extended_hours must be false or omitted".
    extended.then(|| crate::EXTENDED_BRACKET.to_string())
}

/// What rule 3's named row and rule 2's holder are refused for: what the venue
/// certainly refuses, from facts it serves or documents, first one first. A
/// row's shorting, borrow, halt, kinds, sessions, level and buying power are
/// never weighed here: a named row is taken whole where the venue may yet
/// accept.
fn venue_refusal(row: &RouteRow, intent: &RouteIntent) -> Option<String> {
    let (can, asset) = (&row.can, &row.asset);
    if matches!(
        intent.class,
        InstrumentClass::Equity | InstrumentClass::Option | InstrumentClass::Crypto
    ) && let Some(px) = intent.prices.iter().find(|px| **px <= Decimal::ZERO)
    {
        return Some(format!("a price must be above 0, got {}", px.normalize()));
    }
    if let Some(tifs) = &can.tifs
        && !tifs.iter().any(|tif| tif == &intent.tif)
    {
        return Some(format!(
            "{} takes {}, not {}",
            intent.class.wire(),
            tifs.join(" or "),
            intent.tif
        ));
    }
    // A notional order names dollars, which no step or minimum weighs.
    let size = match intent.class {
        InstrumentClass::Option | InstrumentClass::Future | InstrumentClass::FutureOption => {
            intent.contracts
        }
        _ => intent.qty,
    };
    if !intent.notional {
        if let Some(step) = asset.facts.qty_step
            && !multiple_of(size, step)
        {
            return Some(format!(
                "qty {} is off the step of {}",
                size.normalize(),
                step.normalize()
            ));
        }
        if let Some(min) = asset.facts.min_qty
            && size < min
        {
            return Some(format!(
                "qty {} is under the minimum of {}",
                size.normalize(),
                min.normalize()
            ));
        }
    }
    if let (Some(cost), Some(min)) = (intent.cost, asset.min_notional)
        && cost < min
    {
        return Some(format!(
            "${:.2} is under the minimum order of ${}",
            cost,
            min.normalize()
        ));
    }
    if let Some(ticks) = &asset.facts.ticks
        && let Some(px) = intent.prices.iter().find(|px| !asset.on_tick(**px))
    {
        return Some(format!(
            "{} is off the tick of {}",
            px.normalize(),
            ticks.at(*px).normalize()
        ));
    }
    ((intent.fractional || intent.notional) && asset.fractionable == Some(false))
        .then(|| "this name trades whole shares only".to_string())
}

/// [`venue_refusal`] as the refusal rules 2 and 3 answer, `row` the only one
/// listed.
fn refused_by_venue(row: &RouteRow, intent: &RouteIntent) -> Result<(), Refusal> {
    match venue_refusal(row, intent) {
        Some(words) => Err(Refusal::NoRoute {
            detail: words.clone(),
            rows: vec![skip(row, words)],
        }),
        None => Ok(()),
    }
}

/// Why this row cannot take this order, or `None` for one that can. A
/// capability the venue has not declared is `not measured` and passes.
fn refusal_of(row: &RouteRow, intent: &RouteIntent) -> Option<String> {
    if row.live != intent.live {
        return Some(wrong_side(row.live, intent.live));
    }
    if row.live && !row.approved {
        return Some("not approved".to_string());
    }
    let can = &row.can;
    if can.trade == Some(false) {
        return Some(does_not_trade(intent));
    }
    if intent.legs > 1 && can.multi_leg == Some(false) {
        return Some("no multi-leg orders".to_string());
    }
    if intent.bracket && can.native_pair == Some(false) {
        return Some("no native bracket".to_string());
    }
    if intent.pairs > 0
        && let Some(words) = drops(
            &row.account,
            can.pair != Some(false),
            &intent.order_type,
            &intent.tif,
            intent.session != "regular",
        )
    {
        return Some(words);
    }
    if intent.short && can.short == Some(false) {
        return Some("no short selling".to_string());
    }
    if intent.notional && can.notional == Some(false) {
        return Some("no notional orders".to_string());
    }
    if intent.fractional && can.fractional == Some(false) {
        return Some("no fractional shares".to_string());
    }
    if let Some(held) = &can.constraints {
        let missing: Vec<&str> = intent
            .constraints
            .iter()
            .filter(|word| !held.contains(word))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Some(format!("does not hold {}", missing.join(", ")));
        }
    }
    // A spread is the `multi_leg` shape, which the multi-leg check answered.
    if let Some(kinds) = &can.order_kinds
        && intent.legs == 1
        && !kinds.iter().any(|kind| kind == &intent.order_type)
    {
        return Some(format!("no {} order", intent.order_type));
    }
    if let Some(sessions) = &can.sessions
        && !sessions.iter().any(|word| word == &intent.session)
    {
        return Some(format!("not in the {} session", intent.session));
    }
    if row.asset.tradable == Some(false) {
        return Some("not tradable".to_string());
    }
    if row.asset.halted == Some(true) {
        return Some("halted".to_string());
    }
    if let Some(words) = venue_refusal(row, intent) {
        return Some(words);
    }
    if intent.short && row.shorting_enabled == Some(false) {
        return Some("shorting disabled".to_string());
    }
    if intent.class == InstrumentClass::Option {
        match row.options_level {
            Some(0) => return Some("no options level".to_string()),
            Some(1 | 2) if intent.legs > 1 => {
                return Some("options level under spreads".to_string());
            }
            _ => {}
        }
    }
    // A venue opens a short on an easy-to-borrow name alone; another answers
    // shortable with no borrow word.
    if intent.short && row.asset.shortable == Some(false) {
        return Some("not shortable".to_string());
    }
    if intent.short && row.asset.easy_to_borrow == Some(false) {
        return Some("not easy to borrow".to_string());
    }
    if let (Some(cost), Some(power)) = (intent.cost, row.buying_power)
        && power < cost
    {
        return Some("buying_power".to_string());
    }
    None
}

#[cfg(test)]
mod tests;
