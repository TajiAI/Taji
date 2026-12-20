//! Taji's option model, chosen per class ([`inputs`]): Black-76 on the
//! future's price for an option on a future, Black-Scholes-Merton on the
//! underlying's price for any other; no dividends, no early-exercise premium
//! beyond an American option's floor at intrinsic, at [`RISK_FREE`]. A VIX
//! option is not modelled: its model is Black-76 on the VIX future of its
//! expiry, a price no caller holds. [`complete`] fills each figure a vendor
//! left out of a [`ChainRow`] and names it in `computed`; a vendor's figure is
//! never overwritten. Which figures, from which, is [`crate::derived::DERIVED`].

use jiff::Timestamp;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};

use crate::chain::{ChainRow, Probability};
use crate::facts::{Settlement, Style, is_european_root};
use crate::intent::{Instrument, OptionRight};

/// The US Treasury's Daily Par Yield Curve 3-month rate, a US government
/// work: 4.34% on 2026-11-25.
pub const RISK_FREE: f64 = 0.0434;

const SIGMA_LO: f64 = 1e-4;
const SIGMA_HI: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// Black-Scholes-Merton: `spot` is the underlying's price.
    BlackScholes,
    /// Black-76: `spot` is the future's price.
    Black76,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inputs {
    pub spot: f64,
    pub strike: f64,
    pub t_years: f64,
    pub rate: f64,
    pub right: OptionRight,
    pub model: Model,
    /// Exercisable before expiry: [`value`] and `theo` never fall under
    /// intrinsic.
    pub american: bool,
}

/// `row` at `spot`, `t_years` from expiry, at [`RISK_FREE`] under its class's
/// model; American as the vendor states, else an equity option alone.
/// `None` for a VIX option and a strike no `f64` holds.
#[must_use]
pub fn inputs(row: &ChainRow, spot: f64, t_years: f64) -> Option<Inputs> {
    let (model, equity) = match row.instrument() {
        Instrument::FutureOption { .. } => (Model::Black76, false),
        Instrument::Option { root, .. } if root == "VIX" || root == "VIXW" => return None,
        Instrument::Option { root, .. } => (Model::BlackScholes, !is_european_root(&root)),
        _ => return None,
    };
    Some(Inputs {
        spot,
        strike: row.strike.to_f64()?,
        t_years,
        rate: RISK_FREE,
        right: row.right,
        model,
        american: row.facts.style.map_or(equity, |s| s == Style::American),
    })
}

/// Per share, the long holder's. `theo` is [`value`]'s, the greeks the
/// European price's; `theta` per calendar day, `vega` and `rho` per 1.00
/// point; `std_dev` the underlying's one-standard-deviation move to expiry as
/// a fraction of its price; `be_iv` `None` without a mid, `be_short_iv` its complement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figures {
    pub theo: f64,
    pub delta: f64,
    pub gamma: f64,
    pub theta: f64,
    pub vega: f64,
    pub rho: f64,
    pub std_dev: f64,
    pub itm_iv: f64,
    pub otm_iv: f64,
    pub be_iv: Option<f64>,
    pub be_short_iv: Option<f64>,
}

fn n(x: f64) -> f64 {
    0.5 * (1.0 + libm::erf(x / std::f64::consts::SQRT_2))
}

fn pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}

/// The cost of carry: the rate for a spot, nothing for a future.
fn carry(i: &Inputs) -> f64 {
    match i.model {
        Model::BlackScholes => i.rate,
        Model::Black76 => 0.0,
    }
}

fn d1_d2(sigma: f64, strike: f64, i: &Inputs) -> (f64, f64) {
    let vol = sigma * i.t_years.sqrt();
    let d1 = ((i.spot / strike).ln() + (carry(i) + sigma * sigma / 2.0) * i.t_years) / vol;
    (d1, d1 - vol)
}

/// The European price.
fn price(sigma: f64, i: &Inputs) -> f64 {
    let (d1, d2) = d1_d2(sigma, i.strike, i);
    let s = i.spot * ((carry(i) - i.rate) * i.t_years).exp();
    let k = i.strike * (-i.rate * i.t_years).exp();
    match i.right {
        OptionRight::Call => s * n(d1) - k * n(d2),
        OptionRight::Put => k * n(-d2) - s * n(-d1),
    }
}

fn intrinsic(i: &Inputs) -> f64 {
    match i.right {
        OptionRight::Call => (i.spot - i.strike).max(0.0),
        OptionRight::Put => (i.strike - i.spot).max(0.0),
    }
}

/// The option's value at σ: [`price`]'s, floored at intrinsic for an
/// American; its intrinsic value with no time left.
#[must_use]
pub fn value(sigma: f64, i: &Inputs) -> f64 {
    if i.t_years > 0.0 && sigma > 0.0 {
        let european = price(sigma, i);
        return if i.american {
            european.max(intrinsic(i))
        } else {
            european
        };
    }
    intrinsic(i)
}

/// P(the underlying finishes below `price`) in `t_years`, lognormal from
/// `spot` at σ under the risk-neutral drift [`RISK_FREE`].
#[must_use]
pub fn below(price: f64, spot: f64, sigma: f64, t_years: f64) -> f64 {
    if price <= 0.0 {
        return 0.0;
    }
    let vol = sigma * t_years.sqrt();
    if vol <= 0.0 {
        return if price > spot { 1.0 } else { 0.0 };
    }
    n(((price / spot).ln() - (RISK_FREE - sigma * sigma / 2.0) * t_years) / vol)
}

/// The price the underlying finishes below with probability `p`, the
/// inverse of [`below`], by bisection.
#[must_use]
pub fn quantile(p: f64, spot: f64, sigma: f64, t_years: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, spot * 100.0);
    for _ in 0..200 {
        let mid = (lo + hi) / 2.0;
        if below(mid, spot, sigma, t_years) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

/// σ whose European price is `mid`, by bisection over [1e-4, 5]; `None` for a mid
/// outside the prices that bracket spans (at or below intrinsic, above the
/// no-arbitrage bound), or no time or spot.
#[must_use]
pub fn implied_vol(mid: f64, i: &Inputs) -> Option<f64> {
    if i.t_years <= 0.0 || i.spot <= 0.0 || i.strike <= 0.0 {
        return None;
    }
    if !(price(SIGMA_LO, i) < mid && mid < price(SIGMA_HI, i)) {
        return None;
    }
    let (mut lo, mut hi) = (SIGMA_LO, SIGMA_HI);
    while hi - lo > 1e-6 {
        let sigma = (lo + hi) / 2.0;
        if price(sigma, i) < mid {
            lo = sigma;
        } else {
            hi = sigma;
        }
    }
    Some((lo + hi) / 2.0)
}

#[must_use]
pub fn figures(sigma: f64, i: &Inputs, mid: Option<f64>) -> Figures {
    let (s, k, t, r) = (i.spot, i.strike, i.t_years, i.rate);
    let (d1, d2) = d1_d2(sigma, k, i);
    let vol = sigma * t.sqrt();
    let disc = (-r * t).exp();
    let b = carry(i);
    let carried = s * ((b - r) * t).exp();
    let call = i.right == OptionRight::Call;
    let decay = -carried * pdf(d1) * sigma / (2.0 * t.sqrt());
    let (delta, theta, rho) = if call {
        (
            carried / s * n(d1),
            decay - (b - r) * carried * n(d1) - r * k * disc * n(d2),
            k * t * disc * n(d2),
        )
    } else {
        (
            carried / s * (n(d1) - 1.0),
            decay + (b - r) * carried * n(-d1) + r * k * disc * n(-d2),
            -k * t * disc * n(-d2),
        )
    };
    // A future's price does not move with the rate, so only the discount does.
    let rho = match i.model {
        Model::BlackScholes => rho,
        Model::Black76 => -t * price(sigma, i),
    };
    let itm_iv = if call { n(d2) } else { n(-d2) };
    let be_iv = mid.map(|mid| {
        let breakeven = if call { k + mid } else { k - mid };
        if breakeven <= 0.0 {
            return 0.0;
        }
        let (_, d2) = d1_d2(sigma, breakeven, i);
        if call { n(d2) } else { n(-d2) }
    });
    Figures {
        theo: value(sigma, i),
        delta,
        gamma: carried / s * pdf(d1) / (s * vol),
        theta: theta / 365.0,
        vega: carried * pdf(d1) * t.sqrt() / 100.0,
        rho: rho / 100.0,
        std_dev: vol,
        itm_iv,
        otm_iv: 1.0 - itm_iv,
        be_iv,
        be_short_iv: be_iv.map(|p| 1.0 - p),
    }
}

fn dec(x: f64) -> Option<Decimal> {
    Decimal::from_f64(x).map(|d| d.round_dp(4))
}

fn fill(slot: &mut Option<Decimal>, value: f64, name: &str, computed: &mut Vec<String>) {
    if slot.is_none()
        && let Some(value) = dec(value)
    {
        *slot = Some(value);
        computed.push(name.into());
    }
}

/// Years from `now` to the session close on `expiry` (09:30 ET for an AM
/// settlement, 13:00 ET on an early close, 16:00 ET otherwise), the time every
/// figure here is priced to; `None` past it.
#[must_use]
pub fn years_to(
    expiry: jiff::civil::Date,
    settlement: Option<Settlement>,
    now: Timestamp,
) -> Option<f64> {
    let expires = match settlement {
        Some(Settlement::Am) => expiry
            .at(9, 30, 0, 0)
            .in_tz("America/New_York")
            .ok()?
            .timestamp(),
        _ => crate::calendar::session_end_utc(expiry).or_else(|| {
            expiry
                .at(16, 0, 0, 0)
                .in_tz("America/New_York")
                .ok()
                .map(|z| z.timestamp())
        })?,
    };
    #[allow(clippy::cast_precision_loss)]
    let t_years = (expires.as_second() - now.as_second()) as f64 / (365.25 * 86_400.0);
    (t_years > 0.0).then_some(t_years)
}

/// `row`'s missing figures off its [`inputs`] at `spot`, to [`years_to`] its
/// expiry, σ the row's IV else solved from its mid (then `theo` is the mid);
/// `bid_iv` and `ask_iv` solved from each side. Without a spot, a model, a σ
/// or time left, no model figure is written; the [`complete_spotless`] fill
/// follows either way.
pub fn complete(row: &mut ChainRow, spot: Option<Decimal>, now: Timestamp) {
    model(row, spot, now);
    complete_spotless(row);
}

/// `row`'s figures that need no spot, so a live chain line gets them too: the
/// kernel's `breakeven` off the mid where the vendor states none, and a
/// `be_iv`'s short complement.
pub fn complete_spotless(row: &mut ChainRow) {
    if row.breakeven.is_none()
        && let Some(breakeven) = row.model_breakeven()
    {
        row.breakeven = Some(breakeven);
        row.computed.push("breakeven".into());
    }
    if let Some(p) = &mut row.probability
        && p.be_short_iv.is_none()
        && let Some(be_iv) = p.be_iv
    {
        p.be_short_iv = Some(Decimal::ONE - be_iv);
        row.computed.push("p_be_short_iv".into());
    }
}

fn model(row: &mut ChainRow, spot: Option<Decimal>, now: Timestamp) {
    let Some(spot) = spot.and_then(|s| s.to_f64()).filter(|s| *s > 0.0) else {
        return;
    };
    let Some(i) = years_to(row.expiry, row.facts.settlement, now)
        .and_then(|t_years| inputs(row, spot, t_years))
    else {
        return;
    };
    let mid = row.mid.and_then(|m| m.to_f64());
    let mut computed = Vec::new();
    let vendors = row.iv.and_then(|iv| iv.to_f64()).filter(|iv| *iv > 0.0);
    let sigma = match vendors {
        Some(iv) => iv,
        None => {
            let Some(solved) = mid.and_then(|m| implied_vol(m, &i)) else {
                return;
            };
            fill(&mut row.iv, solved, "iv", &mut computed);
            solved
        }
    };
    for (side, slot, name) in [
        (row.bid, &mut row.bid_iv, "bid_iv"),
        (row.ask, &mut row.ask_iv, "ask_iv"),
    ] {
        if let Some(solved) = side
            .and_then(|p| p.to_f64())
            .and_then(|p| implied_vol(p, &i))
        {
            fill(slot, solved, name, &mut computed);
        }
    }
    let f = figures(sigma, &i, mid);
    fill(&mut row.delta, f.delta, "delta", &mut computed);
    fill(&mut row.gamma, f.gamma, "gamma", &mut computed);
    fill(&mut row.theta, f.theta, "theta", &mut computed);
    fill(&mut row.vega, f.vega, "vega", &mut computed);
    fill(&mut row.rho, f.rho, "rho", &mut computed);
    if vendors.is_some() {
        fill(&mut row.theo, f.theo, "theo", &mut computed);
    } else if row.theo.is_none() && row.mid.is_some() {
        // The model at the σ solved from the mid is the mid.
        row.theo = row.mid;
        computed.push("theo".into());
    }
    fill(&mut row.std_dev, f.std_dev, "std_dev", &mut computed);
    if row.probability.is_none() {
        row.probability = Some(Probability {
            itm: None,
            otm: None,
            be: None,
            itm_iv: dec(f.itm_iv),
            otm_iv: dec(f.otm_iv),
            be_iv: f.be_iv.and_then(dec),
            be_short_iv: f.be_short_iv.and_then(dec),
        });
        computed.push("probability".into());
    }
    row.computed.extend(computed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Textbook Black-Scholes-Merton: European.
    fn bsm(spot: f64, strike: f64, t_years: f64, rate: f64, right: OptionRight) -> Inputs {
        Inputs {
            spot,
            strike,
            t_years,
            rate,
            right,
            model: Model::BlackScholes,
            american: false,
        }
    }

    fn close(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() < tol, "{a} vs {b}");
    }

    /// Hull, ch. 15: S 42, K 40, r 10%, σ 20%, six months.
    #[test]
    fn hulls_call_and_put() {
        let call = bsm(42.0, 40.0, 0.5, 0.10, OptionRight::Call);
        let put = Inputs {
            right: OptionRight::Put,
            ..call
        };
        close(figures(0.2, &call, None).theo, 4.76, 0.005);
        close(figures(0.2, &put, None).theo, 0.81, 0.005);
        for i in [call, put] {
            let p = figures(0.2, &i, None).theo;
            close(implied_vol(p, &i).unwrap(), 0.2, 1e-4);
        }
    }

    #[test]
    fn the_at_the_money_years_call_and_its_greeks() {
        let i = bsm(100.0, 100.0, 1.0, 0.05, OptionRight::Call);
        let f = figures(0.2, &i, None);
        close(f.theo, 10.4506, 1e-4);
        close(f.delta, 0.6368, 1e-4);
        close(f.gamma, 0.0188, 1e-4);
        close(f.vega, 0.3752, 1e-4);
        close(f.theta, -0.0176, 1e-4);
        close(f.rho, 0.5323, 1e-4);
        // N(d2) at d2 = 0.15.
        close(f.itm_iv, 0.5596, 1e-4);
        close(f.otm_iv, 1.0 - f.itm_iv, 1e-12);
        close(implied_vol(f.theo, &i).unwrap(), 0.2, 1e-4);
        let be = figures(0.2, &i, Some(f.theo)).be_iv.unwrap();
        assert!(be < f.itm_iv, "{be} vs {}", f.itm_iv);
    }

    /// The short side profits where the long does not: its chance is the
    /// long's complement, for a call and a put, and absent without a mid.
    #[test]
    fn the_short_chance_is_the_longs_complement() {
        for right in [OptionRight::Call, OptionRight::Put] {
            let i = bsm(100.0, 100.0, 1.0, 0.05, right);
            let f = figures(0.2, &i, Some(8.0));
            let (long, short) = (f.be_iv.unwrap(), f.be_short_iv.unwrap());
            assert!(long > 0.0 && short > 0.0);
            close(long + short, 1.0, 1e-12);
            assert_eq!(figures(0.2, &i, None).be_short_iv, None);
        }
        // A put at strike 5 with a mid of 6 breaks even below zero: the long never profits.
        let put = bsm(100.0, 5.0, 1.0, 0.05, OptionRight::Put);
        let f = figures(0.2, &put, Some(6.0));
        assert_eq!((f.be_iv, f.be_short_iv), (Some(0.0), Some(1.0)));
    }

    #[test]
    fn std_dev_is_sigma_root_t() {
        let f = figures(0.2, &bsm(100.0, 90.0, 0.25, 0.05, OptionRight::Put), None);
        close(f.std_dev, 0.1, 1e-12);
    }

    /// A σ solved from the mid makes `theo` the mid, named in `computed`.
    #[test]
    fn a_solved_sigma_sets_theo_to_the_mid() {
        let mut row = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        row.mid = Some(Decimal::new(1200, 2));
        complete(
            &mut row,
            Some(Decimal::new(500, 0)),
            "2026-10-10T15:00:00Z".parse().unwrap(),
        );
        assert_eq!(row.theo, row.mid);
        let p = row.probability.clone().unwrap();
        close(
            (p.be_iv.unwrap() + p.be_short_iv.unwrap())
                .to_f64()
                .unwrap(),
            1.0,
            1e-3,
        );
        assert_eq!(
            row.computed,
            [
                "iv",
                "delta",
                "gamma",
                "theta",
                "vega",
                "rho",
                "theo",
                "std_dev",
                "probability",
                "breakeven"
            ]
        );
    }

    /// A vendor's `breakeven` stands and is not named in `computed`; with none
    /// the kernel's, strike ± `mid` (not `theo`), is, with or without a spot to model at.
    #[test]
    fn a_vendors_breakeven_wins_over_strike_plus_mid() {
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let row = |breakeven| {
            let mut row = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
            (row.theo, row.mid, row.breakeven) = (
                Some(Decimal::new(500, 2)),
                Some(Decimal::new(540, 2)),
                breakeven,
            );
            row
        };
        let mut stated = row(Some(Decimal::new(50535, 2)));
        complete(&mut stated, Some(Decimal::new(500, 0)), now);
        assert_eq!(stated.breakeven, Some(Decimal::new(50535, 2)));
        assert!(!stated.computed.contains(&"breakeven".into()));
        for spot in [Some(Decimal::new(500, 0)), None] {
            let mut bare = row(None);
            complete(&mut bare, spot, now);
            assert_eq!(bare.breakeven, Some(Decimal::new(50540, 2)));
            assert!(bare.computed.contains(&"breakeven".into()));
        }
        let mut put = ChainRow::listing("SPY", "SPY261120P00500000").unwrap();
        (put.theo, put.mid) = (Some(Decimal::new(500, 2)), Some(Decimal::new(540, 2)));
        complete(&mut put, None, now);
        assert_eq!(put.breakeven, Some(Decimal::new(49460, 2)));
        // A theo with no two-sided quote gives none.
        let mut unquoted = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        unquoted.theo = Some(Decimal::new(500, 2));
        complete(&mut unquoted, None, now);
        assert_eq!(unquoted.breakeven, None);
    }

    /// A vendor that states `be_iv` alone (TradeStation) gets the short
    /// chance as its complement, named in `computed`; its own figures stand.
    #[test]
    fn a_stated_long_chance_gets_its_short_complement() {
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let mut row = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        row.iv = Some(Decimal::new(25, 2));
        row.probability = Some(Probability {
            itm: None,
            otm: None,
            be: Some(Decimal::new(40, 2)),
            itm_iv: None,
            otm_iv: None,
            be_iv: Some(Decimal::new(35, 2)),
            be_short_iv: None,
        });
        complete(&mut row, Some(Decimal::new(500, 0)), now);
        let p = row.probability.clone().unwrap();
        assert_eq!(
            (p.be, p.be_iv),
            (Some(Decimal::new(40, 2)), Some(Decimal::new(35, 2)))
        );
        assert_eq!(p.be_short_iv, Some(Decimal::new(65, 2)));
        assert!(row.computed.contains(&"p_be_short_iv".into()));
        assert!(!row.computed.contains(&"probability".into()));
        // A stated short chance is not overwritten.
        let mut both = row.clone();
        both.computed.clear();
        both.probability.as_mut().unwrap().be_short_iv = Some(Decimal::new(60, 2));
        complete(&mut both, Some(Decimal::new(500, 0)), now);
        assert_eq!(
            both.probability.unwrap().be_short_iv,
            Some(Decimal::new(60, 2))
        );
        assert!(!both.computed.contains(&"p_be_short_iv".into()));
    }

    /// Each side's σ is solved from that side alone, bracketing the mid's,
    /// and named in `computed` beside a vendor's IV that is left as it is.
    #[test]
    fn bid_and_ask_iv_bracket_the_mid() {
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let mut row = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        row.bid = Some(Decimal::new(1150, 2));
        row.ask = Some(Decimal::new(1250, 2));
        row = row.with_mid();
        complete(&mut row, Some(Decimal::new(500, 0)), now);
        let (bid, mid, ask) = (row.bid_iv.unwrap(), row.iv.unwrap(), row.ask_iv.unwrap());
        assert!(bid < mid && mid < ask, "{bid} {mid} {ask}");
        assert!(row.computed.contains(&"bid_iv".into()) && row.computed.contains(&"ask_iv".into()));
        let t = years_to(row.expiry, None, now).unwrap();
        let i = bsm(500.0, 500.0, t, RISK_FREE, OptionRight::Call);
        close(figures(bid.to_f64().unwrap(), &i, None).theo, 11.50, 0.01);
        let mut vendor = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        vendor.iv = Some(Decimal::new(25, 2));
        vendor.ask = Some(Decimal::new(1250, 2));
        complete(&mut vendor, Some(Decimal::new(500, 0)), now);
        assert_eq!(vendor.iv, Some(Decimal::new(25, 2)));
        assert_eq!(vendor.bid_iv, None);
        assert!(vendor.ask_iv.is_some());
    }

    /// What `complete` adds to a row of `inputs` alone is the chain fields
    /// whose `DERIVED` inputs those reach.
    #[test]
    fn it_fills_what_derived_promises() {
        use crate::DataProduct;
        use crate::derived::DERIVED;
        use crate::read::Filled;
        use std::collections::BTreeSet;
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let added = |row: ChainRow| {
            let before: BTreeSet<_> = row.filled().into_iter().collect();
            let mut row = row.with_mid();
            complete(&mut row, Some(Decimal::new(500, 0)), now);
            let after: BTreeSet<_> = row.filled().into_iter().collect();
            after.difference(&before).copied().collect::<BTreeSet<_>>()
        };
        let reached = |given: &[&'static str]| {
            let mut have: BTreeSet<&'static str> = given.iter().copied().collect();
            loop {
                let more: Vec<&str> = (DERIVED.iter())
                    .filter(|(p, f, ins)| {
                        *p == DataProduct::Chains
                            && !have.contains(f)
                            && ins.iter().all(|i| have.contains(i))
                    })
                    .map(|(_, f, _)| *f)
                    .collect();
                if more.is_empty() {
                    break;
                }
                have.extend(more);
            }
            have.retain(|f| !given.contains(f));
            have
        };
        let mut quoted = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        quoted.bid = Some(Decimal::new(1150, 2));
        quoted.ask = Some(Decimal::new(1250, 2));
        assert_eq!(added(quoted), reached(&["bid", "ask"]));
        let mut vendor = ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        vendor.iv = Some(Decimal::new(25, 2));
        assert_eq!(added(vendor), reached(&["iv"]));
    }

    #[test]
    fn a_mid_outside_the_bounds_has_no_vol() {
        let i = bsm(120.0, 100.0, 0.5, 0.05, OptionRight::Call);
        assert_eq!(implied_vol(19.0, &i), None);
        assert_eq!(implied_vol(130.0, &i), None);
    }

    fn theo(row: &ChainRow) -> f64 {
        row.theo.and_then(|t| t.to_f64()).unwrap()
    }

    /// Hull's at-the-money futures option, F = K: e^(-rT) F (N(d1) - N(-d1))
    /// at d1 = σ√T / 2, its delta e^(-rT) N(d1).
    #[test]
    fn an_option_on_a_future_is_black_76_on_the_futures_price() {
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let mut row = ChainRow::new(
            "NQZ26 C21000".into(),
            "NQZ26",
            "NQZ26".into(),
            jiff::civil::date(2026, 12, 18),
            Decimal::new(21000, 0),
            OptionRight::Call,
        );
        row.iv = Some(Decimal::new(25, 2));
        complete(&mut row, Some(Decimal::new(21000, 0)), now);
        let t = years_to(row.expiry, None, now).unwrap();
        let (d1, disc) = (0.25 * t.sqrt() / 2.0, (-RISK_FREE * t).exp());
        close(theo(&row), disc * 21000.0 * (n(d1) - n(-d1)), 1e-3);
        close(row.delta.unwrap().to_f64().unwrap(), disc * n(d1), 1e-4);
    }

    /// A deep put: an equity option, American, is worth its intrinsic 100 at
    /// least; SPX's, European, less.
    #[test]
    fn an_american_option_is_never_worth_less_than_intrinsic() {
        let now: Timestamp = "2026-10-10T15:00:00Z".parse().unwrap();
        let deep = |contract: &str| {
            let mut row = ChainRow::listing("SPY", contract).unwrap();
            row.iv = Some(Decimal::new(15, 2));
            complete(&mut row, Some(Decimal::new(500, 0)), now);
            theo(&row)
        };
        close(deep("SPY261120P00600000"), 100.0, 1e-9);
        assert!(deep("SPX261120P00600000") < 100.0);
    }

    /// VIX's model is Black-76 on its expiry's VIX future, a price `complete`
    /// is not given: its row gets no model figure, only the mid's `breakeven`.
    #[test]
    fn a_vix_option_is_left_unmodelled() {
        let mut row = ChainRow::listing("VIX", "VIX261216C00020000").unwrap();
        row.mid = Some(Decimal::new(250, 2));
        let mut before = row.clone();
        before.breakeven = Some(Decimal::new(2250, 2));
        before.computed = vec!["breakeven".into()];
        complete(
            &mut row,
            Some(Decimal::new(18, 0)),
            "2026-11-10T15:00:00Z".parse().unwrap(),
        );
        assert_eq!(row, before);
    }

    #[test]
    fn an_expired_row_is_left_alone() {
        let mut row = ChainRow::listing("SPY", "SPY261016C00500000").unwrap();
        row.mid = Some(Decimal::new(500, 2));
        let mut before = row.clone();
        before.breakeven = Some(Decimal::new(50500, 2));
        before.computed = vec!["breakeven".into()];
        let after_expiry = "2026-10-17T00:00:00Z".parse().unwrap();
        complete(&mut row, Some(Decimal::new(500, 0)), after_expiry);
        assert_eq!(row, before);
    }

    #[test]
    fn early_close_day_expires_at_session_close_not_1600() {
        let black_friday = jiff::civil::date(2026, 11, 27);
        // 14:00 EST = 19:00Z: past the 13:00 ET early close.
        let at_1400_et: Timestamp = "2026-11-27T19:00:00Z".parse().unwrap();
        assert_eq!(
            years_to(black_friday, Some(Settlement::Pm), at_1400_et),
            None
        );
        assert_eq!(years_to(black_friday, None, at_1400_et), None);
        // 11:00 EST = 16:00Z: 2 hours left to the 13:00 ET early close.
        let at_1100_et: Timestamp = "2026-11-27T16:00:00Z".parse().unwrap();
        let t = years_to(black_friday, Some(Settlement::Pm), at_1100_et).unwrap();
        close(t, 2.0 * 3600.0 / (365.25 * 86_400.0), 1e-12);
    }
}
