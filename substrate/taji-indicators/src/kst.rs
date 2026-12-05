//! Know sure thing: `Σ k·sma(roc(close, roc_k), sma_k)` for k = 1..4, and its SMA signal.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::Roc;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub roc_length1: u32,
    pub roc_length2: u32,
    pub roc_length3: u32,
    pub roc_length4: u32,
    pub sma_length1: u32,
    pub sma_length2: u32,
    pub sma_length3: u32,
    pub sma_length4: u32,
    pub signal_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            roc_length1: 10,
            roc_length2: 15,
            roc_length3: 20,
            roc_length4: 30,
            sma_length1: 10,
            sma_length2: 10,
            sma_length3: 10,
            sma_length4: 15,
            signal_length: 9,
        }
    }
}

pub const OUTPUTS: &[&str] = &["kst", "signal"];

#[derive(Debug)]
pub struct State {
    terms: Vec<Term>,
    signal: Sma,
}

#[derive(Debug)]
struct Term {
    roc: Roc,
    sma: Sma,
}

clone_fields!(Term { roc, sma });
clone_fields!(State { terms, signal });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let term = |r: u32, s: u32| Term {
            roc: Roc::new(r as usize),
            sma: Sma::new(s as usize),
        };
        Self {
            terms: vec![
                term(p.roc_length1, p.sma_length1),
                term(p.roc_length2, p.sma_length2),
                term(p.roc_length3, p.sma_length3),
                term(p.roc_length4, p.sma_length4),
            ],
            signal: Sma::new(p.signal_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let mut t = [f64::NAN; 4];
        for (v, term) in t.iter_mut().zip(&mut self.terms) {
            *v = term.sma.next(term.roc.next(bar.close));
        }
        let kst = t[0] + 2.0 * t[1] + 3.0 * t[2] + 4.0 * t[3];
        out.copy_from_slice(&[kst, self.signal.next(kst)]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
