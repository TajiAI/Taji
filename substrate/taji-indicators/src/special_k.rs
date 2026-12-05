//! Pring's Special K: twelve weighted `sma(roc(src, r), s)` terms summed, and `sma(sma(·, signal_length1), signal_length2)` of it.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::Roc;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub signal_length1: u32,
    pub signal_length2: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            signal_length1: 100,
            signal_length2: 100,
        }
    }
}

pub const OUTPUTS: &[&str] = &["special_k", "signal"];

#[derive(Debug)]
pub struct State {
    terms: Vec<Term>,
    signal: Sma,
    signal_of_signal: Sma,
}

#[derive(Debug)]
struct Term {
    roc: Roc,
    sma: Sma,
    weight: f64,
}

clone_fields!(Term { roc, sma, weight });
clone_fields!(State {
    terms,
    signal,
    signal_of_signal
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            terms: SK_TERMS
                .iter()
                .map(|&(r, s, weight)| Term {
                    roc: Roc::new(r),
                    sma: Sma::new(s),
                    weight,
                })
                .collect(),
            signal: Sma::new(p.signal_length1 as usize),
            signal_of_signal: Sma::new(p.signal_length2 as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let mut special_k = 0.0;
        for t in &mut self.terms {
            // A term still warming up makes the bar NaN, as `+=`.
            special_k += t.weight * t.sma.next(t.roc.next(src));
        }
        let signal = self.signal_of_signal.next(self.signal.next(special_k));
        out.copy_from_slice(&[special_k, signal]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

/// `(roc_period, sma_period, weight)`: Pring's 12 terms (StockCharts ChartSchool).
const SK_TERMS: [(usize, usize, f64); 12] = [
    (10, 10, 1.0),
    (15, 10, 2.0),
    (20, 10, 3.0),
    (30, 15, 4.0),
    (40, 50, 1.0),
    (65, 65, 2.0),
    (75, 75, 3.0),
    (100, 100, 4.0),
    (195, 130, 1.0),
    (265, 130, 2.0),
    (390, 130, 3.0),
    (530, 195, 4.0),
];
