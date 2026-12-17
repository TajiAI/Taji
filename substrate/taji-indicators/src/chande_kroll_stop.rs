//! Chande Kroll stop: `highest(high, p) − x·atr(p)` and `lowest(low, p) + x·atr(p)`, their highest and lowest over `q`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Atr, Extreme};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub atr_length: u32,
    pub atr_coefficient: u32,
    pub stop_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            atr_length: 10,
            atr_coefficient: 1,
            stop_length: 9,
        }
    }
}

pub const OUTPUTS: &[&str] = &["stop_long", "stop_short"];

#[derive(Debug)]
pub struct State {
    coefficient: f64,
    atr: Atr,
    high: Extreme,
    low: Extreme,
    stop_high: Extreme,
    stop_low: Extreme,
}

clone_fields!(State {
    coefficient,
    atr,
    high,
    low,
    stop_high,
    stop_low
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let (len, q) = (p.atr_length as usize, p.stop_length as usize);
        Self {
            coefficient: f64::from(p.atr_coefficient),
            atr: Atr::new(len),
            high: Extreme::highest(len),
            low: Extreme::lowest(len),
            stop_high: Extreme::highest(q),
            stop_low: Extreme::lowest(q),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let range = self.atr.next(bar.high, bar.low, bar.close);
        let first_high = self.high.next(bar.high) - self.coefficient * range;
        let first_low = self.low.next(bar.low) + self.coefficient * range;
        out[0] = self.stop_low.next(first_low);
        out[1] = self.stop_high.next(first_high);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
