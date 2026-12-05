//! Elder's force index: `ema(Δclose·volume, length)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Change;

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

pub const OUTPUTS: &[&str] = &["efi"];

#[derive(Debug)]
pub struct State {
    change: Change,
    ema: stream::Ema,
}

clone_fields!(State { change, ema });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            change: Change::new(1),
            ema: stream::Ema::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = self.ema.next(self.change.next(bar.close) * bar.volume);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
