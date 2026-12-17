//! Woodies CCI: the CCI of close over 14 bars as a histogram and a line, and the turbo CCI over 6.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::cci;
use crate::smoothing::MaType;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub turbo_length: u32,
    pub cci_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            turbo_length: 6,
            cci_length: 14,
        }
    }
}

pub const OUTPUTS: &[&str] = &["hist", "turbo", "cci"];

#[derive(Debug)]
pub struct State {
    cci: cci::State,
    turbo: cci::State,
}

clone_fields!(State { cci, turbo });

fn of(state: &mut cci::State, bar: &Bar) -> f64 {
    let mut out = [f64::NAN; cci::OUTPUTS.len()];
    state.next(bar, bar.close, &mut out);
    out[0]
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let state = |length| {
            cci::State::new(&cci::Params {
                length,
                ma_type: MaType::None,
                ..cci::Params::default()
            })
        };
        Self {
            cci: state(p.cci_length),
            turbo: state(p.turbo_length),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let cci = of(&mut self.cci, bar);
        out[0] = cci;
        out[1] = of(&mut self.turbo, bar);
        out[2] = cci;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
