//! Sentiment Zone Oscillator: `100·tema(±1 by the close's direction, length) / length`.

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

pub const OUTPUTS: &[&str] = &["szo"];

/// `tema` is `3·e1 − 3·e2 + e3`, each `e` an EMA of the last.
#[derive(Debug)]
pub struct State {
    length: f64,
    prev: f64,
    e1: Ema,
    e2: Ema,
    e3: Ema,
}

clone_fields!(State {
    length,
    prev,
    e1,
    e2,
    e3
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            length: f64::from(p.length),
            prev: f64::NAN,
            e1: Ema::new(len),
            e2: Ema::new(len),
            e3: Ema::new(len),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        // `close > close[1]` is false at bar 0.
        let prev = std::mem::replace(&mut self.prev, src);
        let r = if src > prev { 1.0 } else { -1.0 };
        let e1 = self.e1.next(r);
        let e2 = self.e2.next(e1);
        let e3 = self.e3.next(e2);
        out[0] = 100.0 * (3.0 * e1 - 3.0 * e2 + e3) / self.length;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
