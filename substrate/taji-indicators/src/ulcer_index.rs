//! Ulcer Index: `sqrt(sma((100·(src − highest(src)) / highest(src))², length))`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 14 }
    }
}

pub const OUTPUTS: &[&str] = &["ulcer_index"];

#[derive(Debug)]
pub struct State {
    high: Extreme,
    mean: Sma,
}

clone_fields!(State { high, mean });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            high: Extreme::highest(p.length as usize),
            mean: Sma::new(p.length as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let hh = self.high.next(src);
        let pct_dd_sq = if hh.is_finite() && hh != 0.0 {
            let dd = 100.0 * (src - hh) / hh;
            dd * dd
        } else {
            f64::NAN
        };
        out[0] = self.mean.next(pct_dd_sq).sqrt();
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
