//! `ta.stoch` of `ta.rsi`: `%K = sma(stoch(rsi), smooth_k)`, `%D = sma(%K, smooth_d)`; the stochastic of a window holding one RSI value is na (0/0).

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub smooth_k: u32,
    pub smooth_d: u32,
    pub length_rsi: u32,
    pub length_stoch: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            smooth_k: 3,
            smooth_d: 3,
            length_rsi: 14,
            length_stoch: 14,
        }
    }
}

pub const OUTPUTS: &[&str] = &["k", "d"];

/// `Extreme` counts na bars toward its warm-up but holds only finite values, so the first windows are partial.
#[derive(Debug)]
pub struct State {
    rsi: stream::Rsi,
    high: Extreme,
    low: Extreme,
    k: stream::Sma,
    d: stream::Sma,
}

clone_fields!(State {
    rsi,
    high,
    low,
    k,
    d
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length_stoch = p.length_stoch as usize;
        Self {
            rsi: stream::Rsi::new(p.length_rsi as usize),
            high: Extreme::highest(length_stoch),
            low: Extreme::lowest(length_stoch),
            k: stream::Sma::new(p.smooth_k as usize),
            d: stream::Sma::new(p.smooth_d as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let rsi = self.rsi.next(src);
        let (hh, ll) = (self.high.next(rsi), self.low.next(rsi));
        let range = hh - ll;
        let stoch = if range == 0.0 {
            f64::NAN
        } else {
            100.0 * (rsi - ll) / range
        };
        out[0] = self.k.next(stoch);
        out[1] = self.d.next(out[0]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
