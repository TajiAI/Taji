//! Bollinger Band Width: `2·std_dev·σ / sma × 100`, a zero mean NaN, with its `expansion_length`-bar highest and `contraction_length`-bar lowest.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::{Extreme, Stdev};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
    pub std_dev: f64,
    pub expansion_length: u32,
    pub contraction_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 20,
            std_dev: 2.0,
            expansion_length: 125,
            contraction_length: 125,
        }
    }
}

pub const OUTPUTS: &[&str] = &["bbw", "expansion", "contraction"];

#[derive(Debug)]
pub struct State {
    mean: Sma,
    sd: Stdev,
    std_dev: f64,
    highest: Extreme,
    lowest: Extreme,
}

clone_fields!(State {
    mean,
    sd,
    std_dev,
    highest,
    lowest
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let period = p.period as usize;
        Self {
            mean: Sma::new(period),
            sd: Stdev::new(period),
            std_dev: p.std_dev,
            highest: Extreme::highest(p.expansion_length as usize),
            lowest: Extreme::lowest(p.contraction_length as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let mean = self.mean.next(src);
        let bbw = 2.0 * self.std_dev * self.sd.next(src) / mean * 100.0;
        out[0] = bbw;
        out[1] = self.highest.next(bbw);
        out[2] = self.lowest.next(bbw);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
