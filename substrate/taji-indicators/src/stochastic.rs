//! `ta.stoch`: `%K = sma(100·(close − lowest(low)) / (highest(high) − lowest(low)), smooth_k)`, `%D = sma(%K, d_length)`; a flat window's raw value is na, which `%K`'s sma carries.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub k_length: u32,
    pub smooth_k: u32,
    pub d_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            k_length: 14,
            smooth_k: 1,
            d_length: 3,
        }
    }
}

pub const OUTPUTS: &[&str] = &["k", "d"];

#[derive(Debug)]
pub struct State {
    high: Extreme,
    low: Extreme,
    k: stream::Sma,
    d: stream::Sma,
}

clone_fields!(State { high, low, k, d });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let k_length = p.k_length as usize;
        Self {
            high: Extreme::highest(k_length),
            low: Extreme::lowest(k_length),
            k: stream::Sma::new(p.smooth_k as usize),
            d: stream::Sma::new(p.d_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (hh, ll) = (self.high.next(bar.high), self.low.next(bar.low));
        let range = hh - ll;
        let raw = if range == 0.0 {
            f64::NAN
        } else {
            100.0 * (bar.close - ll) / range
        };
        out[0] = self.k.next(raw);
        out[1] = self.d.next(out[0]);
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
    fn a_flat_window_carries_k_and_d_takes_it() {
        let mut s = State::new(&Params {
            k_length: 2,
            smooth_k: 1,
            d_length: 2,
        });
        let mut out = [0.0; 2];
        let bars = [
            (10.0, 8.0, 9.0),
            (12.0, 9.0, 11.0),
            (11.0, 10.0, 10.5),
            (10.5, 10.0, 10.25),
            (10.5, 10.5, 10.5),
            (10.5, 10.5, 10.5),
        ];
        let (mut k, mut d) = (Vec::new(), Vec::new());
        for (high, low, close) in bars {
            let bar = Bar {
                high,
                low,
                close,
                ..Bar::default()
            };
            s.next(&bar, close, &mut out);
            k.push(out[0]);
            d.push(out[1]);
        }
        let n = f64::NAN;
        // x/0 is na and `ta.sma` carries over an na bar, so the
        // flat last window repeats K = 100, which D then averages in.
        crate::stream::testkit::close("k", &k, &[n, 75.0, 50.0, 25.0, 100.0, 100.0]);
        crate::stream::testkit::close("d", &d, &[n, n, 62.5, 37.5, 62.5, 100.0]);
    }
}
