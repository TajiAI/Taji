//! DeMarker: `sma(deMax) / (sma(deMax) + sma(deMin))` over high/low; a zero denominator is NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};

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

pub const OUTPUTS: &[&str] = &["dem"];

#[derive(Debug)]
pub struct State {
    first: bool,
    prev_high: f64,
    prev_low: f64,
    max: Sma,
    min: Sma,
}

clone_fields!(State {
    first,
    prev_high,
    prev_low,
    max,
    min
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            first: true,
            prev_high: f64::NAN,
            prev_low: f64::NAN,
            max: Sma::new(len),
            min: Sma::new(len),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        // Bar 0 has no prior bar: both sides are 0, not na.
        let (de_max, de_min) = if self.first {
            (0.0, 0.0)
        } else {
            let up = bar.high - self.prev_high;
            let dn = self.prev_low - bar.low;
            (up.max(0.0), dn.max(0.0))
        };
        self.first = false;
        self.prev_high = bar.high;
        self.prev_low = bar.low;
        let smax = self.max.next(de_max);
        let denom = smax + self.min.next(de_min);
        out[0] = if smax.is_nan() || denom == 0.0 {
            f64::NAN
        } else {
            smax / denom
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
