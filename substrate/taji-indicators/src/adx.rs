//! Average directional index: the ADX line of [`adx_dmi`](crate::adx_dmi) alone.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::adx_dmi;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub adx_smoothing: u32,
    pub di_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            adx_smoothing: 14,
            di_length: 14,
        }
    }
}

pub const OUTPUTS: &[&str] = &["adx"];

#[derive(Debug)]
pub struct State(adx_dmi::State);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(adx_dmi::State::new(&adx_dmi::Params {
            di_length: p.di_length,
            adx_smoothing: p.adx_smoothing,
        }))
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let mut dmi = [f64::NAN; 3];
        self.0.next(bar, src, &mut dmi);
        out[0] = dmi[0];
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
