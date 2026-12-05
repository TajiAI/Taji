//! Vertical Horizontal Filter: `(highest − lowest) / Σ|Δsrc|` over `length`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Extreme, Sum};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 28 }
    }
}

pub const OUTPUTS: &[&str] = &["vhf"];

#[derive(Debug)]
pub struct State {
    hh: Extreme,
    ll: Extreme,
    change: Change,
    path: Sum,
}

clone_fields!(State {
    hh,
    ll,
    change,
    path
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            hh: Extreme::highest(len),
            ll: Extreme::lowest(len),
            change: Change::new(1),
            path: Sum::new(len),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let (hh, ll) = (self.hh.next(src), self.ll.next(src));
        let denom = self.path.next(self.change.next(src).abs());
        out[0] = if hh.is_finite() && ll.is_finite() && denom.is_finite() && denom != 0.0 {
            (hh - ll) / denom
        } else {
            f64::NAN
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
