//! Vortex: `Σ|high − low[1]| / Σtr` and `Σ|low − high[1]| / Σtr` over `length`; a zero Σtr is NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Sum, Tr};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 14 }
    }
}

pub const OUTPUTS: &[&str] = &["vi_plus", "vi_minus"];

#[derive(Debug)]
pub struct State {
    prev_high: f64,
    prev_low: f64,
    tr: Tr,
    range: Sum,
    plus: Sum,
    minus: Sum,
}

clone_fields!(State {
    prev_high,
    prev_low,
    tr,
    range,
    plus,
    minus
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            prev_high: f64::NAN,
            prev_low: f64::NAN,
            tr: Tr::new(false),
            range: Sum::new(len),
            plus: Sum::new(len),
            minus: Sum::new(len),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        // Bar 0 has no prior bar, so its movements are na (as is bare `tr`).
        let vm_plus = (bar.high - self.prev_low).abs();
        let vm_minus = (bar.low - self.prev_high).abs();
        self.prev_high = bar.high;
        self.prev_low = bar.low;
        let range = self.range.next(self.tr.next(bar.high, bar.low, bar.close));
        let (plus, minus) = (self.plus.next(vm_plus), self.minus.next(vm_minus));
        let ratio = |s: f64| if range == 0.0 { f64::NAN } else { s / range };
        out[0] = ratio(plus);
        out[1] = ratio(minus);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
