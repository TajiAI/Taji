//! RCI ribbon: the [`rci`](crate::rci) of the source over three lengths.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::rci::Rci;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub short_length: u32,
    pub middle_length: u32,
    pub long_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            short_length: 10,
            middle_length: 30,
            long_length: 50,
        }
    }
}

pub const OUTPUTS: &[&str] = &["short", "middle", "long"];

#[derive(Debug)]
pub struct State {
    short: Rci,
    middle: Rci,
    long: Rci,
}

clone_fields!(State {
    short,
    middle,
    long
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            short: Rci::new(p.short_length as usize),
            middle: Rci::new(p.middle_length as usize),
            long: Rci::new(p.long_length as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.short.next(src);
        out[1] = self.middle.next(src);
        out[2] = self.long.next(src);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
