//! DecisionPoint Price Momentum Oscillator: `10·ewma(ewma(roc1, 2/length1), 2/length2)`, its signal an EWMA of `2/(signal_length + 1)`; each seeded with its first value.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Ewma, Roc, Seed};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length1: u32,
    pub length2: u32,
    pub signal_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length1: 35,
            length2: 20,
            signal_length: 10,
        }
    }
}

pub const OUTPUTS: &[&str] = &["pmo", "signal"];

#[derive(Debug)]
pub struct State {
    roc: Roc,
    roc_ma: Ewma,
    pmo: Ewma,
    signal: Ewma,
    alpha: [f64; 3],
}

clone_fields!(State {
    roc,
    roc_ma,
    pmo,
    signal,
    alpha
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            roc: Roc::new(1),
            roc_ma: Ewma::new(Seed::Sma(1)),
            pmo: Ewma::new(Seed::Sma(1)),
            signal: Ewma::new(Seed::Sma(1)),
            alpha: [p.length1, p.length2, p.signal_length + 1].map(|n| 2.0 / f64::from(n)),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let roc_ma = self.roc_ma.next(self.roc.next(src), self.alpha[0]);
        let pmo = self.pmo.next(roc_ma * 10.0, self.alpha[1]);
        out.copy_from_slice(&[pmo, self.signal.next(pmo, self.alpha[2])]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
