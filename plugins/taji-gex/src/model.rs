use std::collections::BTreeMap;
use std::f64::consts::{PI, SQRT_2};

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};

const SECONDS_PER_YEAR: f64 = 365.0 * 86_400.0;
const MAX_STRIKES: usize = 1024;
const FLIP_MAX_STEPS: i32 = 200;
const GRID_STEP: f64 = 0.0025;
const FLIP_TOL: f64 = 0.01;
const FLIP_MAX_BISECT: usize = 60;
const NY_TZ: &str = "America/New_York";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right {
    Call,
    Put,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contract {
    pub strike: f64,
    pub right: Right,
    pub expiry: Date,
    pub expires_utc: i64,
    /// `None` where the source sends none; exposure figures skip such a contract, max pain does not.
    pub iv: Option<f64>,
    pub oi: f64,
    pub multiplier: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lens {
    Gamma,
    Delta,
    Vanna,
    Charm,
    Vega,
    IvOi,
    Oi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiries {
    All,
    ZeroDte,
    Week,
    Month,
    Front,
    ToFriday,
    ToNextFriday,
    ToOpex,
    ToNextOpex,
    ToQOpex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Usd,
    Underlying,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opts {
    pub lens: Lens,
    pub expiries: Expiries,
    pub units: Units,
    pub rate: f64,
    pub black76: bool,
    pub window_pct: f64,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            lens: Lens::Gamma,
            expiries: Expiries::All,
            units: Units::Usd,
            rate: 0.04,
            black76: false,
            window_pct: 15.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Greeks {
    pub delta: f64,
    pub gamma: f64,
    pub vanna: f64,
    pub charm: f64,
    pub vega: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    pub net: f64,
    pub calls: f64,
    pub puts: f64,
    pub same_day: f64,
    pub above_spot: f64,
    pub below_spot: f64,
    pub flip: Option<f64>,
    pub call_wall: Option<f64>,
    pub put_wall: Option<f64>,
    pub magnet: Option<f64>,
    pub max_pain: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeRow {
    pub price: f64,
    pub value: f64,
    pub calls: f64,
    pub puts: f64,
    pub d0: f64,
    pub d1_7: f64,
    pub d8_30: f64,
    pub d31_60: f64,
    pub d61_120: f64,
    pub d121: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpiryRow {
    pub expiry_utc: i64,
    pub net: f64,
    pub calls: f64,
    pub puts: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub levels: Levels,
    /// The front expiry's at-the-money iv, whatever `Opts::expiries` selects.
    pub front_iv: Option<f64>,
    pub strikes: Vec<StrikeRow>,
    pub curve: Vec<(f64, f64)>,
    pub expiries: Vec<ExpiryRow>,
}

/// Expiry instant in UTC epoch seconds: `last_trade_at` when given, else
/// 16:00 America/New_York on `expiry` (09:30 when AM-settled).
#[must_use]
pub fn expires_at(expiry: Date, last_trade_at: Option<i64>, am_settled: bool) -> i64 {
    if let Some(ts) = last_trade_at {
        return ts;
    }
    let (hour, minute) = if am_settled { (9, 30) } else { (16, 0) };
    expiry
        .at(hour, minute, 0, 0)
        .in_tz(NY_TZ)
        .expect("America/New_York timezone")
        .timestamp()
        .as_second()
}

fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + libm::erf(x / SQRT_2))
}

fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * PI).sqrt()
}

/// Per-share Black-Scholes (or Black-76 on forward = spot) greeks.
/// `vanna` = ∂delta/∂σ, `charm` = −∂delta/∂T per year, `vega` per 1.00 of σ.
#[must_use]
pub fn greeks(
    spot: f64,
    strike: f64,
    t_years: f64,
    iv: f64,
    rate: f64,
    right: Right,
    black76: bool,
) -> Greeks {
    let sqrt_t = t_years.sqrt();
    let vol = iv * sqrt_t;
    let drift = if black76 { 0.0 } else { rate };
    let d1 = ((spot / strike).ln() + (drift + 0.5 * iv * iv) * t_years) / vol;
    let d2 = d1 - vol;
    let pdf = norm_pdf(d1);
    let nd1 = norm_cdf(d1);
    let disc = if black76 {
        (-rate * t_years).exp()
    } else {
        1.0
    };

    let delta = disc
        * match right {
            Right::Call => nd1,
            Right::Put => nd1 - 1.0,
        };
    let gamma = disc * pdf / (spot * vol);
    let vega = disc * spot * pdf * sqrt_t;
    let vanna = -disc * pdf * d2 / iv;
    let charm = if black76 {
        rate * delta + disc * pdf * d2 / (2.0 * t_years)
    } else {
        -pdf * (2.0 * rate * t_years - d2 * vol) / (2.0 * t_years * vol)
    };

    Greeks {
        delta,
        gamma,
        vanna,
        charm,
        vega,
    }
}

fn exposure(c: &Contract, spot: f64, t_years: f64, opts: &Opts) -> f64 {
    let iv = c.iv.expect("exposure runs over priced contracts");
    let sign = match (opts.lens, c.right) {
        (Lens::Delta, _) | (_, Right::Call) => 1.0,
        (_, Right::Put) => -1.0,
    };
    let size = c.oi * c.multiplier;
    let g = || {
        greeks(
            spot,
            c.strike,
            t_years,
            iv,
            opts.rate,
            c.right,
            opts.black76,
        )
    };
    // `Underlying` restates the spot-scaled lenses in shares.
    let per = match opts.units {
        Units::Usd => 1.0,
        Units::Underlying => spot,
    };
    let raw = match opts.lens {
        Lens::Gamma => g().gamma * size * spot * spot * 0.01 / per,
        Lens::Delta => g().delta * size * spot / per,
        Lens::Vanna => g().vanna * size * spot / per,
        Lens::Charm => g().charm / 365.0 * size * spot / per,
        Lens::Vega => g().vega * 0.01 * size,
        Lens::IvOi => iv * c.oi,
        Lens::Oi => c.oi,
    };
    sign * raw
}

fn ny_date(ts_utc: i64) -> Date {
    Timestamp::from_second(ts_utc)
        .expect("valid utc timestamp")
        .in_tz(NY_TZ)
        .expect("America/New_York timezone")
        .date()
}

fn days_between(from: Date, to: Date) -> i32 {
    from.until(to).expect("date span").get_days()
}

fn third_friday(year: i16, month: i8) -> Date {
    let first = Date::new(year, month, 1).expect("valid month start");
    let wd = first.weekday().to_monday_zero_offset();
    let first_fri = 1 + (4 - wd).rem_euclid(7);
    Date::new(year, month, first_fri + 14).expect("valid third friday")
}

fn next_month(year: i16, month: i8) -> (i16, i8) {
    if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

fn next_opex(today: Date) -> Date {
    let this = third_friday(today.year(), today.month());
    if this >= today {
        this
    } else {
        let (y, m) = next_month(today.year(), today.month());
        third_friday(y, m)
    }
}

fn next_q_opex(today: Date) -> Date {
    let qm = match today.month() {
        1..=3 => 3,
        4..=6 => 6,
        7..=9 => 9,
        _ => 12,
    };
    let candidate = third_friday(today.year(), qm);
    if candidate >= today {
        candidate
    } else if qm == 12 {
        third_friday(today.year() + 1, 3)
    } else {
        third_friday(today.year(), qm + 3)
    }
}

fn cutoff_date(today: Date, preset: Expiries) -> Option<Date> {
    match preset {
        Expiries::All | Expiries::Front => None,
        Expiries::ZeroDte => Some(today),
        Expiries::Week => Some(today.checked_add(7.days()).expect("valid date")),
        Expiries::Month => Some(today.checked_add(31.days()).expect("valid date")),
        Expiries::ToFriday => {
            let wd = today.weekday().to_monday_zero_offset();
            let offset = i64::from((4 - wd).rem_euclid(7));
            Some(today.checked_add(offset.days()).expect("valid date"))
        }
        Expiries::ToNextFriday => {
            let wd = today.weekday().to_monday_zero_offset();
            let offset = i64::from((4 - wd).rem_euclid(7)) + 7;
            Some(today.checked_add(offset.days()).expect("valid date"))
        }
        Expiries::ToOpex => Some(next_opex(today)),
        Expiries::ToNextOpex => {
            let first = next_opex(today);
            let (y, m) = next_month(first.year(), first.month());
            Some(third_friday(y, m))
        }
        Expiries::ToQOpex => Some(next_q_opex(today)),
    }
}

fn is_better_tie(strike: f64, best_strike: f64, spot: f64) -> bool {
    let da = (strike - spot).abs();
    let db = (best_strike - spot).abs();
    da < db || (da == db && strike < best_strike)
}

fn is_better_max(strike: f64, val: f64, best: Option<(f64, f64)>, spot: f64) -> bool {
    match best {
        None => true,
        Some((bs, bv)) => val > bv || (val == bv && is_better_tie(strike, bs, spot)),
    }
}

fn is_better_min(strike: f64, val: f64, best: Option<(f64, f64)>, spot: f64) -> bool {
    match best {
        None => true,
        Some((bs, bv)) => val < bv || (val == bv && is_better_tie(strike, bs, spot)),
    }
}

fn net_at(selected: &[(&Contract, f64)], spot: f64, opts: &Opts) -> f64 {
    selected
        .iter()
        .map(|(c, t)| exposure(c, spot, *t, opts))
        .sum()
}

fn bisect_root(mut lo: f64, mut f_lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    for _ in 0..FLIP_MAX_BISECT {
        if (hi - lo) < FLIP_TOL {
            break;
        }
        let mid = 0.5 * (lo + hi);
        let f_mid = f(mid);
        if f_mid == 0.0 {
            return mid;
        }
        if (f_lo < 0.0) == (f_mid < 0.0) {
            lo = mid;
            f_lo = f_mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn find_flip(selected: &[(&Contract, f64)], spot: f64, f0: f64, opts: &Opts) -> Option<f64> {
    if f0 == 0.0 {
        return Some(spot);
    }
    let eval = |p: f64| net_at(selected, p, opts);

    let search = |dir: i32| -> Option<f64> {
        let mut prev_p = spot;
        let mut prev_v = f0;
        for step in 1..=FLIP_MAX_STEPS {
            let curr_p = spot * (1.0 + f64::from(dir * step) * GRID_STEP);
            if curr_p <= 0.0 {
                break;
            }
            let curr_v = eval(curr_p);
            if curr_v == 0.0 {
                return Some(curr_p);
            }
            if (prev_v < 0.0) != (curr_v < 0.0) {
                let (lo, f_lo, hi) = if prev_p < curr_p {
                    (prev_p, prev_v, curr_p)
                } else {
                    (curr_p, curr_v, prev_p)
                };
                return Some(bisect_root(lo, f_lo, hi, eval));
            }
            prev_p = curr_p;
            prev_v = curr_v;
        }
        None
    };

    match (search(-1), search(1)) {
        (None, None) => None,
        (Some(r), None) | (None, Some(r)) => Some(r),
        (Some(lo), Some(hi)) => {
            if is_better_tie(lo, hi, spot) {
                Some(lo)
            } else {
                Some(hi)
            }
        }
    }
}

fn compute_max_pain(live: &[&Contract], spot: f64) -> Option<f64> {
    let front_utc = live.iter().map(|c| c.expires_utc).min()?;
    let front: Vec<&Contract> = live
        .iter()
        .copied()
        .filter(|c| c.expires_utc == front_utc)
        .collect();
    let mut strikes: Vec<f64> = front.iter().map(|c| c.strike).collect();
    strikes.sort_by(f64::total_cmp);
    strikes.dedup_by(|a, b| a.to_bits() == b.to_bits());

    let mut best: Option<(f64, f64)> = None;
    for k in strikes {
        let payout: f64 = front
            .iter()
            .map(|c| {
                let intrinsic = match c.right {
                    Right::Call => (k - c.strike).max(0.0),
                    Right::Put => (c.strike - k).max(0.0),
                };
                c.oi * c.multiplier * intrinsic
            })
            .sum();
        if is_better_min(k, payout, best, spot) {
            best = Some((k, payout));
        }
    }
    best.map(|(k, _)| k)
}

/// The nearest strike to `spot` among the front expiry's contracts with an iv: the mean of the ivs there.
fn front_atm_iv(priced: &[&Contract], spot: f64) -> Option<f64> {
    let front_utc = priced.iter().map(|c| c.expires_utc).min()?;
    let front = || priced.iter().filter(|c| c.expires_utc == front_utc);
    let nearest = front().map(|c| c.strike).min_by(|a, b| {
        (a - spot)
            .abs()
            .total_cmp(&(b - spot).abs())
            .then_with(|| a.total_cmp(b))
    })?;
    let ivs: Vec<f64> = front()
        .filter(|c| c.strike == nearest)
        .filter_map(|c| c.iv)
        .collect();
    #[allow(clippy::cast_precision_loss)]
    Some(ivs.iter().sum::<f64>() / ivs.len() as f64)
}

/// One calendar day's expected move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub low: f64,
    pub high: f64,
    pub half: f64,
    /// Whole percent of `half` that spot has travelled from the reference.
    pub used: i64,
}

/// `reference` x `front_iv` x sqrt(1/365) either side of `reference`; `None` without an iv or a positive reference.
#[must_use]
pub fn expected_move(front_iv: Option<f64>, reference: Option<f64>, spot: f64) -> Option<Move> {
    let (iv, reference) = (front_iv?, reference?);
    if !(iv > 0.0 && reference > 0.0) {
        return None;
    }
    let half = reference * iv * (1.0f64 / 365.0).sqrt();
    #[allow(clippy::cast_possible_truncation)]
    let used = (100.0 * (spot - reference).abs() / half).round() as i64;
    Some(Move {
        low: reference - half,
        high: reference + half,
        half,
        used,
    })
}

#[must_use]
pub fn snapshot(contracts: &[Contract], spot: f64, now_utc: i64, opts: &Opts) -> Option<Snapshot> {
    if spot.is_nan() || spot <= 0.0 {
        return None;
    }

    let today = ny_date(now_utc);
    let live: Vec<&Contract> = contracts
        .iter()
        .filter(|c| c.oi > 0.0 && c.expires_utc > now_utc)
        .collect();
    let priced: Vec<&Contract> = live
        .iter()
        .copied()
        .filter(|c| c.iv.is_some_and(|v| v > 0.0))
        .collect();
    if priced.is_empty() {
        return None;
    }
    let front_iv = front_atm_iv(&priced, spot);

    let selected_contracts: Vec<&Contract> = match opts.expiries {
        Expiries::All => priced,
        Expiries::Front => {
            let front_utc = priced.iter().map(|c| c.expires_utc).min()?;
            priced
                .into_iter()
                .filter(|c| c.expires_utc == front_utc)
                .collect()
        }
        Expiries::ZeroDte => priced.into_iter().filter(|c| c.expiry == today).collect(),
        preset => {
            let cutoff = cutoff_date(today, preset)?;
            priced.into_iter().filter(|c| c.expiry <= cutoff).collect()
        }
    };
    if selected_contracts.is_empty() {
        return None;
    }

    let selected: Vec<(&Contract, f64)> = selected_contracts
        .into_iter()
        .map(|c| {
            #[allow(clippy::cast_precision_loss)]
            let t_years = (c.expires_utc - now_utc) as f64 / SECONDS_PER_YEAR;
            (c, t_years)
        })
        .collect();

    let mut calls_total = 0.0;
    let mut puts_total = 0.0;
    let mut same_day = 0.0;
    let mut above_spot = 0.0;
    let mut below_spot = 0.0;

    // Positive finite IEEE-754 bit patterns sort identically to their numeric values.
    let mut by_strike: BTreeMap<u64, StrikeRow> = BTreeMap::new();
    let mut by_expiry: BTreeMap<i64, ExpiryRow> = BTreeMap::new();

    for &(c, t_years) in &selected {
        let exp = exposure(c, spot, t_years, opts);
        match c.right {
            Right::Call => calls_total += exp,
            Right::Put => puts_total += exp,
        }
        if c.expiry == today {
            same_day += exp;
        }
        if c.strike >= spot {
            above_spot += exp;
        } else {
            below_spot += exp;
        }

        let srow = by_strike.entry(c.strike.to_bits()).or_insert(StrikeRow {
            price: c.strike,
            value: 0.0,
            calls: 0.0,
            puts: 0.0,
            d0: 0.0,
            d1_7: 0.0,
            d8_30: 0.0,
            d31_60: 0.0,
            d61_120: 0.0,
            d121: 0.0,
        });
        srow.value += exp;
        match c.right {
            Right::Call => srow.calls += exp,
            Right::Put => srow.puts += exp,
        }
        match days_between(today, c.expiry) {
            ..=0 => srow.d0 += exp,
            1..=7 => srow.d1_7 += exp,
            8..=30 => srow.d8_30 += exp,
            31..=60 => srow.d31_60 += exp,
            61..=120 => srow.d61_120 += exp,
            121.. => srow.d121 += exp,
        }

        let erow = by_expiry.entry(c.expires_utc).or_insert(ExpiryRow {
            expiry_utc: c.expires_utc,
            net: 0.0,
            calls: 0.0,
            puts: 0.0,
        });
        erow.net += exp;
        match c.right {
            Right::Call => erow.calls += exp,
            Right::Put => erow.puts += exp,
        }
    }

    let net = calls_total + puts_total;

    let mut best_call_wall: Option<(f64, f64)> = None;
    let mut best_put_wall: Option<(f64, f64)> = None;
    let mut best_magnet: Option<(f64, f64)> = None;

    for row in by_strike.values() {
        if row.price >= spot
            && row.value > 0.0
            && is_better_max(row.price, row.value, best_call_wall, spot)
        {
            best_call_wall = Some((row.price, row.value));
        }
        if row.price <= spot
            && row.value < 0.0
            && is_better_min(row.price, row.value, best_put_wall, spot)
        {
            best_put_wall = Some((row.price, row.value));
        }
        if is_better_max(row.price, row.value.abs(), best_magnet, spot) {
            best_magnet = Some((row.price, row.value.abs()));
        }
    }

    let lo = spot * (1.0 - opts.window_pct / 100.0);
    let hi = spot * (1.0 + opts.window_pct / 100.0);
    let mut strikes: Vec<StrikeRow> = by_strike
        .into_values()
        .filter(|r| r.price >= lo && r.price <= hi)
        .collect();
    if strikes.len() > MAX_STRIKES {
        strikes.sort_by(|a, b| {
            (a.price - spot)
                .abs()
                .total_cmp(&(b.price - spot).abs())
                .then_with(|| a.price.total_cmp(&b.price))
        });
        strikes.truncate(MAX_STRIKES);
        strikes.sort_by(|a, b| a.price.total_cmp(&b.price));
    }

    #[allow(clippy::cast_possible_truncation)]
    let k_max = (opts.window_pct / 0.25).floor() as i32;
    let curve = (-k_max..=k_max)
        .map(|k| spot * (1.0 + f64::from(k) * GRID_STEP))
        .filter(|s| *s > 0.0)
        .map(|s| (s, net_at(&selected, s, opts)))
        .collect();

    let flip = find_flip(&selected, spot, net, opts);
    let max_pain = compute_max_pain(&live, spot);

    Some(Snapshot {
        front_iv,
        levels: Levels {
            net,
            calls: calls_total,
            puts: puts_total,
            same_day,
            above_spot,
            below_spot,
            flip,
            call_wall: best_call_wall.map(|(k, _)| k),
            put_wall: best_put_wall.map(|(k, _)| k),
            magnet: best_magnet.map(|(k, _)| k),
            max_pain,
        },
        strikes,
        curve,
        expiries: by_expiry.into_values().collect(),
    })
}
