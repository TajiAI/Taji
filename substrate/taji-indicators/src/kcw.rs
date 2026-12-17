//! Keltner Channel Width: `2·mult·range / basis` over [`keltner::BasisRange`].

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::keltner::BasisRange;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
    pub mult: f64,
    pub use_true_range: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 20,
            mult: 2.0,
            use_true_range: true,
        }
    }
}

pub const OUTPUTS: &[&str] = &["kcw"];

#[derive(Debug)]
pub struct State {
    inner: BasisRange,
    mult: f64,
}

clone_fields!(State { inner, mult });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            inner: BasisRange::new(p.period, p.use_true_range),
            mult: p.mult,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (basis, range) = self.inner.next(bar);
        out[0] = 2.0 * self.mult * range / basis;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_first_valid_at_period_minus_one() {
        let high: Vec<f64> = (0..30).map(|i| 11.0 + f64::from(i % 4)).collect();
        let low: Vec<f64> = high.iter().map(|h| h - 2.0).collect();
        let close: Vec<f64> = high.iter().map(|h| h - 1.0).collect();
        let bars = Bars {
            high: &high,
            low: &low,
            close: &close,
            ..Bars::default()
        };
        for use_true_range in [true, false] {
            let p = Params {
                use_true_range,
                ..Params::default()
            };
            let kcw = &compute(&bars, &close, &p)[0];
            assert_eq!(kcw.iter().position(|v| v.is_finite()), Some(19));
        }
    }
}
