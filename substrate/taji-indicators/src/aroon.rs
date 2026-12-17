//! `ta.aroon`: `100·(bars since the high + length) / length` over `length + 1` bars, and the same of the low.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::ExtremeBars;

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

pub const OUTPUTS: &[&str] = &["up", "down"];

#[derive(Debug)]
pub struct State {
    length: f64,
    high: ExtremeBars,
    low: ExtremeBars,
}

clone_fields!(State { length, high, low });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            length: f64::from(p.length),
            high: ExtremeBars::highest(len + 1),
            low: ExtremeBars::lowest(len + 1),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = 100.0 * (self.high.next(bar.high) + self.length) / self.length;
        out[1] = 100.0 * (self.low.next(bar.low) + self.length) / self.length;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
