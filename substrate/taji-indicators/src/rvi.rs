//! Relative volatility index: `100·up/(up + down)`, `up`/`down` the 14-bar EMA of the close's `length` stdev on rising/falling bars; the smoothing MA. `offset` shifts the RVI plot alone.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Stdev};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub offset: i32,
    pub ma_type: MaType,
    pub ma_length: u32,
    pub bb_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 10,
            offset: 0,
            ma_type: MaType::Sma,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["rvi", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    sd: Stdev,
    change: Change,
    up: stream::Ema,
    down: stream::Ema,
    smoothing: Smoothing,
}

clone_fields!(State {
    sd,
    change,
    up,
    down,
    smoothing
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            sd: Stdev::new(p.length as usize),
            change: Change::new(1),
            up: stream::Ema::new(14),
            down: stream::Ema::new(14),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let sd = self.sd.next(bar.close);
        let moved = self.change.next(bar.close);
        let up = self.up.next(if moved <= 0.0 { 0.0 } else { sd });
        let down = self.down.next(if moved > 0.0 { 0.0 } else { sd });
        let rvi = up / (up + down) * 100.0;
        let [ma, upper, lower] = self.smoothing.next(rvi, bar.volume);
        out.copy_from_slice(&[rvi, ma, upper, lower]);
    }
}

#[must_use]
pub fn offsets(p: &Params) -> Vec<i32> {
    vec![p.offset, 0, 0, 0]
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
