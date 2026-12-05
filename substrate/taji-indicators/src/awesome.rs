//! Awesome Oscillator: `sma(src, 5) − sma(src, 34)` over `hl2`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["ao"];

#[derive(Debug)]
pub struct State {
    fast: Sma,
    slow: Sma,
}

clone_fields!(State { fast, slow });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_p: &Params) -> Self {
        Self {
            fast: Sma::new(5),
            slow: Sma::new(34),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.fast.next(src) - self.slow.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
