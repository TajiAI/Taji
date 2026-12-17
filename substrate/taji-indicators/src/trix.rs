//! TRIX: `10000 · ta.change` of the triple EMA of `ln(src)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Ma};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 18 }
    }
}

pub const OUTPUTS: &[&str] = &["trix"];

#[derive(Debug)]
pub struct State {
    m1: Ma,
    m2: Ma,
    m3: Ma,
    change: Change,
}

clone_fields!(State { m1, m2, m3, change });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            m1: Ma::new("ema", len),
            m2: Ma::new("ema", len),
            m3: Ma::new("ema", len),
            change: Change::new(1),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let e3 = self.m3.next(
            self.m2
                .next(self.m1.next(libm::log(src), f64::NAN), f64::NAN),
            f64::NAN,
        );
        out[0] = 10000.0 * self.change.next(e3);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
