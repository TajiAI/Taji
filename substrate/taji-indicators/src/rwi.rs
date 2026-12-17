//! Random Walk Index: the max over `n` in `2..=length` of `(high − low[n]) / (atr(n)·√n)` and `(high[n] − low) / (atr(n)·√n)`; NaN before bar `length`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Ewma, Seed, Tr};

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

pub const OUTPUTS: &[&str] = &["rwi_high", "rwi_low"];

/// `atr(k)` for each `k` in `2..=length` shares one true range; `highs` and
/// `lows` hold the last `length + 1` bars as rings.
#[derive(Debug)]
pub struct State {
    index: usize,
    length: usize,
    tr: Tr,
    atr: Vec<Ewma>,
    highs: Vec<f64>,
    lows: Vec<f64>,
}

clone_fields!(State {
    index,
    length,
    tr,
    atr,
    highs,
    lows
});

impl State {
    /// The ring value `k` bars before the newest (`k <= length`).
    fn back(&self, ring: &[f64], k: usize) -> f64 {
        ring[(self.index - k) % ring.len()]
    }
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            index: 0,
            length,
            tr: Tr::new(true),
            atr: (2..=length).map(|k| Ewma::new(Seed::Sma(k))).collect(),
            highs: vec![f64::NAN; length + 1],
            lows: vec![f64::NAN; length + 1],
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let slot = self.index % self.highs.len();
        self.highs[slot] = bar.high;
        self.lows[slot] = bar.low;
        let tr = self.tr.next(bar.high, bar.low, bar.close);
        let ready = self.index >= self.length;
        let (mut best_high, mut best_low) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (idx, k) in (2..=self.length).enumerate() {
            let a = self.atr[idx].next(tr, 1.0 / k as f64);
            if !ready || !a.is_finite() || a == 0.0 {
                continue;
            }
            let denom = a * (k as f64).sqrt();
            let vh = (bar.high - self.back(&self.lows, k)) / denom;
            let vl = (self.back(&self.highs, k) - bar.low) / denom;
            if vh.is_finite() {
                best_high = best_high.max(vh);
            }
            if vl.is_finite() {
                best_low = best_low.max(vl);
            }
        }
        self.index += 1;
        let finite = |v: f64| if v.is_finite() { v } else { f64::NAN };
        out[0] = finite(best_high);
        out[1] = finite(best_low);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
