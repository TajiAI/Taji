//! Positive volume index (`ta.pvi`·1000): the close's change compounds only on a bar whose volume rose; its EMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::nvi::VolumeIndex;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub ema_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { ema_length: 255 }
    }
}

pub const OUTPUTS: &[&str] = &["pvi", "ema"];

#[derive(Debug)]
pub struct State {
    index: VolumeIndex,
    ema: stream::Ema,
}

clone_fields!(State { index, ema });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            index: VolumeIndex::new(false),
            ema: stream::Ema::new(p.ema_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = self.index.next(bar.close, bar.volume);
        out[1] = self.ema.next(out[0]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
