//! `ta.mfi`: `100 − 100/(1 + Σ up-flow / Σ down-flow)` of hlc3·volume over `length`; no down-flow is 100.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Sum;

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

pub const OUTPUTS: &[&str] = &["mfi"];

#[derive(Debug)]
pub struct State {
    tp: f64,
    up: Sum,
    down: Sum,
}

clone_fields!(State { tp, up, down });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            tp: f64::NAN,
            up: Sum::new(p.length as usize),
            down: Sum::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let tp = (bar.high + bar.low + bar.close) / 3.0;
        let change = tp - std::mem::replace(&mut self.tp, tp);
        let rmf = bar.volume * tp;
        // The na condition takes the else arm: bar 0 is `rmf` in both.
        let up = if change <= 0.0 { 0.0 } else { rmf };
        let down = if change >= 0.0 { 0.0 } else { rmf };
        // math.sum's `len` cancels in the ratio.
        let (up, down) = (self.up.next(up), self.down.next(down));
        out[0] = if up.is_nan() || down.is_nan() {
            f64::NAN
        } else if down == 0.0 {
            100.0
        } else {
            100.0 - 100.0 / (1.0 + up / down)
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
