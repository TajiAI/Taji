//! `ta.wpr`: `(close − highest(high)) / (highest(high) − lowest(low)) · 100`; a flat window is NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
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

pub const OUTPUTS: &[&str] = &["wpr"];

#[derive(Debug)]
pub struct State {
    high: Extreme,
    low: Extreme,
}

clone_fields!(State { high, low });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            high: Extreme::highest(length),
            low: Extreme::lowest(length),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let (hh, ll) = (self.high.next(bar.high), self.low.next(bar.low));
        let range = hh - ll;
        out[0] = if range == 0.0 {
            f64::NAN
        } else {
            100.0 * (src - hh) / range
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
