//! Historical volatility: `100·stdev(ln(close/close[1]), length)·√(365/per)`, `per` 1 on daily-and-finer bars, 7 above.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Stdev;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 10 }
    }
}

pub const OUTPUTS: &[&str] = &["hv"];

#[derive(Debug)]
pub struct State {
    prev_close: f64,
    sd: Stdev,
}

clone_fields!(State { prev_close, sd });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            prev_close: f64::NAN,
            sd: Stdev::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let prev = std::mem::replace(&mut self.prev_close, bar.close);
        let ret = libm::log(bar.close / prev);
        let per = if bar.span > 86_400 { 7.0 } else { 1.0 };
        out[0] = self.sd.next(ret) * (100.0 * (365.0_f64 / per).sqrt());
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
