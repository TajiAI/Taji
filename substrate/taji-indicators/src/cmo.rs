//! `ta.cmo`: `100·(up − down)/(up + down)` over a simple sum of the last `length` changes.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Sum};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 9 }
    }
}

pub const OUTPUTS: &[&str] = &["cmo"];

/// Up and down moves are summed apart; a na change makes the down side na.
#[derive(Debug)]
pub struct State {
    change: Change,
    up: Sum,
    down: Sum,
}

clone_fields!(State { change, up, down });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            change: Change::new(1),
            up: Sum::new(length),
            down: Sum::new(length),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let c = self.change.next(src);
        let up = self.up.next(if c > 0.0 { c } else { 0.0 });
        let down = self.down.next(if c > 0.0 { 0.0 } else { -c });
        let denom = up + down;
        out[0] = if denom == 0.0 {
            f64::NAN
        } else {
            100.0 * (up - down) / denom
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
