//! `ta.stdev`: the population deviation (divisor `period`) of `src`'s last `period` bars,
//! Bollinger's band width.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self { period: 20 }
    }
}

pub const OUTPUTS: &[&str] = &["stdev"];

#[derive(Debug)]
pub struct State(ta::Stdev);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(ta::Stdev::new(p.period))
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.0.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
