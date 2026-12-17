//! Mass index: `Σ ema(high − low, 9) / ema(ema(high − low, 9), 9)` over `length`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::Sum;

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

pub const OUTPUTS: &[&str] = &["mi"];

#[derive(Debug)]
pub struct State {
    single: Ema,
    double: Ema,
    total: Sum,
}

clone_fields!(State {
    single,
    double,
    total
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            single: Ema::new(9),
            double: Ema::new(9),
            total: Sum::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let single = self.single.next(bar.high - bar.low);
        let double = self.double.next(single);
        out[0] = self.total.next(single / double);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
