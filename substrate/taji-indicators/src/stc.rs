//! Schaff Trend Cycle: two factor-smoothed stochastic passes over `ema(fast) − ema(slow)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub fast_length: u32,
    pub slow_length: u32,
    pub cycle_length: u32,
    pub factor: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            fast_length: 23,
            slow_length: 50,
            cycle_length: 10,
            factor: 0.5,
        }
    }
}

pub const OUTPUTS: &[&str] = &["stc"];

/// A factor-smoothed stochastic of its input: `f` keeps its last value on a flat window.
#[derive(Debug)]
struct Pass {
    low: Extreme,
    high: Extreme,
    f: f64,
    smoothed: f64,
}

clone_fields!(Pass {
    low,
    high,
    f,
    smoothed
});

impl Pass {
    fn new(cycle: usize) -> Self {
        Self {
            low: Extreme::lowest(cycle),
            high: Extreme::highest(cycle),
            f: 0.0,
            smoothed: 0.0,
        }
    }

    fn next(&mut self, x: f64, factor: f64) -> f64 {
        let low = self.low.next(x);
        let range = self.high.next(x) - low;
        if range > 0.0 {
            self.f = (x - low) / range * 100.0;
        }
        self.smoothed += factor * (self.f - self.smoothed);
        self.smoothed
    }
}

#[derive(Debug)]
pub struct State {
    fast: Ema,
    slow: Ema,
    first: Pass,
    second: Pass,
    factor: f64,
}

clone_fields!(State {
    fast,
    slow,
    first,
    second,
    factor
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let cycle = p.cycle_length as usize;
        Self {
            fast: Ema::new(p.fast_length as usize),
            slow: Ema::new(p.slow_length as usize),
            first: Pass::new(cycle),
            second: Pass::new(cycle),
            factor: p.factor,
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let macd = self.fast.next(src) - self.slow.next(src);
        let pf = self.first.next(macd, self.factor);
        out[0] = self.second.next(pf, self.factor);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
