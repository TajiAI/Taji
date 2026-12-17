//! The Strategy finder over one chain read: every finder [`Preset`] laid at
//! every strike and width of each expiry ([`presets::lay`]), filtered by the
//! ask, priced off the rows, ranked by expected payoff. A leg with no bid or
//! a crossed quote, or rows that state no multiplier, lay no candidate.
//!
//! Taji's definitions: dollars are per combo (the multiplier times per-share
//! prices); `theo`, `bid`, `ask` per share, signed (a credit negative);
//! `spread_pct` the legs' mean (ask − bid) ÷ mid; `expected_payoff` the mean
//! expiry dollars over the expected range (41 points evenly across it);
//! `win_rate` and `max_loss_90`/`_99` lognormal at the legs' mean IV
//! ([`Payoff::win`], [`Payoff::loss_within`]); a candidate's moneyness its
//! centre strike's (`atm` the strike nearest spot, else in or out of the
//! money as its first option leg's right reads there); symmetric where the
//! gaps between its strikes read the same both ways.

use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};

use crate::chain::ChainRow;
use crate::intent::{Leg, NetPrice, OptionRight, Side};
use crate::option_model;
use crate::presets::{self, PRESETS, Preset};
use crate::spread::{self, Payoff};

/// Candidates priced at most per ask; past it the answer says `capped`.
pub const CAP: usize = 20_000;

/// Where a candidate's centre strike sits: `atm` the strike nearest spot, else
/// `itm` or `otm` as its first option leg's right reads there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Moneyness {
    Otm,
    Atm,
    Itm,
}

/// The finder's inputs past the chain's own words (period, symbol).
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// The expected price range, percent from spot.
    pub range: (f64, f64),
    /// Empty: every finder type.
    pub types: Vec<&'static Preset>,
    /// Each leg's volume inside, either end open.
    pub volume: (Option<u64>, Option<u64>),
    /// Strikes a width, inclusive.
    pub width: (usize, usize),
    /// Empty: every moneyness.
    pub moneyness: Vec<Moneyness>,
    pub symmetric: bool,
    pub spread_pct: (Option<f64>, Option<f64>),
    pub limit: usize,
}

impl Default for Ask {
    /// +5% to +10%, every type, no other filter; a width of 1 to 5
    /// strikes ("Narrow"); 60 rows.
    fn default() -> Self {
        Self {
            range: (5.0, 10.0),
            types: Vec::new(),
            volume: (None, None),
            width: (1, 5),
            moneyness: Vec::new(),
            symmetric: false,
            spread_pct: (None, None),
            limit: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Candidate {
    /// The preset's id, one of the finder's types.
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// The preset's display name.
    pub name: &'static str,
    /// The legs' expiry date, `yyyy-mm-dd`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::jiff_schema::Date"))]
    pub expiry: Date,
    /// Whole days from the session's New York date to `expiry`.
    pub days: i32,
    pub legs: Vec<Leg>,
    /// Each leg as a chip spells it, `790C` (`2×800C` at ratio 2).
    pub formula: Vec<String>,
    /// Dollars per combo at expiry; `null` where unbounded.
    pub max_profit: Option<Decimal>,
    /// Dollars per combo at expiry, as a positive figure; `null` where unbounded.
    pub max_loss: Option<Decimal>,
    /// `max_profit` over `max_loss` to two places; `null` where either is unbounded or the loss is not above zero.
    pub reward_risk: Option<Decimal>,
    /// The underlying prices at which the expiry dollars cross zero.
    pub breakevens: Vec<Decimal>,
    /// The legs' summed theoretical value per share, signed (a credit negative): each row's `theo`, else Taji's model at its IV.
    pub theo: Decimal,
    /// The combo's bid per share, signed (a credit negative).
    pub bid: Decimal,
    /// The combo's ask per share, signed (a credit negative).
    pub ask: Decimal,
    /// The legs' mean (ask - bid) / mid, in percent.
    pub spread_pct: Decimal,
    /// The mean expiry dollars over the asked price range, sampled at 41 evenly spaced points.
    pub expected_payoff: Decimal,
    /// The chance the expiry dollars are above zero, as a fraction, lognormal at the legs' mean IV.
    pub win_rate: Decimal,
    /// The worst expiry dollars across the central 90% of the lognormal at the legs' mean IV, as a positive loss; `0` where none loses.
    pub max_loss_90: Decimal,
    /// The worst expiry dollars across the central 99% of the lognormal at the legs' mean IV, as a positive loss; `0` where none loses.
    pub max_loss_99: Decimal,
    /// The expiry payoff curve as `[underlying, dollars]` points, ascending; straight lines between them are exact.
    pub vertices: Vec<(Decimal, Decimal)>,
    pub moneyness: Moneyness,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Found {
    pub candidates: Vec<Candidate>,
    /// Candidates priced; at [`CAP`], `capped` and the rest unread.
    pub evaluated: usize,
    pub capped: bool,
    pub cap: usize,
}

fn dec(x: f64, dp: u32) -> Decimal {
    Decimal::from_f64(x).map_or(Decimal::ZERO, |d| d.round_dp(dp).normalize())
}

/// `ask` over `rows` (any expiries) at `spot`, `now`, `today` the session's
/// New York date.
#[must_use]
pub fn find(rows: &[ChainRow], spot: Decimal, today: Date, now: Timestamp, ask: &Ask) -> Found {
    let types: Vec<&Preset> = if ask.types.is_empty() {
        PRESETS.iter().filter(|p| p.finder).collect()
    } else {
        ask.types.clone()
    };
    let mut sorted: Vec<&ChainRow> = rows.iter().collect();
    sorted.sort_by(|a, b| (a.expiry, &a.root, a.strike).cmp(&(b.expiry, &b.root, b.strike)));
    let (mut evaluated, mut candidates) = (0, Vec::new());
    'groups: for group in sorted.chunk_by(|a, b| a.expiry == b.expiry && a.root == b.root) {
        let group: Vec<ChainRow> = group.iter().map(|r| (*r).clone()).collect();
        let strikes = presets::strikes(&group);
        let Some(atm) = presets::nearest(&strikes, spot) else {
            continue;
        };
        for preset in &types {
            let spans = preset.legs.iter().any(|l| l.offset != 0);
            let widths = if spans {
                ask.width.0.max(1)..=ask.width.1
            } else {
                1..=1
            };
            for width in widths {
                for centre in 0..strikes.len() {
                    let Some(legs) = presets::lay(preset.legs, &group, &strikes, centre, width)
                    else {
                        continue;
                    };
                    if evaluated == CAP {
                        break 'groups;
                    }
                    evaluated += 1;
                    let moneyness = moneyness(&legs, strikes[centre], centre == atm, spot);
                    if let Some(c) = priced(preset, legs, &group, spot, today, now, ask, moneyness)
                    {
                        candidates.push(c);
                    }
                }
            }
        }
    }
    candidates.sort_by(|a, b| {
        b.expected_payoff
            .cmp(&a.expected_payoff)
            .then_with(|| b.reward_risk.cmp(&a.reward_risk))
            .then_with(|| a.expiry.cmp(&b.expiry))
            .then_with(|| a.kind.cmp(b.kind))
            .then_with(|| a.formula.cmp(&b.formula))
    });
    candidates.truncate(ask.limit);
    Found {
        candidates,
        evaluated,
        capped: evaluated == CAP,
        cap: CAP,
    }
}

fn moneyness(legs: &[Leg], centre: Decimal, atm: bool, spot: Decimal) -> Moneyness {
    if atm {
        return Moneyness::Atm;
    }
    let right = legs
        .first()
        .and_then(|l| match &l.instrument {
            crate::intent::Instrument::Option { right, .. } => Some(*right),
            _ => None,
        })
        .unwrap_or(OptionRight::Call);
    let itm = match right {
        OptionRight::Call => centre < spot,
        OptionRight::Put => centre > spot,
    };
    if itm { Moneyness::Itm } else { Moneyness::Otm }
}

#[allow(clippy::too_many_arguments)]
fn priced(
    preset: &Preset,
    legs: Vec<Leg>,
    group: &[ChainRow],
    spot: Decimal,
    today: Date,
    now: Timestamp,
    ask: &Ask,
    moneyness: Moneyness,
) -> Option<Candidate> {
    if !ask.moneyness.is_empty() && !ask.moneyness.contains(&moneyness) {
        return None;
    }
    let rows: Vec<&ChainRow> = legs
        .iter()
        .map(|l| group.iter().find(|r| r.contract == l.instrument.id()))
        .collect::<Option<_>>()?;
    let mut ks: Vec<Decimal> = rows.iter().map(|r| r.strike).collect();
    ks.sort();
    ks.dedup();
    let gaps: Vec<Decimal> = ks.windows(2).map(|w| w[1] - w[0]).collect();
    if ask.symmetric && !gaps.iter().eq(gaps.iter().rev()) {
        return None;
    }
    let spot_f = spot.to_f64()?;
    let (mut theo, mut bid, mut ask_px, mut mid, mut spreads, mut ivs) =
        (0.0, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, 0.0, 0.0);
    let t_years = option_model::years_to(rows[0].expiry, rows[0].facts.settlement, now)?;
    for (leg, row) in legs.iter().zip(&rows) {
        let (b, a) = (row.bid?, row.ask?);
        if b <= Decimal::ZERO || b > a {
            return None;
        }
        let volume = row.volume.unwrap_or(0);
        if ask.volume.0.is_some_and(|lo| volume < lo) || ask.volume.1.is_some_and(|hi| volume > hi)
        {
            return None;
        }
        let iv = row.iv?.to_f64().filter(|iv| *iv > 0.0)?;
        let m = (b + a) / Decimal::TWO;
        spreads += ((a - b) / m).to_f64()? * 100.0;
        ivs += iv;
        let ratio = Decimal::from(leg.ratio);
        let leg_theo = match row.theo.and_then(|t| t.to_f64()) {
            Some(t) => t,
            None => option_model::value(iv, &option_model::inputs(row, spot_f, t_years)?),
        };
        match leg.side {
            Side::Buy => {
                bid += b * ratio;
                ask_px += a * ratio;
                mid += m * ratio;
                theo += leg_theo * f64::from(leg.ratio);
            }
            Side::Sell => {
                bid -= a * ratio;
                ask_px -= b * ratio;
                mid -= m * ratio;
                theo -= leg_theo * f64::from(leg.ratio);
            }
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let n = legs.len() as f64;
    let spread_pct = spreads / n;
    if ask.spread_pct.0.is_some_and(|lo| spread_pct < lo)
        || ask.spread_pct.1.is_some_and(|hi| spread_pct > hi)
    {
        return None;
    }
    let multiplier = rows[0].facts.multiplier?;
    let net = NetPrice::of_signed(mid.round_dp(4));
    let payoff: Payoff = spread::payoff(&legs, Decimal::ONE, &net, multiplier)?;
    let sigma = ivs / n;
    let (lo, hi) = (
        spot_f * (1.0 + ask.range.0 / 100.0),
        spot_f * (1.0 + ask.range.1 / 100.0),
    );
    let expected = (0..=40)
        .map(|k| payoff.at(lo + (hi - lo) * f64::from(k) / 40.0))
        .sum::<f64>()
        / 41.0;
    Some(Candidate {
        kind: preset.id,
        name: preset.name,
        expiry: rows[0].expiry,
        days: today.until(rows[0].expiry).map_or(0, |s| s.get_days()),
        formula: legs
            .iter()
            .zip(&rows)
            .map(|(leg, row)| {
                let right = if row.right == OptionRight::Call {
                    "C"
                } else {
                    "P"
                };
                let ratio = if leg.ratio > 1 {
                    format!("{}×", leg.ratio)
                } else {
                    String::new()
                };
                format!("{ratio}{}{right}", row.strike.normalize())
            })
            .collect(),
        legs,
        reward_risk: match (payoff.max_gain, payoff.max_loss) {
            (Some(g), Some(l)) if l > Decimal::ZERO => Some((g / l).round_dp(2)),
            _ => None,
        },
        max_profit: payoff.max_gain,
        max_loss: payoff.max_loss,
        breakevens: payoff.breakevens.clone(),
        theo: dec(theo, 4),
        bid,
        ask: ask_px,
        spread_pct: dec(spread_pct, 2),
        expected_payoff: dec(expected, 2),
        win_rate: dec(payoff.win(spot_f, sigma, t_years), 4),
        max_loss_90: dec(payoff.loss_within(0.90, spot_f, sigma, t_years), 2),
        max_loss_99: dec(payoff.loss_within(0.99, spot_f, sigma, t_years), 2),
        vertices: payoff.vertices,
        moneyness,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30 days before the 2026-10-16 close.
    fn now() -> Timestamp {
        "2026-09-16T20:00:00Z".parse().unwrap()
    }

    /// Calls and puts at 90..=110 by 5, quoted off the model at 20% around
    /// a 100 spot, a cent either side of theo.
    fn chain() -> Vec<ChainRow> {
        let t = option_model::years_to(jiff::civil::date(2026, 10, 16), None, now()).unwrap();
        (90..=110)
            .step_by(5)
            .flat_map(|k| {
                ["C", "P"].map(|r| {
                    let mut row =
                        ChainRow::listing("SPY", &format!("SPY261016{r}{:08}", k * 1000)).unwrap();
                    let theo =
                        option_model::value(0.2, &option_model::inputs(&row, 100.0, t).unwrap());
                    let theo = Decimal::from_f64(theo).unwrap().round_dp(2);
                    row.bid = Some((theo - Decimal::new(1, 2)).max(Decimal::ZERO));
                    row.ask = Some(theo + Decimal::new(1, 2));
                    row.iv = Some(Decimal::new(20, 2));
                    row.volume = Some(u64::try_from(k).unwrap() * 10);
                    row.facts.multiplier = Some(Decimal::ONE_HUNDRED);
                    row
                })
            })
            .collect()
    }

    /// A bull call spread at one width over the five strikes: the four that
    /// fit, every figure off its payoff, the ranking by expected payoff and
    /// the same on a second run.
    #[test]
    fn bull_call_spreads_rank_by_expected_payoff_and_stay_ranked() {
        let ask = Ask {
            types: vec![presets::by_id("bull_call_spread").unwrap()],
            width: (1, 1),
            ..Ask::default()
        };
        let today = jiff::civil::date(2026, 9, 16);
        let found = find(&chain(), Decimal::from(100), today, now(), &ask);
        assert_eq!(
            (found.evaluated, found.candidates.len(), found.capped),
            (4, 4, false)
        );
        let first = &found.candidates[0];
        assert_eq!(first.days, 30);
        assert!(first.max_loss.unwrap() > Decimal::ZERO);
        assert_eq!(
            first.max_profit.unwrap() + first.max_loss.unwrap(),
            Decimal::from(500)
        );
        assert!(
            found
                .candidates
                .windows(2)
                .all(|w| w[0].expected_payoff >= w[1].expected_payoff)
        );
        // Over 105..110 the 100/105 pays its whole width less a 1.6 debit.
        assert_eq!(first.formula, ["100C", "105C"]);
        assert!(first.win_rate > Decimal::ZERO && first.win_rate < Decimal::ONE);
        assert!(first.max_loss_99 >= first.max_loss_90);
        let again = find(&chain(), Decimal::from(100), today, now(), &ask);
        assert_eq!(again.candidates, found.candidates);
    }

    /// A short leg with no bid would be credited half its ask, and a crossed
    /// quote's mid is no price: neither leg is laid.
    #[test]
    fn a_leg_with_no_bid_or_a_crossed_quote_is_refused() {
        let mut rows = chain();
        for row in &mut rows {
            if row.contract == "SPY261016C00110000" {
                row.bid = Some(Decimal::ZERO);
            }
            if row.contract == "SPY261016C00090000" {
                row.bid = Some(row.ask.unwrap() + Decimal::new(5, 2));
            }
        }
        let ask = Ask {
            types: vec![presets::by_id("short_call").unwrap()],
            ..Ask::default()
        };
        let today = jiff::civil::date(2026, 9, 16);
        let mut formulas: Vec<_> = find(&rows, Decimal::from(100), today, now(), &ask)
            .candidates
            .into_iter()
            .map(|c| c.formula[0].clone())
            .collect();
        formulas.sort();
        assert_eq!(formulas, ["100C", "105C", "95C"]);
    }

    /// The payoff route answers 409 without a multiplier; the finder does not
    /// rank at a guessed 100.
    #[test]
    fn an_unstated_multiplier_is_refused() {
        let mut rows = chain();
        for row in &mut rows {
            row.facts.multiplier = None;
        }
        let today = jiff::civil::date(2026, 9, 16);
        let found = find(&rows, Decimal::from(100), today, now(), &Ask::default());
        assert!(found.evaluated > 0);
        assert!(found.candidates.is_empty());
    }

    #[test]
    fn filters_drop_what_they_name() {
        let today = jiff::civil::date(2026, 9, 16);
        let spot = Decimal::from(100);
        let types = vec![presets::by_id("long_call").unwrap()];
        let atm = Ask {
            types: types.clone(),
            moneyness: vec![Moneyness::Atm],
            ..Ask::default()
        };
        let found = find(&chain(), spot, today, now(), &atm);
        assert_eq!(found.candidates.len(), 1);
        assert_eq!(found.candidates[0].formula, ["100C"]);
        let busy = Ask {
            types,
            volume: (Some(1_000), None),
            ..Ask::default()
        };
        let formulas: Vec<_> = find(&chain(), spot, today, now(), &busy)
            .candidates
            .into_iter()
            .map(|c| c.formula[0].clone())
            .collect();
        assert_eq!(formulas.len(), 3);
        assert!(
            formulas
                .iter()
                .all(|f| ["100C", "105C", "110C"].contains(&f.as_str()))
        );
        let lizards = Ask {
            types: vec![presets::by_id("jade_lizard").unwrap()],
            symmetric: true,
            width: (1, 1),
            ..Ask::default()
        };
        assert!(
            find(&chain(), spot, today, now(), &lizards)
                .candidates
                .is_empty()
        );
    }
}
