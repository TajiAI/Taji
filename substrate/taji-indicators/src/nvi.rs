//! Negative volume index (`ta.nvi`·1000): the close's change compounds only on a bar whose volume fell; its EMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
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

pub const OUTPUTS: &[&str] = &["nvi", "ema"];

/// `ta.nvi` (`falling`) or `ta.pvi` (rising), times 1000: from 1, a bar
/// compounds its close's change when its volume moved that way.
#[derive(Debug)]
pub struct VolumeIndex {
    falling: bool,
    index: f64,
    close: f64,
    volume: f64,
}

clone_fields!(VolumeIndex {
    falling,
    index,
    close,
    volume
});

impl VolumeIndex {
    #[must_use]
    pub fn new(falling: bool) -> Self {
        Self {
            falling,
            index: 1.0,
            close: f64::NAN,
            volume: f64::NAN,
        }
    }

    pub fn next(&mut self, close: f64, volume: f64) -> f64 {
        let (pc, pv) = (
            std::mem::replace(&mut self.close, close),
            std::mem::replace(&mut self.volume, volume),
        );
        if !pc.is_nan() && close != 0.0 && pc != 0.0 {
            let moved = if self.falling {
                volume < pv
            } else {
                volume > pv
            };
            if moved {
                self.index += (close - pc) / pc * self.index;
            }
        }
        1000.0 * self.index
    }
}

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
            index: VolumeIndex::new(true),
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
