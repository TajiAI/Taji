//! A trade idea's candidate instruments priced over a kept study's session
//! paths: each row's dollars at risk and to win, its mean payoff after its
//! route's all-in costs, and that per $1 at risk. The agent names the
//! candidates and the price each maps from (ADR 0002); the arithmetic is
//! here. An item is bracketed at the idea's stop and take in percent, judged
//! on each bar's low and high, the stop first where one bar reaches both; a
//! spread settles at intrinsic at the path's end,
//! bought at its legs' natural ask; an event contract is answered unpriced.

use rust_decimal::prelude::FromPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::intent::{Instrument, Leg, OptionRight};
use taji_brokerage::{InstrumentClass, Side, Subject};

use super::path::Reach;
use crate::wire::SideWord;

/// A trade idea on a study's symbol and the instruments that could carry it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdeaAsk {
    /// A kept study run's id on this Desk.
    pub study: String,
    /// One split side's own sessions; absent = every full path of the study's path row.
    #[serde(default)]
    pub split: Option<IdeaSplit>,
    pub side: SideWord,
    /// The entry on the study's symbol, as draft/stage's `price`.
    pub entry: Decimal,
    /// The stop on the study's symbol: under `entry` on a buy, above on a sell.
    pub stop: Decimal,
    /// The take on the study's symbol: above `entry` on a buy, under on a sell.
    pub take: Decimal,
    /// 1 to 8, answered in this order.
    pub candidates: Vec<IdeaCandidate>,
}

/// One of the study card's `splits` and which side of it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdeaSplit {
    /// The split's place in the card's `splits`.
    pub index: usize,
    /// The side whose sessions it reads: the feature above the split's figure, or not.
    pub above: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum IdeaCandidate {
    /// A future or an equity, bracketed at the idea's stop and take in percent.
    Item {
        /// A future or an equity, `kind:text` (`future:NQZ26`, `equity:QQQ`).
        symbol: String,
        /// Contracts or shares.
        qty: Decimal,
        /// The item's price now, which the idea's percent moves map from.
        price: Decimal,
    },
    /// 1 to 4 option legs as draft/stage's `legs`; `price` the underlying's now.
    Spread {
        /// The legs' underlying, `kind:text`.
        symbol: String,
        /// The underlying's price now, which the path's end moves by its percent.
        price: Decimal,
        /// Combos.
        qty: Decimal,
        legs: Vec<Leg>,
    },
    /// Answered unpriced until a provider quotes event contracts.
    Event {
        /// The row's label, verbatim.
        label: String,
    },
}

/// The comparison: one row per candidate, in the ask's order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IdeaCompare {
    /// `cmp-<n>`, counted across relaunches; what draft/stage's `compare` names.
    pub id: String,
    /// The study whose sessions it is priced over.
    pub study: String,
    /// `<Sell|Buy> <symbol key> <entry> · stop <stop> · take <take>`.
    pub idea: String,
    /// The sessions every row is priced over.
    pub sessions: u32,
    /// How every row is priced, in words.
    pub basis: String,
    /// One per candidate, in the ask's order.
    pub rows: Vec<IdeaRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IdeaRow {
    /// The candidate in words: `NQZ26 · 1 future`, `QQQ · short 100 shares`, `SPY 0DTE put spread ×2`, an event's own.
    pub label: String,
    /// The candidate's item; `null` on an event row.
    pub symbol: Option<String>,
    /// How it pays: a bracket's exits, a spread's settle, or an event's binary.
    pub pays: IdeaPays,
    /// Dollars lost at the stop, or a spread's worst settle.
    pub at_risk: Option<Decimal>,
    /// Dollars won at the take, or a spread's best settle.
    pub reward: Option<Decimal>,
    /// The candidate's route's chosen row `cost.all_in`.
    pub costs: Option<Decimal>,
    /// The routed row's handle.
    pub account: Option<String>,
    /// (mean payoff − costs) ÷ at_risk.
    pub ev_per_usd: Option<Decimal>,
    pub terms: Option<IdeaTerms>,
    /// Why a figure is null: the route's refusal, `fee not measured on <acct>`, `no net quote: <why>`, `no point value for <symbol>`, the event line.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IdeaPays {
    Bracket,
    Spread,
    Binary,
}

/// How the sessions ended for one row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IdeaTerms {
    pub took: IdeaTally,
    pub stopped: IdeaTally,
    pub between: IdeaBetween,
    /// Mean payoff − costs; present only where `costs` is.
    pub net: Option<Decimal>,
}

/// Sessions ending at one exit, and the dollars each paid there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IdeaTally {
    /// Sessions.
    pub n: u32,
    /// Dollars each paid, before costs.
    pub usd: Decimal,
}

/// Sessions ending at neither exit, and their mean payoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IdeaBetween {
    /// Sessions.
    pub n: u32,
    /// Their mean payoff in dollars, before costs; `null` with none.
    pub avg: Option<Decimal>,
}

/// One session from its entry close, offsets 0..=after: each bar's close
/// and its low and high as returns.
pub struct Session {
    pub closes: Vec<f64>,
    pub reach: Reach,
}

/// The candidate's route: `Ok((account, all_in))` or the refusal words.
pub type Costed = Result<(String, Option<Decimal>), String>;

/// What the kernel read for one candidate, in the ask's order.
pub enum Priced {
    Item {
        label: String,
        /// Dollars per point of one contract or share (1 for an equity); `None` where unknown.
        units_per_point: Option<Decimal>,
        cost: Costed,
    },
    Spread {
        label: String,
        multiplier: Decimal,
        /// The legs' natural-ask net, or why there is none.
        ask: Result<Decimal, String>,
        cost: Costed,
    },
    Event,
}

const EVENT_WHY: &str = "no linked provider quotes event contracts";

/// `<Sell|Buy> <key> <entry> · stop <stop> · take <take>`.
#[must_use]
pub fn idea(ask: &IdeaAsk, key: &str) -> String {
    let side = match ask.side.0 {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    };
    format!(
        "{side} {key} {} · stop {} · take {}",
        ask.entry, ask.stop, ask.take
    )
}

/// How every row is priced, `key` the study's symbol.
#[must_use]
pub fn basis(key: &str) -> String {
    format!(
        "Each session's path from the entry close, its exits judged on each bar's low and high, the stop first where one bar reaches both; another symbol moves as {key} moved, in percent; a spread settles at intrinsic at the path's end, bought at the legs' natural ask; costs are each route's all-in. Borrow, exchange and regulatory fees are not counted beyond the SEC sale fee a route's venue declares."
    )
}

/// An item candidate's label: `<key> · <qty> future(s)` (`micro(s)` for a
/// micro), `<key> · <short >?<qty> shares`, else `<key> · <qty>`.
#[must_use]
pub fn item_label(item: &Subject, qty: Decimal, side: Side, micro: bool) -> String {
    let (key, qty) = (item.key(), qty.normalize());
    let plural = if qty == Decimal::ONE { "" } else { "s" };
    match item.class() {
        Some(InstrumentClass::Future) => {
            let unit = if micro { "micro" } else { "future" };
            format!("{key} · {qty} {unit}{plural}")
        }
        Some(InstrumentClass::Equity) => {
            let short = if side == Side::Sell { "short " } else { "" };
            format!("{key} · {short}{qty} shares")
        }
        _ => format!("{key} · {qty}"),
    }
}

/// A spread's label: `<key> <0DTE|Mon D> <put|call|> spread ×<qty>`, `0DTE`
/// where every leg expires on `today` (the kernel clock's ET date), else the
/// first leg's expiry.
#[must_use]
pub fn spread_label(key: &str, legs: &[Leg], qty: Decimal, today: jiff::civil::Date) -> String {
    let options: Vec<(jiff::civil::Date, OptionRight)> = legs
        .iter()
        .filter_map(|leg| match &leg.instrument {
            Instrument::Option { expiry, right, .. } => Some((*expiry, *right)),
            _ => None,
        })
        .collect();
    let when = if options.iter().all(|(expiry, _)| *expiry == today) {
        "0DTE".to_string()
    } else {
        options.first().map_or_else(String::new, |(expiry, _)| {
            expiry.strftime("%b %-d").to_string()
        })
    };
    let right = if options.iter().all(|(_, r)| *r == OptionRight::Put) {
        " put"
    } else if options.iter().all(|(_, r)| *r == OptionRight::Call) {
        " call"
    } else {
        ""
    };
    format!("{key} {when}{right} spread ×{}", qty.normalize())
}

/// The ask's own faults, as `bad_ask` words: the candidates' count, the
/// exits' sides, a nonpositive qty or price, legs that are not 1 to 4
/// options, a spread whose short calls outnumber its long.
pub fn check(ask: &IdeaAsk) -> Result<(), String> {
    if ask.candidates.is_empty() || ask.candidates.len() > 8 {
        return Err("candidates are 1 to 8".into());
    }
    let (lo, hi) = match ask.side.0 {
        Side::Buy => (ask.stop, ask.take),
        Side::Sell => (ask.take, ask.stop),
    };
    if !(Decimal::ZERO < lo && lo < ask.entry && ask.entry < hi) {
        return Err(match ask.side.0 {
            Side::Buy => "a buy's stop is under its entry and its take above".into(),
            Side::Sell => "a sell's stop is above its entry and its take under".into(),
        });
    }
    for candidate in &ask.candidates {
        let (symbol, qty, price) = match candidate {
            IdeaCandidate::Item { symbol, qty, price } => (symbol, qty, price),
            IdeaCandidate::Spread {
                symbol,
                qty,
                price,
                legs,
            } => {
                if legs.is_empty() || legs.len() > 4 {
                    return Err(format!("{symbol}: a spread has 1 to 4 legs"));
                }
                if legs
                    .iter()
                    .any(|leg| strike_right(leg).is_none() || leg.ratio == 0)
                {
                    return Err(format!("{symbol}: a spread's legs are options, ratio ≥ 1"));
                }
                let calls = |side| {
                    legs.iter()
                        .filter(|leg| {
                            leg.side == side
                                && strike_right(leg).is_some_and(|(_, r)| r == OptionRight::Call)
                        })
                        .map(|leg| leg.ratio)
                        .sum::<u32>()
                };
                if calls(Side::Sell) > calls(Side::Buy) {
                    return Err("a spread's risk is defined: every short call covered".into());
                }
                (symbol, qty, price)
            }
            IdeaCandidate::Event { .. } => continue,
        };
        if *qty <= Decimal::ZERO || *price <= Decimal::ZERO {
            return Err(format!("{symbol}: qty and price are positive"));
        }
    }
    Ok(())
}

/// Each candidate's row off what the kernel read for it, `priced` in the
/// ask's order, over `sessions`.
#[must_use]
pub fn compare(ask: &IdeaAsk, sessions: &[Session], priced: &[Priced]) -> Vec<IdeaRow> {
    debug_assert_eq!(ask.candidates.len(), priced.len());
    ask.candidates
        .iter()
        .zip(priced)
        .map(|(candidate, priced)| match (candidate, priced) {
            (
                IdeaCandidate::Item {
                    symbol, qty, price, ..
                },
                Priced::Item {
                    label,
                    units_per_point,
                    cost,
                },
            ) => {
                let payoffs = units_per_point
                    .map(|pv| bracket(ask, sessions, *price * *qty * pv))
                    .ok_or_else(|| format!("no point value for {symbol}"));
                row(label, symbol, IdeaPays::Bracket, payoffs, cost)
            }
            (
                IdeaCandidate::Spread {
                    symbol,
                    price,
                    qty,
                    legs,
                },
                Priced::Spread {
                    label,
                    multiplier,
                    ask: net,
                    cost,
                },
            ) => {
                let payoffs = net
                    .as_ref()
                    .map(|net| settle(legs, *price, *qty * *multiplier, *net, sessions))
                    .map_err(|why| format!("no net quote: {why}"));
                row(label, symbol, IdeaPays::Spread, payoffs, cost)
            }
            (IdeaCandidate::Event { label }, _) => IdeaRow {
                label: label.clone(),
                symbol: None,
                pays: IdeaPays::Binary,
                at_risk: None,
                reward: None,
                costs: None,
                account: None,
                ev_per_usd: None,
                terms: None,
                why: Some(EVENT_WHY.into()),
            },
            (IdeaCandidate::Item { symbol, .. } | IdeaCandidate::Spread { symbol, .. }, _) => {
                unreachable!("{symbol} priced as another kind")
            }
        })
        .collect()
}

/// One row's payoff per session, with its worst and best.
struct Payoffs {
    at_risk: Decimal,
    reward: Decimal,
    each: Vec<Decimal>,
}

/// The bracket's payoff per session on `notional` (price × qty × point
/// value): the stop or take at the first bar whose low or high reaches it,
/// the stop where one bar reaches both since the order within a bar is
/// unknown, else the last close.
fn bracket(ask: &IdeaAsk, sessions: &[Session], notional: Decimal) -> Payoffs {
    let fs = (ask.entry - ask.stop).abs() / ask.entry;
    let ft = (ask.take - ask.entry).abs() / ask.entry;
    let s = if ask.side.0 == Side::Buy { 1.0 } else { -1.0 };
    let moved = |r: f64| Decimal::from_f64(s * r).unwrap_or_default();
    let each = sessions
        .iter()
        .map(|Session { closes, reach }| {
            let mut last = Decimal::ZERO;
            let bars = closes.iter().zip(&reach.lows).zip(&reach.highs);
            for ((&close, &low), &high) in bars.skip(1) {
                let (low, high) = (moved(low), moved(high));
                if low.min(high) <= -fs {
                    return -fs * notional;
                }
                if low.max(high) >= ft {
                    return ft * notional;
                }
                last = moved(close);
            }
            last * notional
        })
        .collect();
    Payoffs {
        at_risk: fs * notional,
        reward: ft * notional,
        each,
    }
}

/// The spread's settle at intrinsic on each session's last close, less the
/// net paid; risk and reward over 0, each strike and twice the highest.
fn settle(
    legs: &[Leg],
    price: Decimal,
    size: Decimal,
    net: Decimal,
    sessions: &[Session],
) -> Payoffs {
    let payoff = |at: Decimal| {
        legs.iter()
            .filter_map(|leg| Some((leg, strike_right(leg)?)))
            .map(|(leg, (strike, right))| {
                let intrinsic = match right {
                    OptionRight::Call => (at - strike).max(Decimal::ZERO),
                    OptionRight::Put => (strike - at).max(Decimal::ZERO),
                };
                let sign = if leg.side == Side::Buy { 1 } else { -1 };
                Decimal::from(sign * i64::from(leg.ratio)) * intrinsic
            })
            .sum::<Decimal>()
            * size
            - net * size
    };
    let strikes: Vec<Decimal> = legs
        .iter()
        .filter_map(|l| Some(strike_right(l)?.0))
        .collect();
    let top = strikes.iter().copied().max().unwrap_or_default();
    let ends: Vec<Decimal> = [Decimal::ZERO, top * Decimal::TWO]
        .into_iter()
        .chain(strikes)
        .map(payoff)
        .collect();
    let each = sessions
        .iter()
        .map(|Session { closes, .. }| {
            let end = closes.last().copied().unwrap_or_default();
            payoff(price * Decimal::from_f64(1.0 + end).unwrap_or(Decimal::ONE))
        })
        .collect();
    Payoffs {
        at_risk: -ends.iter().copied().min().unwrap_or_default(),
        reward: ends.into_iter().max().unwrap_or_default(),
        each,
    }
}

fn strike_right(leg: &Leg) -> Option<(Decimal, OptionRight)> {
    match &leg.instrument {
        Instrument::Option { strike, right, .. } => Some((*strike, *right)),
        _ => None,
    }
}

fn row(
    label: &str,
    symbol: &str,
    pays: IdeaPays,
    payoffs: Result<Payoffs, String>,
    cost: &Costed,
) -> IdeaRow {
    let (account, costs, cost_why) = match cost {
        Ok((account, Some(all_in))) => (Some(account.clone()), Some(*all_in), None),
        Ok((account, None)) => (
            Some(account.clone()),
            None,
            Some(format!("fee not measured on {account}")),
        ),
        Err(refused) => (None, None, Some(refused.clone())),
    };
    let mut row = IdeaRow {
        label: label.into(),
        symbol: Some(symbol.into()),
        pays,
        at_risk: None,
        reward: None,
        costs,
        account,
        ev_per_usd: None,
        terms: None,
        why: cost_why,
    };
    let p = match payoffs {
        Ok(p) => p,
        Err(why) => {
            row.why = Some(why);
            return row;
        }
    };
    let cent = |d: Decimal| usd(d);
    let (mut took, mut stopped, mut between) = (0u32, 0u32, Vec::new());
    for payoff in &p.each {
        if cent(*payoff) == cent(p.reward) {
            took += 1;
        } else if cent(*payoff) == cent(-p.at_risk) {
            stopped += 1;
        } else {
            between.push(*payoff);
        }
    }
    let mean = |xs: &[Decimal]| {
        (!xs.is_empty()).then(|| xs.iter().sum::<Decimal>() / Decimal::from(xs.len()))
    };
    let net = mean(&p.each).zip(costs).map(|(m, c)| m - c);
    row.ev_per_usd = net
        .filter(|_| p.at_risk > Decimal::ZERO)
        .map(|n| (n / p.at_risk).round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero));
    row.terms = Some(IdeaTerms {
        took: IdeaTally {
            n: took,
            usd: usd(p.reward),
        },
        stopped: IdeaTally {
            n: stopped,
            usd: usd(-p.at_risk),
        },
        between: IdeaBetween {
            n: u32::try_from(between.len()).unwrap_or(u32::MAX),
            avg: mean(&between).map(usd),
        },
        net: net.map(usd),
    });
    row.at_risk = Some(usd(p.at_risk));
    row.reward = Some(usd(p.reward));
    row
}

fn usd(d: Decimal) -> Decimal {
    d.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! dec {
        ($($t:tt)+) => {
            stringify!($($t)+).replace(' ', "").parse::<Decimal>().unwrap()
        };
    }

    fn ask(
        side: &str,
        entry: Decimal,
        stop: Decimal,
        take: Decimal,
        candidates: serde_json::Value,
    ) -> IdeaAsk {
        serde_json::from_value(serde_json::json!({
            "study": "s-1", "side": side, "entry": entry, "stop": stop, "take": take,
            "candidates": candidates,
        }))
        .unwrap()
    }

    fn item(symbol: &str, qty: u32, price: Decimal) -> serde_json::Value {
        serde_json::json!({"kind": "item", "symbol": symbol, "qty": qty, "price": price})
    }

    fn costed(all_in: Decimal) -> Costed {
        Ok(("tradestation_2290".into(), Some(all_in)))
    }

    /// Sessions whose bars' lows and highs are their closes.
    fn on_closes(closes: Vec<Vec<f64>>) -> Vec<Session> {
        (closes.into_iter())
            .map(|closes| Session {
                reach: Reach {
                    lows: closes.clone(),
                    highs: closes.clone(),
                },
                closes,
            })
            .collect()
    }

    /// 100 shares at 100, its one session's `closes`, `lows` and `highs`.
    fn shares(ask: &IdeaAsk, closes: [f64; 3], lows: [f64; 3], highs: [f64; 3]) -> IdeaTerms {
        let sessions = [Session {
            closes: closes.to_vec(),
            reach: Reach {
                lows: lows.to_vec(),
                highs: highs.to_vec(),
            },
        }];
        let priced = [Priced::Item {
            label: "SPY · 100 shares".into(),
            units_per_point: Some(dec!(1)),
            cost: costed(dec!(0)),
        }];
        compare(ask, &sessions, &priced)[0].terms.clone().unwrap()
    }

    /// A session takes, stops or ends between, each at its own dollars: on
    /// closes a future's three, and on a bar's low and high a take no close
    /// reached and a stop where one bar reached both.
    #[test]
    fn a_bracketed_session_takes_or_stops_where_a_bar_reaches_and_else_ends_between() {
        let short = ask(
            "sell",
            dec!(21470),
            dec!(21490),
            dec!(21444),
            serde_json::json!([item("future:NQZ26", 1, dec!(21470))]),
        );
        // Sell: a fall of 26/21470 (0.1211%) takes, a rise of 20/21470 (0.0932%) stops.
        let sessions = on_closes(vec![
            vec![0.0, -0.0005, -0.0013, 0.002],
            vec![0.0, 0.0001, 0.001],
            vec![0.0, 0.0002, -0.0005],
        ]);
        let priced = [Priced::Item {
            label: "NQZ26 · 1 future".into(),
            units_per_point: Some(dec!(20)),
            cost: costed(dec!(7.50)),
        }];
        let rows = compare(&short, &sessions, &priced);
        let row = &rows[0];
        assert_eq!(
            (row.at_risk, row.reward),
            (Some(dec!(400.00)), Some(dec!(520.00)))
        );
        let terms = row.terms.as_ref().unwrap();
        assert_eq!((terms.took.n, terms.took.usd), (1, dec!(520.00)));
        assert_eq!((terms.stopped.n, terms.stopped.usd), (1, dec!(-400.00)));
        // Neither: short from 21470, the last close 0.05% under: 0.0005 × 21470 × 20.
        assert_eq!(
            (terms.between.n, terms.between.avg),
            (1, Some(dec!(214.70)))
        );
        // (520 − 400 + 214.70) ÷ 3 − 7.50 = 104.0667; ÷ 400 = 0.26.
        assert_eq!(terms.net, Some(dec!(104.07)));
        assert_eq!(row.ev_per_usd, Some(dec!(0.26)));
        assert_eq!(row.account.as_deref(), Some("tradestation_2290"));
        assert_eq!(
            (row.symbol.as_deref(), row.pays, row.why.as_ref()),
            (Some("future:NQZ26"), IdeaPays::Bracket, None)
        );

        let spy = serde_json::json!([item("equity:SPY", 100, dec!(100))]);
        let buy = ask("buy", dec!(100), dec!(99), dec!(102), spy.clone());
        let sell = ask("sell", dec!(100), dec!(101), dec!(98), spy);
        for (case, ask, [closes, lows, highs], counted) in [
            (
                // No close reaches +2%; the first bar's high does.
                "a take touched between closes",
                &buy,
                [
                    [0.0, 0.005, 0.01],
                    [0.0, -0.002, 0.004],
                    [0.0, 0.021, 0.012],
                ],
                (1, 0, 0),
            ),
            (
                // A sell: the bar's high +1.1% passes the stop, its low -2.1% the take.
                "one bar touching both",
                &sell,
                [[0.0, 0.0, -0.01], [0.0, -0.021, -0.012], [0.0, 0.011, 0.0]],
                (0, 1, 0),
            ),
        ] {
            let terms = shares(ask, closes, lows, highs);
            assert_eq!(
                (terms.took.n, terms.stopped.n, terms.between.n),
                counted,
                "{case}"
            );
            assert_eq!(
                (terms.took.usd, terms.stopped.usd),
                (dec!(200.00), dec!(-100.00)),
                "{case}"
            );
        }
    }

    #[test]
    fn a_micro_and_shares_at_one_risk_rank_by_costs() {
        let ask = ask(
            "sell",
            dec!(20000),
            dec!(20020),
            dec!(19970),
            serde_json::json!([
                item("future:MNQZ26", 2, dec!(20000)),
                item("equity:QQQ", 160, dec!(500))
            ]),
        );
        let sessions = on_closes(vec![
            vec![0.0, -0.0004],
            vec![0.0, 0.0002, -0.0016],
            vec![0.0, 0.0011],
        ]);
        let micro = "future:MNQZ26".parse::<Subject>().unwrap();
        let qqq = "equity:QQQ".parse::<Subject>().unwrap();
        let priced = [
            Priced::Item {
                label: item_label(&micro, dec!(2), Side::Sell, true),
                units_per_point: Some(dec!(2)),
                cost: costed(dec!(2.00)),
            },
            Priced::Item {
                label: item_label(&qqq, dec!(160), Side::Sell, false),
                units_per_point: Some(Decimal::ONE),
                cost: costed(dec!(0.32)),
            },
        ];
        let rows = compare(&ask, &sessions, &priced);
        assert_eq!(rows[0].label, "MNQZ26 · 2 micros");
        assert_eq!(rows[1].label, "QQQ · short 160 shares");
        assert_eq!(rows[0].at_risk, Some(dec!(80.00)));
        assert_eq!(rows[0].at_risk, rows[1].at_risk);
        assert_eq!(rows[0].reward, rows[1].reward);
        assert!(rows[1].ev_per_usd > rows[0].ev_per_usd, "{rows:?}");
    }

    #[test]
    fn a_put_spread_settles_at_intrinsic() {
        let today = jiff::civil::date(2026, 12, 11);
        let legs = serde_json::json!([
            {"instrument": "option:QQQ261211P00500000", "side": "Buy", "ratio": 1},
            {"instrument": "option:QQQ261211P00495000", "side": "Sell", "ratio": 1},
        ]);
        let ask = ask(
            "sell",
            dec!(500),
            dec!(503),
            dec!(495),
            serde_json::json!([{"kind": "spread", "symbol": "equity:QQQ", "price": 500, "qty": 2, "legs": legs}]),
        );
        let IdeaCandidate::Spread { legs, .. } = &ask.candidates[0] else {
            unreachable!()
        };
        let label = spread_label("QQQ", legs, dec!(2), today);
        assert_eq!(label, "QQQ 0DTE put spread ×2");
        assert_eq!(
            spread_label("QQQ", legs, dec!(2), jiff::civil::date(2026, 12, 10)),
            "QQQ Dec 11 put spread ×2"
        );
        // Ends at 497 (3 in the money), 490 (the full 5), 510 (worthless), paying 1.50 × 100 × 2.
        let sessions = on_closes(vec![
            vec![0.0, -0.006],
            vec![0.0, 0.01, -0.02],
            vec![0.0, 0.02],
        ]);
        let priced = [Priced::Spread {
            label,
            multiplier: dec!(100),
            ask: Ok(dec!(1.50)),
            cost: costed(dec!(2.00)),
        }];
        let row = &compare(&ask, &sessions, &priced)[0];
        assert_eq!(
            (row.at_risk, row.reward, row.pays),
            (Some(dec!(300.00)), Some(dec!(700.00)), IdeaPays::Spread)
        );
        let terms = row.terms.as_ref().unwrap();
        assert_eq!((terms.took.n, terms.stopped.n), (1, 1));
        assert_eq!(
            (terms.between.n, terms.between.avg),
            (1, Some(dec!(300.00)))
        );
        // (700 − 300 + 300) ÷ 3 − 2 = 231.33; ÷ 300 = 0.77.
        assert_eq!(
            (terms.net, row.ev_per_usd),
            (Some(dec!(231.33)), Some(dec!(0.77)))
        );
    }

    /// An event contract no provider quotes has no cost, nor any figure.
    #[test]
    fn a_row_has_an_ev_only_where_its_routes_cost_is_known_and_else_says_why() {
        let future = ask(
            "sell",
            dec!(21470),
            dec!(21490),
            dec!(21444),
            serde_json::json!([item("future:NQZ26", 1, dec!(21470))]),
        );
        let stock = ask(
            "buy",
            dec!(100),
            dec!(99),
            dec!(102),
            serde_json::json!([item("equity:QQQ", 10, dec!(100))]),
        );
        let nq = |cost: Costed| Priced::Item {
            label: "NQZ26 · 1 future".into(),
            units_per_point: Some(dec!(20)),
            cost,
        };
        let qqq = |cost: Costed| Priced::Item {
            label: "QQQ · 10 shares".into(),
            units_per_point: Some(Decimal::ONE),
            cost,
        };
        let sim = "taji_sim";
        for (case, ask, end, priced, at_risk, (account, costs, why)) in [
            (
                "a refused route",
                &future,
                0.0002,
                nq(Err("no linked account trades future".into())),
                dec!(400.00),
                (None, None, Some("no linked account trades future")),
            ),
            (
                "a sim row costs nothing",
                &stock,
                0.03,
                qqq(Ok((sim.into(), Some(dec!(0.00))))),
                dec!(10.00),
                (Some(sim), Some(dec!(0.00)), None),
            ),
            (
                "an unmeasured fee",
                &stock,
                0.03,
                qqq(Ok((sim.into(), None))),
                dec!(10.00),
                (Some(sim), None, Some("fee not measured on taji_sim")),
            ),
        ] {
            let row = &compare(ask, &on_closes(vec![vec![0.0, end]]), &[priced])[0];
            assert_eq!(
                (row.account.as_deref(), row.costs, row.why.as_deref()),
                (account, costs, why),
                "{case}"
            );
            let net = row.terms.as_ref().unwrap().net;
            assert_eq!(
                (row.ev_per_usd.is_some(), net.is_some()),
                (costs.is_some(), costs.is_some()),
                "{case}: {row:?}"
            );
            assert_eq!(row.at_risk, Some(at_risk), "{case}");
        }

        let event = ask(
            "sell",
            dec!(21470),
            dec!(21490),
            dec!(21444),
            serde_json::json!([{"kind": "event", "label": "Event · NDX under 21,450 at close ×600"}]),
        );
        let row = &compare(&event, &on_closes(vec![vec![0.0, 0.001]]), &[Priced::Event])[0];
        assert_eq!(row.label, "Event · NDX under 21,450 at close ×600");
        assert_eq!((row.symbol.as_ref(), row.pays), (None, IdeaPays::Binary));
        assert!(row.at_risk.is_none() && row.reward.is_none() && row.costs.is_none());
        assert!(row.account.is_none() && row.ev_per_usd.is_none() && row.terms.is_none());
        assert_eq!(
            row.why.as_deref(),
            Some("no linked provider quotes event contracts")
        );
    }

    #[test]
    fn the_ask_refuses_wrong_exits_and_naked_calls() {
        let wrong = ask(
            "buy",
            dec!(100),
            dec!(101),
            dec!(102),
            serde_json::json!([item("equity:QQQ", 1, dec!(100))]),
        );
        assert_eq!(
            check(&wrong).unwrap_err(),
            "a buy's stop is under its entry and its take above"
        );
        let naked = ask(
            "buy",
            dec!(100),
            dec!(99),
            dec!(102),
            serde_json::json!([{"kind": "spread", "symbol": "equity:QQQ", "price": 100, "qty": 1, "legs": [
                {"instrument": "option:QQQ261211C00100000", "side": "Sell", "ratio": 2},
                {"instrument": "option:QQQ261211C00105000", "side": "Buy", "ratio": 1},
            ]}]),
        );
        assert_eq!(
            check(&naked).unwrap_err(),
            "a spread's risk is defined: every short call covered"
        );
        assert_eq!(
            check(&ask(
                "buy",
                dec!(100),
                dec!(99),
                dec!(102),
                serde_json::json!([])
            ))
            .unwrap_err(),
            "candidates are 1 to 8"
        );
    }
}
