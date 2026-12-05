//! Aroon oscillator: Aroon up − Aroon down ([`aroon`](crate::aroon)).

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::aroon;
use crate::stream::{self, Bar, Stream, clone_fields};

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

pub const OUTPUTS: &[&str] = &["osc"];

#[derive(Debug)]
pub struct State(aroon::State);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(aroon::State::new(&aroon::Params { length: p.length }))
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let mut aroon = [f64::NAN; 2];
        self.0.next(bar, src, &mut aroon);
        out[0] = aroon[0] - aroon[1];
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
