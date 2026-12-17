//! Pullback to a rising MA: the verdict (1, 0, NaN in warm-up) and its three terms in percent.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::Roc;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub ma_period: u32,
    pub trend_bars: u32,
    pub touch_pct: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            ma_period: 20,
            trend_bars: 5,
            touch_pct: 0.5,
        }
    }
}

pub const OUTPUTS: &[&str] = &[
    "verdict",
    "ma_slope_pct",
    "low_vs_ma_pct",
    "close_vs_ma_pct",
];

#[derive(Debug)]
pub struct State {
    ma: Sma,
    slope: Roc,
    touch_pct: f64,
}

clone_fields!(State {
    ma,
    slope,
    touch_pct
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            ma: Sma::new(p.ma_period as usize),
            slope: Roc::new(p.trend_bars as usize),
            touch_pct: p.touch_pct,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let ma = self.ma.next(src);
        let slope = self.slope.next(ma);
        let low_vs = 100.0 * (bar.low - ma) / ma;
        let close_vs = 100.0 * (src - ma) / ma;
        out[0] = if slope.is_nan() || low_vs.is_nan() || close_vs.is_nan() {
            f64::NAN
        } else if slope > 0.0 && low_vs <= self.touch_pct && close_vs > 0.0 {
            1.0
        } else {
            0.0
        };
        out[1] = slope;
        out[2] = low_vs;
        out[3] = close_vs;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
