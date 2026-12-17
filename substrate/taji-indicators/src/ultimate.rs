//! Ultimate Oscillator: `100·(4·avg(fast) + 2·avg(mid) + avg(slow)) / 7`, `avg` the window's Σ buying pressure / Σ true range.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Sum;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub fast: u32,
    pub mid: u32,
    pub slow: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            fast: 7,
            mid: 14,
            slow: 28,
        }
    }
}

pub const OUTPUTS: &[&str] = &["uo"];

#[derive(Debug)]
pub struct State {
    index: usize,
    longest: usize,
    prev_close: f64,
    bp: [Sum; 3],
    tr: [Sum; 3],
}

clone_fields!(State {
    index,
    longest,
    prev_close,
    bp,
    tr
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let n = [p.fast as usize, p.mid as usize, p.slow as usize];
        Self {
            index: 0,
            longest: n[0].max(n[1]).max(n[2]),
            prev_close: f64::NAN,
            bp: n.map(Sum::new),
            tr: n.map(Sum::new),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        // Both brackets use the prior close; bar 0 has none and adds nothing.
        let (bp, tr) = if self.index == 0 {
            (0.0, 0.0)
        } else {
            let low = bar.low.min(self.prev_close);
            (bar.close - low, bar.high.max(self.prev_close) - low)
        };
        self.prev_close = bar.close;
        // A ratio of sums, na on a flat true-range window.
        let mut avg = [0.0; 3];
        for (a, (b, t)) in avg.iter_mut().zip(self.bp.iter_mut().zip(&mut self.tr)) {
            let (sum_bp, sum_tr) = (b.next(bp), t.next(tr));
            *a = if sum_tr == 0.0 {
                f64::NAN
            } else {
                sum_bp / sum_tr
            };
        }
        out[0] = if self.index < self.longest {
            f64::NAN
        } else {
            100.0 * (4.0 * avg[0] + 2.0 * avg[1] + avg[2]) / 7.0
        };
        self.index += 1;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
