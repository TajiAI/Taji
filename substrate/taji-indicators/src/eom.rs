//! Ease of Movement: `sma(divisor·Δhl2·(high − low)/volume, length)`; a zero-volume bar's term is na, which the sma carries.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Change;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub divisor: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 14,
            divisor: 10_000,
        }
    }
}

pub const OUTPUTS: &[&str] = &["eom"];

#[derive(Debug)]
pub struct State {
    divisor: f64,
    change: Change,
    sma: stream::Sma,
}

clone_fields!(State {
    divisor,
    change,
    sma
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            divisor: f64::from(p.divisor),
            change: Change::new(1),
            sma: stream::Sma::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let chg = self.change.next((bar.high + bar.low) / 2.0);
        out[0] = self
            .sma
            .next(self.divisor * chg * (bar.high - bar.low) / bar.volume);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
