//! Relative vigor index: `Σ swma(close − open) / Σ swma(high − low)` over `length`, and its SWMA signal.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Sum, Swma};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 10 }
    }
}

pub const OUTPUTS: &[&str] = &["rvgi", "signal"];

#[derive(Debug)]
pub struct State {
    body: Swma,
    span: Swma,
    num: Sum,
    den: Sum,
    signal: Swma,
}

clone_fields!(State {
    body,
    span,
    num,
    den,
    signal
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            body: Swma::new(),
            span: Swma::new(),
            num: Sum::new(length),
            den: Sum::new(length),
            signal: Swma::new(),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let num = self.num.next(self.body.next(bar.close - bar.open));
        let den = self.den.next(self.span.next(bar.high - bar.low));
        out[0] = if den == 0.0 { f64::NAN } else { num / den };
        out[1] = self.signal.next(out[0]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
