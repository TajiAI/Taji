//! On-balance volume: `ta.cum(sign(Δclose)·volume)`, and the optional smoothing MA with Bollinger Bands.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::primitives::sign;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Change, Cum};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub ma_type: MaType,
    pub ma_length: u32,
    pub bb_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            ma_type: MaType::None,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["obv", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    change: Change,
    cum: Cum,
    started: bool,
    smoothing: Smoothing,
}

clone_fields!(State {
    change,
    cum,
    started,
    smoothing
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            change: Change::new(1),
            cum: Cum::new(),
            started: false,
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let d = self.change.next(bar.close);
        let step = sign(d) * bar.volume;
        // The cum is na until its first finite step (the first bar's change is na).
        self.started |= step.is_finite();
        let total = self.cum.next(step);
        let obv = if self.started { total } else { f64::NAN };
        let [ma, upper, lower] = self.smoothing.next(obv, bar.volume);
        out.copy_from_slice(&[obv, ma, upper, lower]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
