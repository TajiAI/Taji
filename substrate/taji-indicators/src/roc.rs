//! `ta.roc`: `100·(src[i] − src[i−length]) / src[i−length]`, NaN on a zero base.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Roc;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 9 }
    }
}

pub const OUTPUTS: &[&str] = &["roc"];

#[derive(Debug)]
pub struct State(Roc);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(Roc::new(p.length as usize))
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.0.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
