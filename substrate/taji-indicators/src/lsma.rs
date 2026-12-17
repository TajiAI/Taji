//! Least squares moving average: `ta.linreg(src, length, offset)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub offset: i32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 25,
            offset: 0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["lsma"];

#[derive(Debug)]
pub struct State(ta::Linreg);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(ta::Linreg::new(p.length as usize, i64::from(p.offset)))
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.0.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
