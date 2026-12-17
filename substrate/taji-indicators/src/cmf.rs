//! Chaikin money flow: `Σ money-flow volume / Σ volume` over `length`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::accdist::money_flow_volume;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Sum;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 20 }
    }
}

pub const OUTPUTS: &[&str] = &["cmf"];

#[derive(Debug)]
pub struct State {
    flow: Sum,
    volume: Sum,
}

clone_fields!(State { flow, volume });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            flow: Sum::new(p.length as usize),
            volume: Sum::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (m, v) = (
            self.flow.next(money_flow_volume(bar)),
            self.volume.next(bar.volume),
        );
        out[0] = if v == 0.0 { f64::NAN } else { m / v };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
