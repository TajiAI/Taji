//! Bollinger Bands %b: `(src − lower)/(upper − lower)` of [`bollinger`](crate::bollinger); NaN where the bands meet.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::bollinger;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub std_dev: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 20,
            std_dev: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["bbr"];

#[derive(Debug)]
pub struct State(bollinger::State);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(bollinger::State::new(&bollinger::Params {
            period: p.length,
            ma_type: "sma".into(),
            std_dev: p.std_dev,
        }))
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let mut bands = [f64::NAN; 3];
        self.0.next(bar, src, &mut bands);
        let width = bands[1] - bands[2];
        out[0] = if width == 0.0 {
            f64::NAN
        } else {
            (src - bands[2]) / width
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
