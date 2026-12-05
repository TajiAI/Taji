//! Stochastic momentum index: `200·ema²(close − range mid) / ema²(range)` over the `k_length` high–low range, and its EMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub k_length: u32,
    pub d_length: u32,
    pub ema_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            k_length: 10,
            d_length: 3,
            ema_length: 3,
        }
    }
}

pub const OUTPUTS: &[&str] = &["smi", "ema"];

#[derive(Debug)]
pub struct State {
    highest: Extreme,
    lowest: Extreme,
    rel1: Ema,
    rel2: Ema,
    range1: Ema,
    range2: Ema,
    line: Ema,
}

clone_fields!(State {
    highest,
    lowest,
    rel1,
    rel2,
    range1,
    range2,
    line
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let k = p.k_length as usize;
        let d = p.d_length as usize;
        Self {
            highest: Extreme::highest(k),
            lowest: Extreme::lowest(k),
            rel1: Ema::new(d),
            rel2: Ema::new(d),
            range1: Ema::new(d),
            range2: Ema::new(d),
            line: Ema::new(p.ema_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (hh, ll) = (self.highest.next(bar.high), self.lowest.next(bar.low));
        let num = self.rel2.next(self.rel1.next(bar.close - (hh + ll) / 2.0));
        let den = self.range2.next(self.range1.next(hh - ll));
        let smi = if den == 0.0 {
            f64::NAN
        } else {
            200.0 * num / den
        };
        out.copy_from_slice(&[smi, self.line.next(smi)]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
