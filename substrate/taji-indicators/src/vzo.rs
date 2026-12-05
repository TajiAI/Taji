//! Volume Zone Oscillator: `100·ema(±volume by the close direction, length) / ema(volume, length)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 14 }
    }
}

pub const OUTPUTS: &[&str] = &["vzo"];

#[derive(Debug)]
pub struct State {
    prev: f64,
    signed: stream::Ema,
    volume: stream::Ema,
}

clone_fields!(State {
    prev,
    signed,
    volume
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            prev: f64::NAN,
            signed: stream::Ema::new(p.length as usize),
            volume: stream::Ema::new(p.length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let prev = std::mem::replace(&mut self.prev, bar.close);
        let r = if bar.close > prev {
            bar.volume
        } else {
            -bar.volume
        };
        let (vp, tv) = (self.signed.next(r), self.volume.next(bar.volume));
        out[0] = if tv == 0.0 || !tv.is_finite() {
            f64::NAN
        } else {
            100.0 * vp / tv
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
