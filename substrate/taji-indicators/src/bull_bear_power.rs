//! Bull bear power: `(high − ema(close)) + (low − ema(close))`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 13 }
    }
}

pub const OUTPUTS: &[&str] = &["bbp"];

#[derive(Debug)]
pub struct State(Ema);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(Ema::new(p.length as usize))
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let e = self.0.next(bar.close);
        out[0] = (bar.high - e) + (bar.low - e);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
