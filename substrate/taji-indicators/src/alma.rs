//! `ta.alma`: Gaussian-weighted window, `m = offset·(window−1)`, `s = window/sigma`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub window: u32,
    pub offset: f64,
    pub sigma: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            window: 9,
            offset: 0.85,
            sigma: 6.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["alma"];

#[derive(Debug)]
pub struct State(ta::Alma);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(ta::Alma::new(p.window as usize, p.offset, p.sigma))
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.0.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
