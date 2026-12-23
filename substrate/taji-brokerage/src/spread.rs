//! A leg set's net market, its payoff at expiry and, off Taji's option model,
//! its value before then. **Negative is a credit**, the sign every venue's
//! own spread quote uses.

use jiff::Timestamp;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};

use crate::chain::ChainRow;
use crate::facts::Facts;
use crate::intent::{Instrument, Leg, NetPrice, OptionRight, Side};
use crate::option_model::{self, Inputs};

/// A leg set's net market, per combo: each buy leg adds its bid and ask, each sell leg takes its ask from the bid and its bid from the ask. Negative is a credit.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetQuote {
    /// The net the legs can be sold at.
    pub bid: Decimal,
    /// The net the legs can be bought at.
    pub ask: Decimal,
    /// Halfway between `bid` and `ask`.
    pub mid: Decimal,
    /// The oldest of the legs' quote times; `null` where a leg's quote carries none (Yahoo's).
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::jiff_schema::Timestamp>")
    )]
    pub ts: Option<Timestamp>,
}

impl NetQuote {
    /// The net market `bid`/`ask` at `ts`, `mid` between them; none carries a
    /// trailing zero.
    #[must_use]
    pub fn new(bid: Decimal, ask: Decimal, ts: Option<Timestamp>) -> Self {
        Self {
            bid: bid.normalize(),
            ask: ask.normalize(),
            mid: ((bid + ask) / Decimal::TWO).normalize(),
            ts,
        }
    }
}

/// One leg as `order_place_option`'s `kind.Spread.legs` takes it (less
/// `effect`), with its quoted row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetLeg {
    pub instrument: Instrument,
    pub side: Side,
    /// How many of this leg one spread holds, the item's `buy:<ratio>:`.
    pub ratio: u32,
    pub row: ChainRow,
}

/// A legs read's net, typed inside the hub and answered on
/// [`crate::read::legs_batch`]: the net, each leg with its row, who quoted
/// them, `spot` the price the rows were modelled at, the underlying's live last
/// trade or what [`crate::option_model::complete_all`] answers (`None` with
/// none), and `feed` which of the provider's feeds quoted them (`None` with one).
#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    pub net: NetQuote,
    pub legs: Vec<NetLeg>,
    pub provider: crate::ProviderId,
    pub spot: Option<Decimal>,
    pub feed: Option<String>,
}

impl Net {
    /// Each leg's figures off its quoted row verbatim, and their net: Taji's
    /// one arithmetic on them.
    #[must_use]
    pub fn greeks(&self) -> crate::preview::Greeks {
        let sum = |figure: fn(&ChainRow) -> Option<Decimal>| {
            self.legs.iter().try_fold(Decimal::ZERO, |net, leg| {
                let sign = match leg.side {
                    Side::Buy => Decimal::ONE,
                    Side::Sell => Decimal::NEGATIVE_ONE,
                };
                Some(net + sign * Decimal::from(leg.ratio) * figure(&leg.row)?)
            })
        };
        crate::preview::Greeks {
            provider: self.provider.wire().to_string(),
            legs: self
                .legs
                .iter()
                .map(|leg| crate::preview::LegGreeks {
                    contract: leg.row.contract.clone(),
                    iv: leg.row.iv,
                    delta: leg.row.delta,
                    gamma: leg.row.gamma,
                    theta: leg.row.theta,
                    vega: leg.row.vega,
                    rho: leg.row.rho,
                    theo: leg.row.theo,
                    std_dev: leg.row.std_dev,
                    probability: leg.row.probability.clone(),
                    computed: leg.row.computed.clone(),
                })
                .collect(),
            net: crate::preview::NetGreeks {
                delta: sum(|r| r.delta),
                gamma: sum(|r| r.gamma),
                theta: sum(|r| r.theta),
                vega: sum(|r| r.vega),
                rho: sum(|r| r.rho),
            },
        }
    }
}

/// One combo's net off each leg's row ([`net_by`]). `None` when a leg's row,
/// its bid or its ask is missing.
#[must_use]
pub fn net(legs: &[Leg], rows: &[ChainRow]) -> Option<NetQuote> {
    net_by(legs, |instrument| {
        let id = instrument.id();
        let row = rows.iter().find(|row| row.contract == id)?;
        Some((row.bid?, row.ask?, row.ts))
    })
}

/// One combo's net off each leg's `(bid, ask, ts)` as `quote` answers it: a
/// buy pays the ask on the ask side and takes the bid on the bid side, a sell
/// the reverse, each times its ratio. Bid, ask and mid carry no trailing
/// zero. `ts` is the oldest leg's, none where a leg has none. `None` when a leg
/// has no quote.
#[must_use]
pub fn net_by(
    legs: &[Leg],
    quote: impl Fn(&Instrument) -> Option<(Decimal, Decimal, Option<Timestamp>)>,
) -> Option<NetQuote> {
    let (mut bid, mut ask) = (Decimal::ZERO, Decimal::ZERO);
    let mut ts = Some(Timestamp::MAX);
    for leg in legs {
        let (leg_bid, leg_ask, at) = quote(&leg.instrument)?;
        let ratio = Decimal::from(leg.ratio);
        match leg.side {
            Side::Buy => {
                bid += leg_bid * ratio;
                ask += leg_ask * ratio;
            }
            Side::Sell => {
                bid -= leg_ask * ratio;
                ask -= leg_bid * ratio;
            }
        }
        ts = ts.min(at);
    }
    (!legs.is_empty()).then(|| NetQuote::new(bid, ask, ts))
}

/// One combo's theoretical net: each leg's `theo` signed and times its ratio,
/// a sold leg negative, to the cent (a half away from zero) so it posts as a
/// net. `None` when a leg has no row or no `theo`.
#[must_use]
pub fn net_theo(legs: &[Leg], rows: &[ChainRow]) -> Option<Decimal> {
    let sum = legs.iter().try_fold(Decimal::ZERO, |sum, leg| {
        let id = leg.instrument.id();
        let theo = rows.iter().find(|row| row.contract == id)?.theo?;
        let ratio = Decimal::from(leg.ratio);
        Some(match leg.side {
            Side::Buy => sum + theo * ratio,
            Side::Sell => sum - theo * ratio,
        })
    })?;
    Some(sum.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero))
}

/// A spread's dollars at expiry for its qty: `None` on a side where it is
/// unbounded. `max_loss` is the loss as a positive figure. `vertices` is the
/// curve as `[underlying, dollars]`, ascending: each strike, plus one point a
/// width (the strikes' span, a tenth of the strike for one) past each end,
/// the low one at no less than zero; straight lines between them are exact.
/// The rest is the option model's, empty and `null` where it has not run.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Payoff {
    /// The best expiry result in dollars; `null` where unbounded.
    pub max_gain: Option<Decimal>,
    /// The worst expiry result in dollars, as a positive figure; `null` where unbounded.
    pub max_loss: Option<Decimal>,
    /// The cash a venue sets aside to open it, as a broker's options
    /// collateral states it: a lone short put its strike's shares; a credit
    /// (or even) structure with a bounded loss that loss, a defined-risk
    /// spread's width less its credit. `None` where it is a debit, its loss is
    /// unbounded (a naked call), or it is otherwise the venue's margin call.
    #[serde(default)]
    pub collateral: Option<Decimal>,
    /// The net in dollars for its qty: a credit received positive, a debit
    /// paid negative.
    #[serde(default)]
    pub premium: Decimal,
    /// The underlying prices, ascending, at which the expiry dollars cross zero.
    pub breakevens: Vec<Decimal>,
    /// The expiry curve as `[underlying, dollars]`, ascending by underlying.
    pub vertices: Vec<(Decimal, Decimal)>,
    /// `[underlying, dollars]` now, sampled across the vertices' span.
    #[serde(default)]
    pub current: Vec<(Decimal, Decimal)>,
    #[serde(default)]
    pub what_ifs: Vec<WhatIfCurve>,
    /// `[underlying, P(finishing below it)]` at expiry, at `current`'s points.
    #[serde(default)]
    pub probability: Vec<(Decimal, Decimal)>,
    /// `[underlying, P(finishing above it)]`, one less `probability`'s at its points.
    #[serde(default)]
    pub probability_above: Vec<(Decimal, Decimal)>,
    /// P(the expiry dollars are above zero).
    #[serde(default)]
    pub win_rate: Option<Decimal>,
    /// `[underlying, the position's greek]` at `current`'s points, for the
    /// greek asked; empty where none was asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub greek: Vec<(Decimal, Decimal)>,
    /// The position's greeks at spot; absent where the model has not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greeks: Option<Greeks>,
}

/// A greek a position curve can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Greek {
    Delta,
    Gamma,
    Theta,
    Vega,
    Rho,
}

impl Greek {
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "delta" => Self::Delta,
            "gamma" => Self::Gamma,
            "theta" => Self::Theta,
            "vega" => Self::Vega,
            "rho" => Self::Rho,
            _ => return None,
        })
    }

    fn of(self, f: &option_model::Figures) -> f64 {
        match self {
            Self::Delta => f.delta,
            Self::Gamma => f.gamma,
            Self::Theta => f.theta,
            Self::Vega => f.vega,
            Self::Rho => f.rho,
        }
    }
}

/// A position's greeks: each leg's per share (`option_model::Figures`'
/// units), signed by side, times its ratio, the qty and the multiplier.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Greeks {
    /// Dollars the position gains per 1.00 the underlying rises.
    pub delta: Decimal,
    /// The change in `delta` per 1.00 the underlying rises.
    pub gamma: Decimal,
    /// Dollars the position gains per calendar day.
    pub theta: Decimal,
    /// Dollars the position gains per point (0.01) of implied volatility.
    pub vega: Decimal,
    /// Dollars the position gains per point (0.01) of the risk-free rate.
    pub rho: Decimal,
}

/// The legs valued `days` from now at each leg's IV plus `iv_shift_pct`
/// points (`10` is 0.25 → 0.35), floored at zero.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WhatIf {
    pub days: f64,
    pub iv_shift_pct: f64,
}

/// The three base what-ifs: Time +5d, IV +10%, IV −10%.
pub const WHAT_IFS: [WhatIf; 3] = [
    WhatIf {
        days: 5.0,
        iv_shift_pct: 0.0,
    },
    WhatIf {
        days: 0.0,
        iv_shift_pct: 10.0,
    },
    WhatIf {
        days: 0.0,
        iv_shift_pct: -10.0,
    },
];

/// One what-if's curve, at `current`'s points.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WhatIfCurve {
    /// Days from now the legs are valued at.
    pub days: f64,
    /// Points added to each leg's IV (`10` is 0.25 to 0.35), floored at zero; negative lowers it.
    pub iv_shift_pct: Decimal,
    /// `[underlying, dollars]` at the payoff's `current` points.
    pub curve: Vec<(Decimal, Decimal)>,
}

/// Points a modelled curve samples between the vertices' ends, beside each
/// vertex.
const SAMPLES: usize = 100;

fn dec(x: f64, dp: u32) -> Decimal {
    Decimal::from_f64(x).map_or(Decimal::ZERO, |d| d.round_dp(dp).normalize())
}

/// One option leg as the model prices it.
struct Modelled {
    inputs: Inputs,
    signed: f64,
    iv: f64,
}

/// Each option leg as the model prices it at `spot`, `None` where one has no
/// row, model, IV or time left.
fn modelled(legs: &[Leg], rows: &[ChainRow], spot: f64, now: Timestamp) -> Option<Vec<Modelled>> {
    legs.iter()
        .map(|leg| {
            let Instrument::Option { .. } = &leg.instrument else {
                return None;
            };
            let row = rows.iter().find(|r| r.contract == leg.instrument.id())?;
            let sign = if leg.side == Side::Buy { 1.0 } else { -1.0 };
            let t_years = option_model::years_to(row.expiry, row.facts.settlement, now)?;
            Some(Modelled {
                inputs: option_model::inputs(row, spot, t_years)?,
                signed: sign * f64::from(leg.ratio),
                iv: row.iv?.to_f64().filter(|iv| *iv > 0.0)?,
            })
        })
        .collect()
}

impl Payoff {
    /// Fills `current`, `what_ifs`, `probability`, `probability_above` and `win_rate` off Taji's
    /// model ([`option_model`]): each leg at its row's IV, to its expiry
    /// ([`option_model::years_to`]), the underlying at `spot`; the
    /// probabilities lognormal at the legs' mean IV. Each curve is `[underlying,
    /// dollars]` for the qty, the net paid taken off, as `vertices`. Leaves
    /// them as they are where a leg has no row, IV or time left.
    #[allow(clippy::too_many_arguments)]
    pub fn model(
        &mut self,
        legs: &[Leg],
        qty: Decimal,
        net: &NetPrice,
        multiplier: Decimal,
        rows: &[ChainRow],
        spot: Decimal,
        now: Timestamp,
        what_ifs: &[WhatIf],
    ) {
        let (Some(spot), Some(scale), Some(paid)) = (
            spot.to_f64().filter(|s| *s > 0.0),
            (qty * multiplier).to_f64(),
            net.signed().to_f64(),
        ) else {
            return;
        };
        let Some(modelled) = modelled(legs, rows, spot, now) else {
            return;
        };
        let (Some(lo), Some(hi)) = (
            self.vertices.first().and_then(|v| v.0.to_f64()),
            self.vertices.last().and_then(|v| v.0.to_f64()),
        ) else {
            return;
        };
        #[allow(clippy::cast_precision_loss)]
        let mut xs: Vec<f64> = (0..=SAMPLES)
            .map(|k| lo + (hi - lo) * k as f64 / SAMPLES as f64)
            .chain(self.vertices.iter().filter_map(|v| v.0.to_f64()))
            .collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let dollars = |at: f64, days: f64, shift: f64| {
            let held: f64 = modelled
                .iter()
                .map(|m| {
                    let i = Inputs {
                        spot: at,
                        t_years: m.inputs.t_years - days / 365.25,
                        ..m.inputs
                    };
                    m.signed * option_model::value((m.iv + shift / 100.0).max(0.0), &i)
                })
                .sum();
            (held - paid) * scale
        };
        let curve = |days: f64, shift: f64| -> Vec<(Decimal, Decimal)> {
            xs.iter()
                .map(|x| (dec(*x, 4), dec(dollars(*x, days, shift), 2)))
                .collect()
        };
        self.current = curve(0.0, 0.0);
        self.what_ifs = what_ifs
            .iter()
            .map(|w| WhatIfCurve {
                days: w.days,
                iv_shift_pct: dec(w.iv_shift_pct, 4),
                curve: curve(w.days, w.iv_shift_pct),
            })
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let sigma = modelled.iter().map(|m| m.iv).sum::<f64>() / modelled.len() as f64;
        let t = (modelled.iter())
            .map(|m| m.inputs.t_years)
            .fold(f64::MAX, f64::min);
        let below = |x: f64| option_model::below(x, spot, sigma, t);
        self.probability = xs.iter().map(|x| (dec(*x, 4), dec(below(*x), 4))).collect();
        self.probability_above = (self.probability.iter())
            .map(|(x, below)| (*x, Decimal::ONE - below))
            .collect();
        self.win_rate = Some(dec(self.win(spot, sigma, t), 4));
    }

    /// Fills `greeks` at `spot` and, with `greek`, the `greek` curve at
    /// `current`'s points: each leg's figure off Taji's model at its row's IV
    /// as [`Payoff::model`] prices it, signed by side, times its ratio, `qty`
    /// and `multiplier`. Leaves them as they are where [`Payoff::model`]
    /// would.
    #[allow(clippy::too_many_arguments)]
    pub fn greeks(
        &mut self,
        legs: &[Leg],
        qty: Decimal,
        multiplier: Decimal,
        rows: &[ChainRow],
        spot: Decimal,
        now: Timestamp,
        greek: Option<Greek>,
    ) {
        let Some(spot) = spot.to_f64().filter(|s| *s > 0.0) else {
            return;
        };
        let (Some(modelled), Some(scale)) =
            (modelled(legs, rows, spot, now), (qty * multiplier).to_f64())
        else {
            return;
        };
        let sum = |at: f64, of: &dyn Fn(&option_model::Figures) -> f64| -> f64 {
            modelled
                .iter()
                .map(|m| {
                    let i = Inputs {
                        spot: at,
                        ..m.inputs
                    };
                    m.signed * of(&option_model::figures(m.iv, &i, None))
                })
                .sum::<f64>()
                * scale
        };
        let all = |g: Greek| dec(sum(spot, &|f| g.of(f)), 4);
        self.greeks = Some(Greeks {
            delta: all(Greek::Delta),
            gamma: all(Greek::Gamma),
            theta: all(Greek::Theta),
            vega: all(Greek::Vega),
            rho: all(Greek::Rho),
        });
        if let Some(g) = greek {
            self.greek = self
                .current
                .iter()
                .filter_map(|(x, _)| {
                    let at = x.to_f64()?;
                    Some((*x, dec(sum(at, &|f| g.of(f)), 4)))
                })
                .collect();
        }
    }

    /// The expiry dollars at `x` off `vertices`: straight between two, the
    /// last segment's slope past the high end; `0` with fewer than two.
    #[must_use]
    pub fn at(&self, x: f64) -> f64 {
        let v: Vec<(f64, f64)> = self
            .vertices
            .iter()
            .filter_map(|(a, b)| Some((a.to_f64()?, b.to_f64()?)))
            .collect();
        if v.len() < 2 {
            return 0.0;
        }
        let k = match v.iter().position(|p| x <= p.0) {
            Some(0) => 1,
            Some(k) => k,
            None => v.len() - 1,
        };
        let ((x0, y0), (x1, y1)) = (v[k - 1], v[k]);
        y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    }

    /// P(the expiry dollars are above zero), lognormal from `spot` at σ over
    /// `t_years`: the mass of each run between breakevens whose middle pays.
    #[must_use]
    pub fn win(&self, spot: f64, sigma: f64, t_years: f64) -> f64 {
        let below = |x: f64| option_model::below(x, spot, sigma, t_years);
        let mut edges = vec![0.0];
        let mut cuts: Vec<f64> = self.breakevens.iter().filter_map(|b| b.to_f64()).collect();
        cuts.sort_by(f64::total_cmp);
        edges.extend(cuts);
        let mut win = 0.0;
        for (k, from) in edges.iter().enumerate() {
            let to = edges.get(k + 1).copied();
            let probe = match (k, to) {
                (_, Some(to)) => (from + to) / 2.0,
                (0, None) => spot,
                (_, None) => from * 1.5 + 1.0,
            };
            if self.at(probe) > 0.0 {
                win += to.map_or(1.0, below) - below(*from);
            }
        }
        win
    }

    /// The worst expiry dollars across the central `mass` of the lognormal
    /// from `spot` at σ over `t_years`, as a positive loss (`0` where none
    /// loses): Taji's "max loss at 90%" with `mass` 0.90.
    #[must_use]
    pub fn loss_within(&self, mass: f64, spot: f64, sigma: f64, t_years: f64) -> f64 {
        let tail = (1.0 - mass) / 2.0;
        let lo = option_model::quantile(tail, spot, sigma, t_years);
        let hi = option_model::quantile(1.0 - tail, spot, sigma, t_years);
        let worst = self
            .vertices
            .iter()
            .filter_map(|v| v.0.to_f64())
            .filter(|x| (lo..=hi).contains(x))
            .chain([lo, hi])
            .map(|x| self.at(x))
            .fold(f64::MAX, f64::min);
        (-worst).max(0.0)
    }
}

/// `qty` combos of `legs` bought at `net`, held to their one expiry: the
/// payoff is piecewise linear in the underlying with its kinks at the strikes,
/// so it is read off the strikes and the slope past the last. `None` when a
/// leg is no option, or the legs differ in expiry or in settlement: an SPX leg
/// is gone at that day's open, its SPXW hedge at the close.
#[must_use]
pub fn payoff(legs: &[Leg], qty: Decimal, net: &NetPrice, multiplier: Decimal) -> Option<Payoff> {
    let mut options = Vec::with_capacity(legs.len());
    for leg in legs {
        let Instrument::Option {
            expiry,
            strike,
            right,
            ..
        } = &leg.instrument
        else {
            return None;
        };
        let signed = Decimal::from(leg.ratio)
            * match leg.side {
                Side::Buy => Decimal::ONE,
                Side::Sell => Decimal::NEGATIVE_ONE,
            };
        options.push((*expiry, *strike, *right, signed));
    }
    let first = options.first()?.0;
    let settles = |leg: &Leg| Facts::table(&leg.instrument).settlement;
    if options.iter().any(|o| o.0 != first)
        || legs.iter().any(|leg| settles(leg) != settles(&legs[0]))
    {
        return None;
    }
    let scale = qty * multiplier;
    let value = |spot: Decimal| {
        let held: Decimal = options
            .iter()
            .map(|(_, strike, right, signed)| {
                let intrinsic = match right {
                    OptionRight::Call => spot - strike,
                    OptionRight::Put => strike - spot,
                };
                intrinsic.max(Decimal::ZERO) * signed
            })
            .sum();
        (held - net.signed()) * scale
    };
    let mut at: Vec<Decimal> = options.iter().map(|o| o.1).collect();
    at.push(Decimal::ZERO);
    at.sort();
    at.dedup();
    let points: Vec<(Decimal, Decimal)> = at.iter().map(|s| (*s, value(*s))).collect();
    // Past the last strike only the calls move it, a dollar per point each.
    let slope: Decimal = options
        .iter()
        .filter(|o| o.2 == OptionRight::Call)
        .map(|o| o.3)
        .sum::<Decimal>()
        * scale;
    let high = points.iter().map(|p| p.1).max()?;
    let low = points.iter().map(|p| p.1).min()?;
    let mut breakevens = Vec::new();
    for pair in points.windows(2) {
        let ((s0, v0), (s1, v1)) = (pair[0], pair[1]);
        if v1 == Decimal::ZERO {
            breakevens.push(s1);
        } else if (v0 < Decimal::ZERO) != (v1 < Decimal::ZERO) && v0 != Decimal::ZERO {
            breakevens.push(s0 + (s1 - s0) * v0 / (v0 - v1));
        }
    }
    let (last, tail) = *points.last()?;
    if slope != Decimal::ZERO
        && tail != Decimal::ZERO
        && (tail < Decimal::ZERO) == (slope > Decimal::ZERO)
    {
        breakevens.push(last - tail / slope);
    }
    breakevens.iter_mut().for_each(|b| *b = b.normalize());
    breakevens.dedup();
    let (first, last) = (at[1], at[at.len() - 1]);
    let width = match last - first {
        span if span.is_zero() => first / Decimal::TEN,
        span => span,
    };
    let mut ends = at[1..].to_vec();
    ends.insert(0, (first - width).max(Decimal::ZERO));
    ends.push(last + width);
    ends.dedup();
    let max_loss = (slope >= Decimal::ZERO).then(|| (-low).normalize());
    let collateral = match options.as_slice() {
        [(_, strike, OptionRight::Put, signed)] if signed.is_sign_negative() => {
            Some((strike * -signed * scale).normalize())
        }
        _ if net.signed() <= Decimal::ZERO => max_loss,
        _ => None,
    };
    Some(Payoff {
        max_gain: (slope <= Decimal::ZERO).then(|| high.normalize()),
        max_loss,
        collateral,
        premium: (-net.signed() * scale).normalize(),
        breakevens,
        vertices: ends
            .into_iter()
            .map(|s| (s.normalize(), value(s).normalize()))
            .collect(),
        current: Vec::new(),
        what_ifs: Vec::new(),
        probability: Vec::new(),
        probability_above: Vec::new(),
        win_rate: None,
        greek: Vec::new(),
        greeks: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::PositionIntentEffect;
    use crate::option_model::{Model, RISK_FREE};

    fn net_leg(contract: &str, side: Side, ratio: u32, delta: i64, theta: Option<i64>) -> NetLeg {
        let mut row = ChainRow::listing("AAPL", contract).unwrap();
        row.delta = Some(Decimal::new(delta, 2));
        row.theta = theta.map(|t| Decimal::new(t, 2));
        NetLeg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio,
            row,
        }
    }

    /// A 1×2 call ratio: the net delta signs and weighs each leg, and one
    /// leg's missing theta leaves the net's `None` while its own reads through.
    #[test]
    fn a_ratio_spreads_greeks_net_by_sign_and_ratio() {
        let net = Net {
            net: NetQuote {
                bid: Decimal::ZERO,
                ask: Decimal::ZERO,
                mid: Decimal::ZERO,
                ts: None,
            },
            legs: vec![
                net_leg("AAPL251017C00190000", Side::Buy, 1, 62, Some(-8)),
                net_leg("AAPL251017C00195000", Side::Sell, 2, 45, None),
            ],
            provider: crate::ProviderId::register("tradestation").expect("a provider id"),
            spot: None,
            feed: None,
        };
        let greeks = net.greeks();
        assert_eq!(greeks.provider, "tradestation");
        assert_eq!(
            greeks
                .legs
                .iter()
                .map(|l| l.contract.as_str())
                .collect::<Vec<_>>(),
            ["AAPL251017C00190000", "AAPL251017C00195000"]
        );
        assert_eq!(greeks.legs[0].theta, Some(Decimal::new(-8, 2)));
        assert_eq!(greeks.legs[1].theta, None);
        assert_eq!(greeks.net.delta, Some(Decimal::new(-28, 2)));
        assert_eq!(greeks.net.theta, None);
        assert_eq!(greeks.net.gamma, None);
    }

    fn row(contract: &str, bid: i64, ask: i64, at: i64) -> ChainRow {
        let mut row = ChainRow::listing("SPY", contract).unwrap();
        row.bid = Some(Decimal::new(bid, 2));
        row.ask = Some(Decimal::new(ask, 2));
        row.ts = Some(Timestamp::from_second(at).unwrap());
        row
    }

    fn leg(contract: &str, side: Side) -> Leg {
        Leg {
            instrument: Instrument::of_symbol(contract).unwrap(),
            side,
            ratio: 1,
            effect: Some(PositionIntentEffect::Open),
        }
    }

    #[test]
    fn net_theo_signs_a_sold_leg_negative_and_needs_every_theo() {
        let mut rows = [
            row("SPY261016P00500000", 250, 260, 1_000),
            row("SPY261016P00495000", 120, 130, 900),
        ];
        rows[0].theo = Some(Decimal::new(255, 2));
        rows[1].theo = Some(Decimal::new(125, 2));
        let legs = [
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        assert_eq!(net_theo(&legs, &rows), Some(Decimal::new(-130, 2)));
        // To the cent, a half away from zero: a credit rounds as its debit would.
        rows[0].theo = Some(Decimal::new(25549, 4));
        rows[1].theo = Some(Decimal::new(1250, 3));
        assert_eq!(net_theo(&legs, &rows), Some(Decimal::new(-130, 2)));
        rows[0].theo = Some(Decimal::new(25550, 4));
        assert_eq!(net_theo(&legs, &rows), Some(Decimal::new(-131, 2)));
        rows[1].theo = None;
        assert_eq!(net_theo(&legs, &rows), None);
    }

    #[test]
    fn a_put_vertical_sold_is_a_credit() {
        let rows = [
            row("SPY261016P00500000", 250, 260, 1_000),
            row("SPY261016P00495000", 120, 130, 900),
        ];
        let legs = [
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        let net = net(&legs, &rows).unwrap();
        assert_eq!(net.bid, Decimal::new(-140, 2));
        assert_eq!(net.ask, Decimal::new(-120, 2));
        assert_eq!(net.mid, Decimal::new(-130, 2));
        assert_eq!(net.ts.map(Timestamp::as_second), Some(900));
    }

    /// A leg whose vendor dates no quote (Yahoo) nets like any other, the net
    /// undated: the other leg's time is not its age.
    #[test]
    fn a_leg_with_no_quote_time_leaves_the_net_undated() {
        let mut rows = [
            row("SPY261016P00500000", 250, 260, 1_000),
            row("SPY261016P00495000", 120, 130, 900),
        ];
        rows[1].ts = None;
        let legs = [
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        let undated = net(&legs, &rows).expect("both legs are quoted");
        assert_eq!((undated.mid, undated.ts), (Decimal::new(-130, 2), None));
        rows[1].ask = None;
        assert_eq!(net(&legs, &rows), None, "a leg with no ask has no net");
    }

    /// The net carries no scale its value lacks: a -0.60/-0.40 net's mid is
    /// `-0.5`, never `-0.50`.
    #[test]
    fn the_mid_carries_no_trailing_zero() {
        let rows = [
            row("SPY261016P00500000", 170, 180, 1_000),
            row("SPY261016P00495000", 120, 130, 900),
        ];
        let legs = [
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        let net = net(&legs, &rows).unwrap();
        assert_eq!(
            [net.bid, net.ask, net.mid].map(|d| d.to_string()),
            ["-0.6", "-0.4", "-0.5"]
        );
    }

    #[test]
    fn a_missing_leg_is_none() {
        let rows = [row("SPY261016P00500000", 250, 260, 1_000)];
        let legs = [
            leg("SPY261016P00500000", Side::Sell),
            leg("SPY261016P00495000", Side::Buy),
        ];
        assert_eq!(net(&legs, &rows), None);
    }

    fn opt(contract: &str, side: Side) -> Leg {
        leg(contract, side)
    }

    fn cents(n: i64) -> Decimal {
        Decimal::new(n, 2)
    }

    #[test]
    fn a_long_call_loses_its_premium_and_gains_without_bound() {
        let legs = [opt("SPY261016C00100000", Side::Buy)];
        let p = payoff(
            &legs,
            Decimal::ONE,
            &NetPrice::Debit(cents(200)),
            Decimal::from(100),
        )
        .unwrap();
        assert_eq!(p.max_loss, Some(Decimal::from(200)));
        assert_eq!(p.max_gain, None);
        assert_eq!(p.breakevens, vec![Decimal::from(102)]);
        let dollars = |u: i64, pl: i64| (Decimal::from(u), Decimal::from(pl));
        assert_eq!(
            p.vertices,
            vec![dollars(90, -200), dollars(100, -200), dollars(110, 800)]
        );
    }

    #[test]
    fn a_call_vertical_draws_its_kinks_and_a_width_past_each() {
        let legs = [
            opt("AAPL261016C00190000", Side::Buy),
            opt("AAPL261016C00195000", Side::Sell),
        ];
        let p = payoff(
            &legs,
            Decimal::ONE,
            &NetPrice::Debit(cents(200)),
            Decimal::from(100),
        )
        .unwrap();
        let dollars = |u: i64, pl: i64| (Decimal::from(u), Decimal::from(pl));
        assert_eq!(
            p.vertices,
            vec![
                dollars(185, -200),
                dollars(190, -200),
                dollars(195, 300),
                dollars(200, 300)
            ]
        );
    }

    #[test]
    fn a_put_vertical_sold_keeps_its_credit_and_risks_the_width_less_it() {
        let legs = [
            opt("SPY261016P00500000", Side::Sell),
            opt("SPY261016P00495000", Side::Buy),
        ];
        let p = payoff(
            &legs,
            Decimal::TWO,
            &NetPrice::Credit(cents(130)),
            Decimal::from(100),
        )
        .unwrap();
        assert_eq!(p.max_gain, Some(Decimal::from(260)));
        assert_eq!(p.max_loss, Some(Decimal::from(740)));
        assert_eq!(p.breakevens, vec![cents(49870)]);
        assert_eq!(p.collateral, Some(Decimal::from(740)));
        assert_eq!(p.premium, Decimal::from(260));
    }

    /// A broker's options collateral: a cash-covered put holds its strike's
    /// shares, the premium not netted; a debit and a naked call hold none.
    #[test]
    fn collateral_is_a_short_puts_strike_and_a_credit_spreads_loss() {
        let hundred = Decimal::from(100);
        let short_put = payoff(
            &[opt("SPY261016P00500000", Side::Sell)],
            Decimal::TWO,
            &NetPrice::Credit(cents(310)),
            hundred,
        )
        .unwrap();
        assert_eq!(short_put.collateral, Some(Decimal::from(100_000)));
        assert_eq!(short_put.premium, Decimal::from(620));
        let debit = payoff(
            &[
                opt("AAPL261016C00190000", Side::Buy),
                opt("AAPL261016C00195000", Side::Sell),
            ],
            Decimal::ONE,
            &NetPrice::Debit(cents(200)),
            hundred,
        )
        .unwrap();
        assert_eq!(debit.collateral, None);
        assert_eq!(debit.premium, Decimal::from(-200));
        let naked_call = payoff(
            &[opt("SPY261016C00500000", Side::Sell)],
            Decimal::ONE,
            &NetPrice::Credit(cents(250)),
            hundred,
        )
        .unwrap();
        assert_eq!(naked_call.collateral, None);
        assert_eq!(naked_call.premium, Decimal::from(250));
    }

    #[test]
    fn an_iron_condor_has_two_breakevens() {
        let legs = [
            opt("SPY261016P00090000", Side::Buy),
            opt("SPY261016P00095000", Side::Sell),
            opt("SPY261016C00105000", Side::Sell),
            opt("SPY261016C00110000", Side::Buy),
        ];
        let p = payoff(
            &legs,
            Decimal::ONE,
            &NetPrice::Credit(cents(200)),
            Decimal::from(100),
        )
        .unwrap();
        assert_eq!(p.max_gain, Some(Decimal::from(200)));
        assert_eq!(p.max_loss, Some(Decimal::from(300)));
        assert_eq!(p.collateral, Some(Decimal::from(300)));
        assert_eq!(p.breakevens, vec![Decimal::from(93), Decimal::from(107)]);
    }

    #[test]
    fn a_calendar_has_no_payoff_at_one_expiry() {
        let legs = [
            opt("SPY261016C00100000", Side::Sell),
            opt("SPY261120C00100000", Side::Buy),
        ];
        assert_eq!(
            payoff(
                &legs,
                Decimal::ONE,
                &NetPrice::Debit(Decimal::ONE),
                Decimal::from(100)
            ),
            None
        );
    }

    /// Sold SPXW 6000, bought SPX 6050: the hedge ends at the open, so an open
    /// at 6010 and a close at 6200 loses 180 points past the width.
    #[test]
    fn legs_that_settle_apart_on_one_day_have_no_payoff() {
        let of = |bought: &str| {
            let legs = [
                opt("SPXW270219C06000000", Side::Sell),
                opt(bought, Side::Buy),
            ];
            let net = NetPrice::Credit(Decimal::from(20));
            payoff(&legs, Decimal::ONE, &net, Decimal::from(100))
        };
        assert_eq!(of("SPX270219C06050000"), None);
        let alike = of("SPXW270219C06050000").unwrap();
        assert_eq!(alike.max_loss, Some(Decimal::from(3000)));
    }

    fn iv_row(contract: &str, iv: i64) -> ChainRow {
        let mut row = ChainRow::listing("SPY", contract).unwrap();
        row.iv = Some(Decimal::new(iv, 2));
        row
    }

    /// 30 days before the 2026-10-16 16:00 ET close.
    fn month_out() -> Timestamp {
        "2026-09-16T20:00:00Z".parse().unwrap()
    }

    fn modelled(legs: &[Leg], net: NetPrice, rows: &[ChainRow], what_ifs: &[WhatIf]) -> Payoff {
        let mut p = payoff(legs, Decimal::ONE, &net, Decimal::from(100)).unwrap();
        p.model(
            legs,
            Decimal::ONE,
            &net,
            Decimal::from(100),
            rows,
            Decimal::from(100),
            month_out(),
            what_ifs,
        );
        p
    }

    /// The expiry dollars off `vertices`, the straight line between two.
    fn on_vertices(p: &Payoff, x: Decimal) -> Decimal {
        let v = &p.vertices;
        let k = v
            .windows(2)
            .position(|w| w[0].0 <= x && x <= w[1].0)
            .unwrap();
        let ((x0, y0), (x1, y1)) = (v[k], v[k + 1]);
        y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    }

    /// A long call valued with no time left (a what-if of its 30 days) is its
    /// payoff at every point, and today's curve sits above it.
    #[test]
    fn a_long_calls_curve_at_expiry_is_its_payoff() {
        let legs = [opt("SPY261016C00100000", Side::Buy)];
        let rows = [iv_row("SPY261016C00100000", 20)];
        let days = 30.0;
        let p = modelled(
            &legs,
            NetPrice::Debit(cents(250)),
            &rows,
            &[WhatIf {
                days,
                iv_shift_pct: 0.0,
            }],
        );
        let at_expiry = &p.what_ifs[0].curve;
        assert_eq!(at_expiry.len(), p.current.len());
        assert!(at_expiry.len() > SAMPLES);
        for ((x, now), (_, expiry)) in p.current.iter().zip(at_expiry) {
            assert!(
                (*expiry - on_vertices(&p, *x)).abs() <= cents(1),
                "{x}: {expiry}"
            );
            assert!(now >= expiry, "{x}: {now} < {expiry}");
        }
        // At the money: 100 × (Black-Scholes 30d at 20%, 2.46) less the 2.50 paid.
        let atm = p
            .current
            .iter()
            .find(|(x, _)| *x == Decimal::from(100))
            .unwrap();
        assert!(
            (atm.1 - Decimal::from(-4)).abs() < Decimal::ONE,
            "{}",
            atm.1
        );
    }

    /// A what-if of no days and no shift is today's curve.
    #[test]
    fn a_null_what_if_is_current() {
        let legs = [
            opt("SPY261016P00095000", Side::Buy),
            opt("SPY261016P00100000", Side::Sell),
        ];
        let rows = [
            iv_row("SPY261016P00095000", 24),
            iv_row("SPY261016P00100000", 21),
        ];
        let p = modelled(
            &legs,
            NetPrice::Credit(cents(180)),
            &rows,
            &[WhatIf {
                days: 0.0,
                iv_shift_pct: 0.0,
            }],
        );
        assert_eq!(p.what_ifs[0].curve, p.current);
        let shifted = modelled(&legs, NetPrice::Credit(cents(180)), &rows, &WHAT_IFS);
        assert_eq!(shifted.what_ifs.len(), 3);
        assert_ne!(shifted.what_ifs[1].curve, shifted.current);
    }

    /// A bull call spread at one IV wins when the underlying finishes above
    /// its breakeven: N(d2) there, lognormal at that IV.
    #[test]
    fn a_bull_call_spreads_win_rate_is_the_closed_form() {
        let legs = [
            opt("SPY261016C00100000", Side::Buy),
            opt("SPY261016C00105000", Side::Sell),
        ];
        let rows = [
            iv_row("SPY261016C00100000", 25),
            iv_row("SPY261016C00105000", 25),
        ];
        let p = modelled(&legs, NetPrice::Debit(cents(200)), &rows, &[]);
        assert_eq!(p.breakevens, vec![Decimal::from(102)]);
        let t = option_model::years_to(jiff::civil::date(2026, 10, 16), None, month_out()).unwrap();
        let (sigma, be, spot) = (0.25_f64, 102.0_f64, 100.0_f64);
        let d2 = ((spot / be).ln() + (RISK_FREE - sigma * sigma / 2.0) * t) / (sigma * t.sqrt());
        let closed = 0.5 * (1.0 + libm::erf(d2 / std::f64::consts::SQRT_2));
        let win = p.win_rate.unwrap().to_f64().unwrap();
        assert!((win - closed).abs() < 1e-4, "{win} vs {closed}");
        let probability: Vec<f64> = p
            .probability
            .iter()
            .map(|q| q.1.to_f64().unwrap())
            .collect();
        assert!(probability.windows(2).all(|w| w[0] <= w[1]));
        assert!(probability[0] < 0.5 && *probability.last().unwrap() > 0.5);
        // Above is what below leaves, at the same points, the two summing to one.
        assert_eq!(p.probability_above.len(), p.probability.len());
        assert!(
            p.probability
                .iter()
                .zip(&p.probability_above)
                .all(|(below, above)| below.0 == above.0 && below.1 + above.1 == Decimal::ONE)
        );
    }

    /// A 100/105 call vertical for 2.00: across a wide 90% the worst is the
    /// whole debit; across a narrow one around 103 every price pays.
    #[test]
    fn max_loss_within_the_central_mass() {
        let legs = [
            opt("SPY261016C00100000", Side::Buy),
            opt("SPY261016C00105000", Side::Sell),
        ];
        let p = payoff(
            &legs,
            Decimal::ONE,
            &NetPrice::Debit(cents(200)),
            Decimal::from(100),
        )
        .unwrap();
        assert!((p.at(101.0) - (-100.0)).abs() < 1e-9);
        assert!((p.at(120.0) - 300.0).abs() < 1e-9);
        assert!((p.loss_within(0.90, 100.0, 0.3, 0.25) - 200.0).abs() < 1e-9);
        assert!(p.loss_within(0.90, 103.5, 0.01, 0.01).abs() < 1e-9);
        assert!(p.loss_within(0.99, 100.0, 0.3, 0.25) >= p.loss_within(0.90, 100.0, 0.3, 0.25));
    }

    /// A long call's delta curve rises from near none a tenth below the strike
    /// to near the whole multiplier a tenth above, and reads the model's delta at spot; a
    /// spread's greeks at spot are its legs' signed sum for the qty.
    #[test]
    fn a_greek_curve_is_the_positions_greek() {
        let legs = [opt("SPY261016C00100000", Side::Buy)];
        let rows = [iv_row("SPY261016C00100000", 20)];
        let mut p = modelled(&legs, NetPrice::Debit(cents(250)), &rows, &[]);
        p.greeks(
            &legs,
            Decimal::ONE,
            Decimal::from(100),
            &rows,
            Decimal::from(100),
            month_out(),
            Some(Greek::Delta),
        );
        assert_eq!(p.greek.len(), p.current.len());
        let at = |x: f64| {
            p.greek
                .iter()
                .find(|g| (g.0.to_f64().unwrap() - x).abs() < 1e-9)
                .unwrap()
                .1
                .to_f64()
                .unwrap()
        };
        let first = p.greek.first().unwrap().1.to_f64().unwrap();
        let last = p.greek.last().unwrap().1.to_f64().unwrap();
        assert!(first < 5.0 && last > 95.0, "{first} .. {last}");
        assert!(p.greek.windows(2).all(|w| w[0].1 <= w[1].1));
        let t = option_model::years_to(jiff::civil::date(2026, 10, 16), None, month_out()).unwrap();
        let i = Inputs {
            spot: 100.0,
            strike: 100.0,
            t_years: t,
            rate: RISK_FREE,
            right: OptionRight::Call,
            model: Model::BlackScholes,
            american: true,
        };
        let delta = option_model::figures(0.2, &i, None).delta * 100.0;
        assert!((at(100.0) - delta).abs() < 0.01, "{} vs {delta}", at(100.0));
        assert!((p.greeks.unwrap().delta.to_f64().unwrap() - delta).abs() < 0.01);

        let legs = [
            opt("SPY261016C00100000", Side::Buy),
            opt("SPY261016C00105000", Side::Sell),
        ];
        let rows = [
            iv_row("SPY261016C00100000", 20),
            iv_row("SPY261016C00105000", 20),
        ];
        let mut p = modelled(&legs, NetPrice::Debit(cents(200)), &rows, &[]);
        p.greeks(
            &legs,
            Decimal::TWO,
            Decimal::from(100),
            &rows,
            Decimal::from(100),
            month_out(),
            None,
        );
        assert!(p.greek.is_empty());
        let short = Inputs { strike: 105.0, ..i };
        let figures = |k: &Inputs| option_model::figures(0.2, k, None);
        let want =
            |f: fn(&option_model::Figures) -> f64| (f(&figures(&i)) - f(&figures(&short))) * 200.0;
        let g = p.greeks.unwrap();
        for (got, want) in [
            (g.delta, want(|f| f.delta)),
            (g.gamma, want(|f| f.gamma)),
            (g.theta, want(|f| f.theta)),
            (g.vega, want(|f| f.vega)),
            (g.rho, want(|f| f.rho)),
        ] {
            assert!(
                (got.to_f64().unwrap() - want).abs() < 0.01,
                "{got} vs {want}"
            );
        }
        assert_eq!(Greek::parse("gamma"), Some(Greek::Gamma));
        assert_eq!(Greek::parse("vanna"), None);
    }

    /// A leg with no IV leaves the model's fields empty.
    #[test]
    fn a_leg_with_no_iv_is_not_modelled() {
        let legs = [opt("SPY261016C00100000", Side::Buy)];
        let rows = [ChainRow::listing("SPY", "SPY261016C00100000").unwrap()];
        let p = modelled(&legs, NetPrice::Debit(cents(250)), &rows, &WHAT_IFS);
        assert!(p.current.is_empty() && p.what_ifs.is_empty() && p.win_rate.is_none());
    }
}
