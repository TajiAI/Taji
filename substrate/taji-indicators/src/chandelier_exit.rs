//! Chandelier exit: `highest(high, length) − mult·atr(atr_length)` and `lowest(low, length) + mult·atr(atr_length)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Atr, Extreme};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub atr_length: u32,
    pub atr_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 22,
            atr_length: 22,
            atr_mult: 3.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["long_exit", "short_exit"];

#[derive(Debug)]
pub struct State {
    mult: f64,
    atr: Atr,
    high: Extreme,
    low: Extreme,
}

clone_fields!(State {
    mult,
    atr,
    high,
    low
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            mult: p.atr_mult,
            atr: Atr::new(p.atr_length as usize),
            high: Extreme::highest(p.length as usize),
            low: Extreme::lowest(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let range = self.atr.next(bar.high, bar.low, bar.close);
        out[0] = self.high.next(bar.high) - self.mult * range;
        out[1] = self.low.next(bar.low) + self.mult * range;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
