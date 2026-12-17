//! SMI ergodic oscillator: the SMI ergodic indicator less its signal.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smi_ergodic;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub long_length: u32,
    pub short_length: u32,
    pub signal_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            long_length: 20,
            short_length: 5,
            signal_length: 5,
        }
    }
}

pub const OUTPUTS: &[&str] = &["osc"];

#[derive(Debug)]
pub struct State(smi_ergodic::State);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(smi_ergodic::State::new(&smi_ergodic::Params {
            long_length: p.long_length,
            short_length: p.short_length,
            signal_length: p.signal_length,
        }))
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let mut ergodic = [f64::NAN; 2];
        self.0.next(bar, src, &mut ergodic);
        out[0] = ergodic[0] - ergodic[1];
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
