//! Trades and their analytics: the one definition the live account and
//! every simulated run share. A trade is one position's round trip per instrument,
//! flat to flat at average cost ([`Lots`]): a fill through zero closes one and
//! opens the next, and a trade's `pnl` is the sum of what its closing fills
//! booked ([`Lots::realized`]), never recomputed, so the trades sum to the
//! fills. The unit is the round trip; the ratios are a seat report's.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::execution::Fill;
use crate::facts::Facts;
use crate::intent::Instrument;

/// One write a lot walk made to an instrument's open lot: an execution
/// (`execution_id` and `price` set, `before == after` when dust or a crypto
/// sell from flat moved nothing), the anchor's seed at `since_utc` or an
/// adoption (both `None`: no fill moved the key).
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub instrument: Instrument,
    /// UTC seconds.
    pub at: i64,
    pub execution_id: Option<String>,
    pub price: Option<Decimal>,
    /// The key's signed net around the write, 0 when absent.
    pub before: Decimal,
    pub after: Decimal,
    /// The quantity an execution closed; a flip's opening residual is not in it.
    pub closed: Decimal,
    /// The average the closed quantity met, on a reducing execution alone.
    pub basis: Option<Decimal>,
    /// The multiplier its realized was priced at, on a reducing execution
    /// alone; `None` where it is not known.
    pub multiplier: Option<Decimal>,
}

/// Dollars per unit of price on `key`: the venue's stated multiplier, else
/// [`Facts::table`]'s; `None` where neither knows (an adjusted root's `GM1`, a
/// future option the venue has not priced), which prices nothing rather than
/// guessing.
pub fn multiplier(key: &Instrument, stated: &BTreeMap<String, Decimal>) -> Option<Decimal> {
    stated
        .get(&key.id())
        .copied()
        .or_else(|| Facts::table(key).multiplier)
}

/// A flip's split of one execution between the trade it closes and the one it opens.
pub fn flip_shares(before: Decimal, after: Decimal) -> (Decimal, Decimal) {
    let total = before.abs() + after.abs();
    (before.abs() / total, after.abs() / total)
}

/// Open lots at average cost and what each execution realized against them.
#[derive(Default)]
pub struct Lots {
    /// (signed qty, average cost) per instrument.
    pub open: BTreeMap<Instrument, (Decimal, Option<Decimal>)>,
    /// A crypto key's in-kind fee not yet taken off a buy.
    pub dust: BTreeMap<Instrument, Decimal>,
    /// What each execution booked, by execution id.
    pub realized: BTreeMap<String, Decimal>,
    /// The executions that closed a lot whose basis is unknown.
    pub unpriced: BTreeSet<String>,
    /// Every write to an open lot, in walk order.
    pub steps: Vec<Step>,
}

impl Lots {
    /// One execution: a fill in the lot's direction weights into the average,
    /// one against it realizes `(price − avg) × closed × multiplier` and a
    /// flip re-opens the residual at `price`. A crypto key never goes short: a
    /// sell past the held long, or from flat, books nothing past zero, and a
    /// buy first pays down `dust`.
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        key: &Instrument,
        side: crate::intent::Side,
        price: Decimal,
        mag: Decimal,
        execution_id: &str,
        at: i64,
        multipliers: &BTreeMap<String, Decimal>,
    ) {
        use crate::intent::Side;
        let (qty, avg) = self.open.get(key).copied().unwrap_or((Decimal::ZERO, None));
        let mut step = Step {
            instrument: key.clone(),
            at,
            execution_id: Some(execution_id.to_string()),
            price: Some(price),
            before: qty,
            after: qty,
            closed: Decimal::ZERO,
            basis: None,
            multiplier: None,
        };
        let mut mag = mag;
        if side == Side::Buy
            && let Some(left) = self.dust.get_mut(key)
        {
            let taken = mag.min(*left);
            mag -= taken;
            *left -= taken;
            if left.is_zero() {
                self.dust.remove(key);
            }
        }
        if mag.is_zero() {
            self.steps.push(step);
            return;
        }
        // The positions fold's own sign convention: Buy adds, Sell subtracts.
        let signed = match side {
            Side::Buy => mag,
            Side::Sell => -mag,
        };
        let crypto = matches!(key, Instrument::Crypto { .. });
        let next = if qty.is_zero() {
            if crypto && side == Side::Sell {
                self.steps.push(step);
                return;
            }
            (signed, Some(price))
        } else if qty.is_sign_positive() == signed.is_sign_positive() {
            let blended = avg.map(|avg| (avg * qty.abs() + price * mag) / (qty.abs() + mag));
            (qty + signed, blended)
        } else {
            let closed = mag.min(qty.abs());
            let multiplier = multiplier(key, multipliers);
            step.closed = closed;
            step.basis = avg;
            step.multiplier = multiplier;
            match (avg, multiplier) {
                (Some(avg), Some(multiplier)) => {
                    let booked = (price - avg) * closed * multiplier;
                    self.realized.insert(
                        execution_id.to_string(),
                        if qty.is_sign_positive() {
                            booked
                        } else {
                            -booked
                        },
                    );
                }
                (None, _) => {
                    self.unpriced.insert(execution_id.to_string());
                }
                (Some(_), None) => {}
            }
            let residual = qty + signed;
            if residual.is_zero() || residual.is_sign_positive() == qty.is_sign_positive() {
                (residual, avg)
            } else if crypto {
                (Decimal::ZERO, None)
            } else {
                (residual, Some(price))
            }
        };
        step.after = next.0;
        self.steps.push(step);
        self.open.insert(key.clone(), next);
    }
}

/// One round trip. Decimals as text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RoundTrip {
    /// The first fill's execution id; `seed:<instrument>:<at>` for a trade
    /// that opened on a lot no fill moved (the anchor's seed, an adoption).
    pub id: String,
    /// The instrument's id: the symbol, or the OCC-21 compact id of an option.
    pub symbol: String,
    pub instrument: Instrument,
    /// `long` or `short`.
    pub side: String,
    /// The desk of `owner`'s seat; `None` on any other owner.
    pub desk_id: Option<String>,
    /// Who placed the first of its fills an owner is known for, as
    /// `projection::source_key` spells one (`human`, `agent:<id>`,
    /// `seat:<desk>/<name>`); `None` on a trade the venue's own fills
    /// alone make (placed outside Taji) and on a seed's.
    #[serde(default)]
    pub owner: Option<String>,
    /// The entry side's quantity.
    pub qty: Decimal,
    /// Quantity-weighted, `None` when any part of the side is unpriced.
    pub entry_price: Option<Decimal>,
    /// Quantity-weighted over the exit side so far; `null` before its first fill or when any part of the side is unpriced.
    pub exit_price: Option<Decimal>,
    /// `null` on a trade opened by a lot older than Taji's record of the
    /// account.
    pub opened_at: Option<i64>,
    /// `None` while open.
    pub closed_at: Option<i64>,
    /// UTC seconds of the last write to the trade's lot.
    pub last_at: i64,
    /// Gross, as `realized` is; `None` when a closing fill booked none.
    pub pnl: Option<Decimal>,
    /// Σ the fills' stated fees, a positive cost, a flip's split by quantity
    /// between its two trades; `None` when none states one.
    pub fees: Option<Decimal>,
    /// Percent move from `entry_price` to `exit_price`, signed so a profit is positive on a `short` too; `null` without either price.
    pub return_pct: Option<Decimal>,
    /// Execution ids, oldest first; a flip's fill is in both trades.
    pub fills: Vec<String>,
}

/// One side's running quantity and cost; `priced` false once any part had no
/// price.
#[derive(Default)]
struct Side {
    qty: Decimal,
    cost: Decimal,
    priced: bool,
}

impl Side {
    fn new() -> Self {
        Self {
            priced: true,
            ..Self::default()
        }
    }

    fn add(&mut self, qty: Decimal, price: Option<Decimal>) {
        self.qty += qty;
        match price {
            Some(price) => self.cost += price * qty,
            None => self.priced = false,
        }
    }

    fn price(&self) -> Option<Decimal> {
        (self.priced && !self.qty.is_zero()).then(|| (self.cost / self.qty).normalize())
    }
}

struct Open {
    /// Opening order, which the answer keeps.
    seq: usize,
    trade: RoundTrip,
    entry: Side,
    exit: Side,
    pnl: Option<Decimal>,
    /// A closing part booked no number: `pnl` stays `None`.
    broken: bool,
    /// The part of a flip's fill this trade's fee takes, by execution id;
    /// every other fill's whole.
    shares: BTreeMap<String, Decimal>,
}

/// Every trade `steps` make, in the order each opened.
pub fn round_trips(
    steps: &[Step],
    realized: &BTreeMap<String, Decimal>,
    unpriced: &BTreeSet<String>,
    fee_of: impl Fn(&str) -> Option<Decimal>,
    owner_of: impl Fn(&str) -> Option<String>,
) -> Vec<RoundTrip> {
    let mut open: BTreeMap<&Instrument, Open> = BTreeMap::new();
    let mut done: Vec<Open> = Vec::new();
    let mut seq = 0usize;
    let mut start = |step: &Step, net: Decimal, price: Option<Decimal>| {
        let mut entry = Side::new();
        entry.add(net.abs(), price);
        seq += 1;
        Open {
            seq,
            trade: RoundTrip {
                id: step
                    .execution_id
                    .clone()
                    .unwrap_or_else(|| format!("seed:{}:{}", step.instrument.id(), step.at)),
                symbol: step.instrument.id(),
                instrument: step.instrument.clone(),
                side: if net.is_sign_negative() {
                    "short"
                } else {
                    "long"
                }
                .to_string(),
                desk_id: None,
                owner: None,
                qty: Decimal::ZERO,
                entry_price: None,
                exit_price: None,
                opened_at: price.map(|_| step.at),
                closed_at: None,
                last_at: step.at,
                pnl: None,
                fees: None,
                return_pct: None,
                fills: step.execution_id.iter().cloned().collect(),
            },
            entry,
            exit: Side::new(),
            pnl: None,
            broken: false,
            shares: BTreeMap::new(),
        }
    };
    for step in steps {
        let (before, after) = (step.before, step.after);
        if let Some(trade) = open.get_mut(&step.instrument) {
            trade.trade.last_at = step.at;
            if let Some(x) = &step.execution_id {
                trade.trade.fills.push(x.clone());
            }
        }
        if before == after {
            continue;
        }
        let flips = !before.is_zero()
            && !after.is_zero()
            && before.is_sign_positive() != after.is_sign_positive();
        if !before.is_zero() {
            // Every write to the lot is a step, so a trade is open here; were
            // one not, the lot is older than anything the steps state.
            let trade = open
                .entry(&step.instrument)
                .or_insert_with(|| start(step, before, None));
            if !flips && after.abs() > before.abs() {
                trade.entry.add(after.abs() - before.abs(), step.price);
            } else {
                let reduced = if flips {
                    before.abs()
                } else {
                    before.abs() - after.abs()
                };
                trade.exit.add(reduced, step.price);
                let booked = step
                    .execution_id
                    .as_ref()
                    .filter(|x| !unpriced.contains(*x))
                    .and_then(|x| realized.get(x));
                match booked {
                    Some(booked) if !trade.broken => {
                        trade.pnl = Some(trade.pnl.unwrap_or_default() + booked);
                    }
                    _ => trade.broken = true,
                }
            }
            if after.is_zero() || flips {
                let mut trade = open.remove(&step.instrument).expect("held above");
                trade.trade.closed_at = Some(step.at);
                if let (true, Some(x)) = (flips, &step.execution_id) {
                    trade.shares.insert(x.clone(), flip_shares(before, after).0);
                }
                done.push(trade);
            }
        }
        if !after.is_zero() && (before.is_zero() || flips) {
            let mut next = start(step, after, step.price);
            if let (true, Some(x)) = (flips, &step.execution_id) {
                next.shares.insert(x.clone(), flip_shares(before, after).1);
            }
            open.insert(&step.instrument, next);
        }
    }
    done.extend(open.into_values());
    done.sort_by_key(|trade| trade.seq);
    done.into_iter()
        .map(|trade| finish(trade, &fee_of, &owner_of))
        .collect()
}

fn finish(
    open: Open,
    fee_of: &impl Fn(&str) -> Option<Decimal>,
    owner_of: &impl Fn(&str) -> Option<String>,
) -> RoundTrip {
    let Open {
        seq: _,
        mut trade,
        entry,
        exit,
        pnl,
        broken,
        shares,
    } = open;
    trade.qty = entry.qty.normalize();
    trade.entry_price = entry.price();
    trade.exit_price = exit.price();
    trade.pnl = if broken {
        None
    } else {
        pnl.map(|p| p.normalize())
    };
    trade.fees = trade
        .fills
        .iter()
        .filter_map(|x| Some(fee_of(x)? * shares.get(x).copied().unwrap_or(Decimal::ONE)))
        .reduce(|a, b| a + b)
        .map(|f| f.normalize());
    trade.owner = trade.fills.iter().find_map(|x| owner_of(x));
    trade.desk_id = trade
        .owner
        .as_deref()
        .and_then(|owner| owner.strip_prefix("seat:")?.split_once('/'))
        .map(|(desk, _)| desk.to_string());
    trade.return_pct = match (trade.entry_price, trade.exit_price) {
        (Some(entry), Some(exit)) if !entry.is_zero() => {
            let pct = (exit - entry) / entry * Decimal::ONE_HUNDRED;
            Some(if trade.side == "short" { -pct } else { pct }.normalize())
        }
        _ => None,
    };
    trade
}

/// Round trips opened by one intent, a spread's legs: a trip joins the latest
/// earlier combo of its intent.
#[derive(Debug, Clone, PartialEq)]
pub struct Combo {
    /// Indexes into [`FillTrades::trips`], opening order.
    pub trips: Vec<usize>,
    /// Σ, `None` if any trip's is `None`.
    pub pnl: Option<Decimal>,
    /// Σ of the `Some`.
    pub fees: Option<Decimal>,
    /// The earliest `Some`.
    pub opened_at: Option<i64>,
    /// The latest, `None` while any trip is open.
    pub closed_at: Option<i64>,
}

/// `trips` grouped by `intent_of`; a trip with no intent is its own combo.
pub fn combos(trips: &[RoundTrip], intent_of: impl Fn(&RoundTrip) -> Option<Uuid>) -> Vec<Combo> {
    let mut out: Vec<(Combo, Option<Uuid>)> = Vec::new();
    for (i, trip) in trips.iter().enumerate() {
        let intent = intent_of(trip);
        let at = intent.and_then(|x| out.iter().rposition(|(_, y)| *y == Some(x)));
        let Some(k) = at else {
            out.push((
                Combo {
                    trips: vec![i],
                    pnl: trip.pnl,
                    fees: trip.fees,
                    opened_at: trip.opened_at,
                    closed_at: trip.closed_at,
                },
                intent,
            ));
            continue;
        };
        let combo = &mut out[k].0;
        combo.trips.push(i);
        combo.pnl = combo.pnl.zip(trip.pnl).map(|(a, b)| a + b);
        combo.fees = match (combo.fees, trip.fees) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        combo.opened_at = match (combo.opened_at, trip.opened_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        combo.closed_at = combo.closed_at.zip(trip.closed_at).map(|(a, b)| a.max(b));
    }
    out.into_iter().map(|(combo, _)| combo).collect()
}

/// A fill list's walk, its trips and their combos.
pub struct FillTrades {
    pub lots: Lots,
    pub trips: Vec<RoundTrip>,
    pub combos: Vec<Combo>,
}

/// `fills` in order; execution ids are positions; fee off the fill; intent =
/// `Fill::id`. A simulated fill has no `execution_id`, and `Fill::id` is shared
/// by a spread's legs.
pub fn of_fills(fills: &[Fill], multiplier: impl Fn(&Instrument) -> Decimal) -> FillTrades {
    let stated: BTreeMap<String, Decimal> = fills
        .iter()
        .map(|f| (f.instrument.id(), multiplier(&f.instrument)))
        .collect();
    let mut lots = Lots::default();
    for (i, f) in fills.iter().enumerate() {
        lots.execute(
            &f.instrument,
            f.side,
            f.price,
            f.qty.abs(),
            &i.to_string(),
            f.at,
            &stated,
        );
    }
    let fill = |x: &str| fills.get(x.parse::<usize>().ok()?);
    let trips = round_trips(
        &lots.steps,
        &lots.realized,
        &lots.unpriced,
        |x| fill(x)?.fee,
        |_| None,
    );
    let combos = combos(&trips, |trip| Some(fill(trip.fills.first()?)?.id));
    FillTrades {
        lots,
        trips,
        combos,
    }
}

/// The closed-trade analytics a seat report states. Decimals
/// as text, full precision.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Analytics {
    /// Closed trades with a `pnl`; `unpriced` the closed ones without.
    pub trades: u32,
    /// A zero `pnl` is neither a win nor a loss.
    pub wins: u32,
    /// Closed trades with a negative `pnl`.
    pub losses: u32,
    /// Closed trades with no `pnl`.
    pub unpriced: u32,
    /// `wins` over `trades`, percent profitable.
    pub win_rate: Option<Decimal>,
    /// The sum of the winning trades' `pnl`.
    pub gross_profit: Decimal,
    /// Negative or zero.
    pub gross_loss: Decimal,
    /// `gross_profit` plus `gross_loss`.
    pub net: Decimal,
    /// The sum of the closed trades' stated fees, a positive cost; `null` when none states one.
    pub fees: Option<Decimal>,
    /// `gross_profit / |gross_loss|`, `null` without a loss.
    pub profit_factor: Option<Decimal>,
    /// `net / trades`, `null` without trades.
    pub expectancy: Option<Decimal>,
    /// The average win over the average loss, `null` without either.
    pub reward_risk: Option<Decimal>,
    /// The deepest of `drawdowns`: `0` with trades and none, `null` with no trades.
    pub max_drawdown: Option<Decimal>,
    /// The cumulative `pnl` after each closed trade, by `closed_at`, from 0.
    pub curve: Vec<Point>,
    pub drawdowns: Vec<Drawdown>,
}

/// One point of the cumulative `pnl` curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Point {
    /// UTC seconds of the closed trade.
    pub at: i64,
    /// The cumulative `pnl` through that trade.
    pub pnl: Decimal,
}

/// One run of `curve` under its peak.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Drawdown {
    /// `None` when the peak is the curve's start, 0.
    pub peak_at: Option<i64>,
    /// UTC seconds of the lowest point of the run.
    pub trough_at: i64,
    /// `None` while still under.
    pub recovered_at: Option<i64>,
    /// The peak less the lowest point of the run, a positive amount.
    pub depth: Decimal,
}

/// The analytics of `trades`' closed rows.
#[must_use]
pub fn analytics(trades: &[RoundTrip]) -> Analytics {
    let mut closed: Vec<(i64, Decimal, Option<Decimal>)> = Vec::new();
    let mut unpriced = 0u32;
    for trade in trades {
        let Some(closed_at) = trade.closed_at else {
            continue;
        };
        match trade.pnl {
            Some(pnl) => closed.push((closed_at, pnl, trade.fees)),
            None => unpriced += 1,
        }
    }
    closed.sort_by_key(|(at, ..)| *at);
    let (mut wins, mut losses) = (0u32, 0u32);
    let (mut gross_profit, mut gross_loss) = (Decimal::ZERO, Decimal::ZERO);
    for (_, pnl, _) in &closed {
        if *pnl > Decimal::ZERO {
            wins += 1;
            gross_profit += pnl;
        } else if *pnl < Decimal::ZERO {
            losses += 1;
            gross_loss += pnl;
        }
    }
    let net = gross_profit + gross_loss;
    let n = closed.len() as u32;
    let fees = closed
        .iter()
        .filter_map(|(_, _, fee)| *fee)
        .reduce(|a, b| a + b)
        .map(|f| f.normalize());

    let mut curve = Vec::with_capacity(closed.len());
    let mut drawdowns = Vec::new();
    let mut total = Decimal::ZERO;
    let (mut peak, mut peak_at) = (Decimal::ZERO, None);
    let mut trough: Option<(Decimal, i64)> = None;
    for (at, pnl, _) in &closed {
        total += pnl;
        curve.push(Point {
            at: *at,
            pnl: total.normalize(),
        });
        if total >= peak {
            if let Some((low, trough_at)) = trough.take() {
                drawdowns.push(Drawdown {
                    peak_at,
                    trough_at,
                    recovered_at: Some(*at),
                    depth: (peak - low).normalize(),
                });
            }
            (peak, peak_at) = (total, Some(*at));
        } else if trough.is_none_or(|(low, _)| total < low) {
            trough = Some((total, *at));
        }
    }
    if let Some((low, trough_at)) = trough {
        drawdowns.push(Drawdown {
            peak_at,
            trough_at,
            recovered_at: None,
            depth: (peak - low).normalize(),
        });
    }
    let max_drawdown = (n > 0).then(|| {
        drawdowns
            .iter()
            .map(|d| d.depth)
            .max()
            .unwrap_or_default()
            .normalize()
    });
    let ratio = |a: Decimal, b: Decimal| (!b.is_zero()).then(|| (a / b).normalize());
    Analytics {
        trades: n,
        wins,
        losses,
        unpriced,
        win_rate: ratio(Decimal::from(wins) * Decimal::ONE_HUNDRED, Decimal::from(n)),
        gross_profit: gross_profit.normalize(),
        gross_loss: gross_loss.normalize(),
        net: net.normalize(),
        fees,
        profit_factor: ratio(gross_profit, -gross_loss),
        expectancy: ratio(net, Decimal::from(n)),
        reward_risk: (wins > 0 && losses > 0).then(|| {
            (gross_profit / Decimal::from(wins) / (-gross_loss / Decimal::from(losses))).normalize()
        }),
        max_drawdown,
        curve,
        drawdowns,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amd() -> Instrument {
        Instrument::Equity {
            symbol: "AMD".to_string(),
        }
    }

    /// An execution's step, or a fill-less one (seed, adoption) at `price` None.
    fn step(id: Option<&str>, at: i64, price: Option<i64>, before: i64, after: i64) -> Step {
        let (before, after) = (Decimal::from(before), Decimal::from(after));
        let reduces = !before.is_zero()
            && (after.is_zero()
                || before.is_sign_positive() != after.is_sign_positive()
                || after.abs() < before.abs());
        Step {
            instrument: amd(),
            at,
            execution_id: id.map(str::to_string),
            price: price.map(Decimal::from),
            before,
            after,
            closed: if reduces && id.is_some() {
                before.abs().min((before - after).abs())
            } else {
                Decimal::ZERO
            },
            basis: None,
            multiplier: None,
        }
    }

    fn walk(steps: &[Step], realized: &[(&str, i64)], unpriced: &[&str]) -> Vec<RoundTrip> {
        round_trips(
            steps,
            &realized
                .iter()
                .map(|(x, r)| (x.to_string(), Decimal::from(*r)))
                .collect(),
            &unpriced.iter().map(|x| x.to_string()).collect(),
            |x| (x == "x1").then(|| Decimal::new(35, 2)),
            |x| (x == "x1").then(|| "seat:desk-1/orb".to_string()),
        )
    }

    /// The anchor's lot is older than the journal: no entry price or open time.
    #[test]
    fn a_seed_opened_trade_has_no_entry_price_or_open_time() {
        let trades = walk(
            &[
                step(None, 100, None, 0, 10),
                step(Some("x2"), 200, Some(110), 10, 0),
            ],
            &[],
            &["x2"],
        );

        assert_eq!(trades.len(), 1, "{trades:?}");
        let trade = &trades[0];
        assert_eq!(trade.id, "seed:AMD:100");
        assert_eq!((trade.entry_price, trade.opened_at), (None, None));
        assert_eq!(trade.exit_price, Some(Decimal::from(110)));
        assert_eq!(
            (trade.closed_at, trade.pnl, trade.return_pct),
            (Some(200), None, None)
        );
        assert_eq!(trade.fills, ["x2"]);
        assert_eq!(
            (trade.fees, trade.desk_id.as_deref(), trade.owner.as_deref()),
            (None, None, None)
        );
    }

    /// An adoption that flattens the lot closes the trade with no number.
    #[test]
    fn an_adoption_closed_trade_has_no_pnl() {
        let trades = walk(
            &[
                step(Some("x1"), 100, Some(100), 0, 10),
                step(None, 200, None, 10, 0),
            ],
            &[],
            &[],
        );

        let trade = &trades[0];
        assert_eq!(trade.closed_at, Some(200));
        assert_eq!((trade.pnl, trade.exit_price), (None, None));
        assert_eq!(trade.entry_price, Some(Decimal::from(100)));
        assert_eq!(trade.fees, Some(Decimal::new(35, 2)));
        assert_eq!(trade.desk_id.as_deref(), Some("desk-1"));
        assert_eq!(trade.owner.as_deref(), Some("seat:desk-1/orb"));
    }

    /// One closing fill the fold could not price nulls the whole trade's pnl.
    #[test]
    fn an_unpriced_close_nulls_the_pnl() {
        let steps = [
            step(Some("x1"), 100, Some(100), 0, 10),
            step(Some("x2"), 200, Some(110), 10, 5),
            step(Some("x3"), 300, Some(120), 5, 0),
        ];
        let priced = walk(&steps, &[("x2", 50), ("x3", 100)], &[]);
        assert_eq!(priced[0].pnl, Some(Decimal::from(150)));
        assert_eq!(priced[0].exit_price, Some(Decimal::from(115)));

        assert_eq!(
            walk(&steps, &[("x2", 50), ("x3", 100)], &["x3"])[0].pnl,
            None,
            "an unpriced close books none, whatever else is on record",
        );
        assert_eq!(
            walk(&steps, &[("x2", 50)], &[])[0].pnl,
            None,
            "a close with no realized (multiplier unknown) books none",
        );
    }

    /// A dust step joins the open trade's fills and moves nothing.
    #[test]
    fn a_step_that_moves_nothing_joins_the_open_trade() {
        let trades = walk(
            &[
                step(Some("x1"), 100, Some(100), 0, 10),
                step(Some("x2"), 150, Some(100), 10, 10),
            ],
            &[],
            &[],
        );

        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].fills, ["x1", "x2"]);
        assert_eq!(
            (trades[0].qty, trades[0].last_at, trades[0].closed_at),
            (Decimal::from(10), 150, None)
        );
    }

    /// A flip's fee splits by quantity, a reversal booking as an
    /// exit plus an entry: the trades' fees sum to the fills'.
    #[test]
    fn a_flips_fee_splits_between_its_two_trades() {
        let trades = round_trips(
            &[
                step(Some("x1"), 100, Some(100), 0, 10),
                step(Some("x2"), 200, Some(110), 10, -5),
            ],
            &BTreeMap::from([("x2".to_string(), Decimal::from(100))]),
            &BTreeSet::new(),
            |x| (x == "x2").then(|| Decimal::new(30, 2)),
            |_| None,
        );

        assert_eq!(trades.len(), 2, "{trades:?}");
        assert_eq!(
            (trades[0].fees, trades[1].fees),
            (Some(Decimal::new(2, 1)), Some(Decimal::new(1, 1)))
        );
        assert_eq!(
            trades[0].fees.unwrap() + trades[1].fees.unwrap(),
            Decimal::new(30, 2)
        );
    }

    fn closed(at: i64, pnl: Option<i64>) -> RoundTrip {
        RoundTrip {
            id: format!("x{at}"),
            symbol: "AMD".to_string(),
            instrument: amd(),
            side: "long".to_string(),
            desk_id: None,
            owner: None,
            qty: Decimal::ONE,
            entry_price: None,
            exit_price: None,
            opened_at: None,
            closed_at: Some(at),
            last_at: at,
            pnl: pnl.map(Decimal::from),
            fees: Some(Decimal::ONE),
            return_pct: None,
            fills: vec![],
        }
    }

    #[test]
    fn analytics_states_the_ratios_and_drawdown_runs() {
        let mut open = closed(9, Some(500));
        open.closed_at = None;
        // Out of order on purpose: the curve runs by `closed_at`.
        let trades = [
            closed(3, Some(-150)),
            closed(1, Some(100)),
            closed(2, Some(-50)),
            closed(4, Some(0)),
            closed(5, Some(300)),
            closed(6, None),
            closed(7, Some(-40)),
            open,
        ];
        let a = analytics(&trades);
        let d = |n: i64| Decimal::from(n);

        assert_eq!((a.trades, a.wins, a.losses, a.unpriced), (6, 2, 3, 1));
        // Percent profitable: wins over every closed trade, the zero one too.
        assert_eq!(a.win_rate, Some((d(200) / d(6)).normalize()));
        assert_eq!(
            (a.gross_profit, a.gross_loss, a.net),
            (d(400), d(-240), d(160))
        );
        assert_eq!(a.fees, Some(d(6)));
        assert_eq!(a.profit_factor, Some((d(400) / d(240)).normalize()));
        assert_eq!(a.expectancy, Some((d(160) / d(6)).normalize()));
        // (400 / 2) / (240 / 3)
        assert_eq!(a.reward_risk, Some(Decimal::new(25, 1)));
        assert_eq!(
            a.curve.iter().map(|p| (p.at, p.pnl)).collect::<Vec<_>>(),
            [
                (1, d(100)),
                (2, d(50)),
                (3, d(-100)),
                (4, d(-100)),
                (5, d(200)),
                (7, d(160))
            ]
        );
        assert_eq!(
            a.drawdowns,
            [
                Drawdown {
                    peak_at: Some(1),
                    trough_at: 3,
                    recovered_at: Some(5),
                    depth: d(200)
                },
                Drawdown {
                    peak_at: Some(5),
                    trough_at: 7,
                    recovered_at: None,
                    depth: d(40)
                },
            ]
        );
        assert_eq!(a.max_drawdown, Some(d(200)));
    }

    #[test]
    fn analytics_nulls_what_it_cannot_state() {
        let none = analytics(&[]);
        assert_eq!(
            (
                none.trades,
                none.expectancy,
                none.max_drawdown,
                none.win_rate
            ),
            (0, None, None, None)
        );
        assert!(none.curve.is_empty() && none.drawdowns.is_empty());

        let wins = analytics(&[closed(1, Some(10)), closed(2, Some(20))]);
        assert_eq!((wins.profit_factor, wins.reward_risk), (None, None));
        assert_eq!(wins.max_drawdown, Some(Decimal::ZERO));

        let under = analytics(&[closed(1, Some(-10))]);
        assert_eq!(
            under.drawdowns,
            [Drawdown {
                peak_at: None,
                trough_at: 1,
                recovered_at: None,
                depth: Decimal::from(10)
            }],
            "the curve starts at 0, its first peak",
        );
    }

    /// A fill of intent `intent` on `symbol`, `qty` signed.
    fn fill(
        symbol: &str,
        intent: u64,
        at: i64,
        qty: i64,
        price: Decimal,
        fee: Option<Decimal>,
    ) -> Fill {
        Fill {
            id: Uuid::from_u64_pair(0, intent),
            instrument: Instrument::of_symbol(symbol).expect("a symbol"),
            leg: None,
            side: if qty > 0 {
                crate::intent::Side::Buy
            } else {
                crate::intent::Side::Sell
            },
            qty: Decimal::from(qty.abs()),
            price,
            at,
            order_id: None,
            execution_id: None,
            fee,
            fee_in_kind: None,
            realized: None,
            source: crate::execution::FillSource::Replay,
        }
    }

    const SHORT: &str = "AAPL250304P00200000";
    const LONG: &str = "AAPL250304P00195000";

    #[test]
    fn a_fill_lists_flip_splits_its_fee_by_quantity() {
        let t = of_fills(
            &[
                fill("AMD", 1, 60, 10, Decimal::from(100), None),
                fill(
                    "AMD",
                    2,
                    120,
                    -15,
                    Decimal::from(110),
                    Some(Decimal::new(30, 2)),
                ),
            ],
            |_| Decimal::ONE,
        );

        assert_eq!(t.trips.len(), 2, "{:?}", t.trips);
        assert_eq!(t.trips[0].fills, ["0", "1"]);
        assert_eq!(t.trips[0].pnl, Some(Decimal::from(100)));
        assert_eq!(
            (t.trips[0].fees, t.trips[1].fees),
            (Some(Decimal::new(2, 1)), Some(Decimal::new(1, 1)))
        );
        assert_eq!(
            (t.trips[1].side.as_str(), t.trips[1].qty),
            ("short", Decimal::from(5))
        );
        assert_eq!(t.combos.len(), 2);
        assert_eq!(
            (t.combos[0].closed_at, t.combos[1].closed_at),
            (Some(120), None)
        );
    }

    #[test]
    fn an_add_then_a_partial_close_is_one_open_trip() {
        let t = of_fills(
            &[
                fill("AMD", 1, 60, 10, Decimal::from(100), None),
                fill("AMD", 2, 120, 10, Decimal::from(110), None),
                fill("AMD", 3, 180, -5, Decimal::from(120), None),
            ],
            |_| Decimal::ONE,
        );

        assert_eq!(t.trips.len(), 1);
        let trip = &t.trips[0];
        assert_eq!(
            (trip.qty, trip.entry_price, trip.exit_price),
            (
                Decimal::from(20),
                Some(Decimal::from(105)),
                Some(Decimal::from(120))
            )
        );
        assert_eq!((trip.pnl, trip.closed_at), (Some(Decimal::from(75)), None));
        let amd = Instrument::of_symbol("AMD").unwrap();
        assert_eq!(
            t.lots.open[&amd],
            (Decimal::from(15), Some(Decimal::from(105)))
        );
    }

    /// A put vertical sold for a 0.40 credit and bought back for 0.20: two
    /// trips, one combo worth (0.40 − 0.20) × 100.
    #[test]
    fn a_spreads_legs_join_by_intent() {
        let px = |cents: i64| Decimal::new(cents, 2);
        let t = of_fills(
            &[
                fill(SHORT, 1, 60, -1, px(120), None),
                fill(LONG, 1, 60, 1, px(80), None),
                fill(SHORT, 2, 600, 1, px(50), None),
                fill(LONG, 2, 600, -1, px(30), None),
            ],
            |_| Decimal::ONE_HUNDRED,
        );

        assert_eq!(
            t.trips.iter().map(|x| x.pnl).collect::<Vec<_>>(),
            [Some(Decimal::from(70)), Some(Decimal::from(-50))]
        );
        assert_eq!(
            t.combos,
            [Combo {
                trips: vec![0, 1],
                pnl: Some(Decimal::from(20)),
                fees: None,
                opened_at: Some(60),
                closed_at: Some(600),
            }]
        );
    }

    #[test]
    fn a_contracts_multiplier_prices_its_realized() {
        let fills = [
            fill(SHORT, 1, 60, 2, Decimal::new(150, 2), None),
            fill(SHORT, 2, 120, -2, Decimal::from(2), None),
        ];
        let t = of_fills(&fills, |_| Decimal::ONE_HUNDRED);

        assert_eq!(t.lots.realized["1"], Decimal::from(100));
        assert_eq!(t.lots.steps[1].multiplier, Some(Decimal::ONE_HUNDRED));
        assert_eq!(t.combos[0].pnl, Some(Decimal::from(100)));
        let points = of_fills(&fills, |_| Decimal::ONE);
        assert_eq!(points.combos[0].pnl, Some(Decimal::ONE));
    }
}
