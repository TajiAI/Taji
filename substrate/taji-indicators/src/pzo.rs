//! Price Zone Oscillator: `100·ema(±close, length) / ema(close, length)`, signed by the close's direction.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};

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

pub const OUTPUTS: &[&str] = &["pzo"];

#[derive(Debug)]
pub struct State {
    prev: f64,
    signed: Ema,
    total: Ema,
}

clone_fields!(State {
    prev,
    signed,
    total
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            prev: f64::NAN,
            signed: Ema::new(p.length as usize),
            total: Ema::new(p.length as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        // `close > close[1]` is false at bar 0.
        let prev = std::mem::replace(&mut self.prev, src);
        let cp = self.signed.next(if src > prev { src } else { -src });
        let tc = self.total.next(src);
        out[0] = if tc == 0.0 || !tc.is_finite() {
            f64::NAN
        } else {
            100.0 * cp / tc
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
