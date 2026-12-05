//! Price-volume trend: `ta.cum(Δclose/close[1]·volume)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Cum;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["pvt"];

#[derive(Debug)]
pub struct State {
    prev: f64,
    cum: Cum,
}

clone_fields!(State { prev, cum });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_: &Params) -> Self {
        Self {
            prev: f64::NAN,
            cum: Cum::new(),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let prev = std::mem::replace(&mut self.prev, bar.close);
        // The first bar's change is na, and so is `ta.cum` there.
        out[0] = if prev.is_nan() {
            f64::NAN
        } else {
            self.cum.next((bar.close - prev) / prev * bar.volume)
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
