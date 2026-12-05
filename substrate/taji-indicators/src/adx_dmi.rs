//! `ta.dmi`: ADX (Wilder smoothing of DX), +DI and −DI (Wilder-smoothed DM over bare `ta.tr`, with `fixnan`).

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Ewma, Seed, Tr};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub di_length: u32,
    pub adx_smoothing: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            di_length: 14,
            adx_smoothing: 14,
        }
    }
}

pub const OUTPUTS: &[&str] = &["adx", "plus_di", "minus_di"];

#[derive(Debug)]
pub struct State {
    first: bool,
    prev_high: f64,
    prev_low: f64,
    tr: Tr,
    trur: Ewma,
    plus_dm: Ewma,
    minus_dm: Ewma,
    adx: Ewma,
    alpha_di: f64,
    alpha_adx: f64,
    plus_di: f64,
    minus_di: f64,
}

clone_fields!(State {
    first,
    prev_high,
    prev_low,
    tr,
    trur,
    plus_dm,
    minus_dm,
    adx,
    alpha_di,
    alpha_adx,
    plus_di,
    minus_di
});

/// The `>` comparison: values within 1e-10 are equal (`100.20 − 100.10` is not above `99.10 − 99.00`).
fn gt(a: f64, b: f64) -> bool {
    a > b && (a - b).abs() > 1e-10
}

/// `fixnan`: a non-finite value reads as the last finite one, NaN before the first.
fn fixnan(last: &mut f64, v: f64) -> f64 {
    if v.is_finite() {
        *last = v;
    }
    *last
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let (di, adx) = (p.di_length as usize, p.adx_smoothing as usize);
        Self {
            first: true,
            prev_high: f64::NAN,
            prev_low: f64::NAN,
            tr: Tr::new(false),
            trur: Ewma::new(Seed::Sma(di)),
            plus_dm: Ewma::new(Seed::Sma(di)),
            minus_dm: Ewma::new(Seed::Sma(di)),
            adx: Ewma::new(Seed::Sma(adx)),
            alpha_di: 1.0 / di as f64,
            alpha_adx: 1.0 / adx as f64,
            plus_di: f64::NAN,
            minus_di: f64::NAN,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        // +DM/-DM are na at bar 0, na(up)/na(down).
        let (plus_dm, minus_dm) = if self.first {
            (f64::NAN, f64::NAN)
        } else {
            let up = bar.high - self.prev_high;
            let down = self.prev_low - bar.low;
            (
                if gt(up, down) && gt(up, 0.0) { up } else { 0.0 },
                if gt(down, up) && gt(down, 0.0) {
                    down
                } else {
                    0.0
                },
            )
        };
        self.first = false;
        self.prev_high = bar.high;
        self.prev_low = bar.low;
        let trur = self
            .trur
            .next(self.tr.next(bar.high, bar.low, bar.close), self.alpha_di);
        let sp = self.plus_dm.next(plus_dm, self.alpha_di);
        let sm = self.minus_dm.next(minus_dm, self.alpha_di);
        // `fixnan` is load-bearing: a flat stretch makes trur 0 mid-stream, and an
        // interior na would stall ADX's seed for the rest of the series.
        let plus_di = fixnan(&mut self.plus_di, 100.0 * sp / trur);
        let minus_di = fixnan(&mut self.minus_di, 100.0 * sm / trur);
        let sum = plus_di + minus_di;
        let dx = if !plus_di.is_finite() || !minus_di.is_finite() {
            f64::NAN
        } else if sum == 0.0 {
            0.0
        } else {
            (plus_di - minus_di).abs() / sum * 100.0
        };
        out[0] = self.adx.next(dx, self.alpha_adx);
        out[1] = plus_di;
        out[2] = minus_di;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `100.20 − 100.10` and `99.10 − 99.00` tie in decimal, 1e-14 apart in
    /// float; the tie is taken, so the move
    /// counts for neither side. Bare `ta.tr` is na on bar 0, so the true range
    /// seeds on bars 1 and 2 (1.2, 0.9), not 0, 1.
    #[test]
    fn a_tie_within_1e_10_moves_neither_side_and_true_range_is_bare() {
        let high = [100.10, 100.20, 100.50];
        let low = [99.10, 99.00, 99.60];
        let close = [99.50, 99.60, 100.0];
        let bars = Bars {
            high: &high,
            low: &low,
            close: &close,
            ..Bars::default()
        };
        let p = Params {
            di_length: 2,
            adx_smoothing: 2,
        };
        let cols = compute(&bars, &close, &p);
        let (plus, minus) = (cols[1][2], cols[2][2]);
        assert!((plus - 100.0 * 0.15 / 1.05).abs() < 1e-9, "{plus}");
        assert_eq!(minus, 0.0);
    }
}
