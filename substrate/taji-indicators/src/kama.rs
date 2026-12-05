//! Kaufman's adaptive moving average: an EWMA whose alpha is `(er·(fast α − slow α) + slow α)²`, `er` the efficiency ratio.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Sum};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub er_length: u32,
    pub fast_length: u32,
    pub slow_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            er_length: 10,
            fast_length: 2,
            slow_length: 30,
        }
    }
}

pub const OUTPUTS: &[&str] = &["kama"];

#[derive(Debug)]
pub struct State {
    moved: Change,
    step: Change,
    path: Sum,
    fast: f64,
    slow: f64,
    prev: f64,
}

clone_fields!(State {
    moved,
    step,
    path,
    fast,
    slow,
    prev
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.er_length as usize;
        Self {
            moved: Change::new(len),
            step: Change::new(1),
            path: Sum::new(len),
            fast: 2.0 / (f64::from(p.fast_length) + 1.0),
            slow: 2.0 / (f64::from(p.slow_length) + 1.0),
            prev: f64::NAN,
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let moved = self.moved.next(src);
        let path = self.path.next(self.step.next(src).abs());
        let er = if path == 0.0 { 0.0 } else { moved.abs() / path };
        let alpha = (er * (self.fast - self.slow) + self.slow).powi(2);
        // `nz(result[1], source)`: the first finite alpha starts at the source.
        let base = if self.prev.is_nan() { src } else { self.prev };
        self.prev = alpha * src + (1.0 - alpha) * base;
        out[0] = self.prev;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
