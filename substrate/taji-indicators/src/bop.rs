//! Balance of power: `(close − open)/(high − low)`, NaN on a flat bar.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["bop"];

#[derive(Clone, Debug)]
pub struct State;

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_p: &Params) -> Self {
        Self
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let range = bar.high - bar.low;
        out[0] = if range == 0.0 {
            f64::NAN
        } else {
            (bar.close - bar.open) / range
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
