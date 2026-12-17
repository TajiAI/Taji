//! Donchian Channels over high/low: `upper = highest(high)`, `lower = lowest(low)`, `basis` their midpoint.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { period: 20 }
    }
}

pub const OUTPUTS: &[&str] = &["basis", "upper", "lower"];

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
        Self {
            high: Extreme::highest(p.period as usize),
            low: Extreme::lowest(p.period as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (upper, lower) = (self.high.next(bar.high), self.low.next(bar.low));
        out[0] = (upper + lower) / 2.0;
        out[1] = upper;
        out[2] = lower;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
