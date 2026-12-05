//! Coppock Curve: `wma(roc(src, long_roc) + roc(src, short_roc), wma_length)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Roc, Wma};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub wma_length: u32,
    pub long_roc: u32,
    pub short_roc: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            wma_length: 10,
            long_roc: 14,
            short_roc: 11,
        }
    }
}

pub const OUTPUTS: &[&str] = &["coppock"];

#[derive(Debug)]
pub struct State {
    long: Roc,
    short: Roc,
    wma: Wma,
}

clone_fields!(State { long, short, wma });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            long: Roc::new(p.long_roc as usize),
            short: Roc::new(p.short_roc as usize),
            wma: Wma::new(p.wma_length as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let sum = self.long.next(src) + self.short.next(src);
        out[0] = self.wma.next(sum);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
