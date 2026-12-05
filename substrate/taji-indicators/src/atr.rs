//! Average True Range: `ma(ta.tr(true), period)`, `ma` the
//! `smoothing` word's. `tr(true)` is finite at bar 0 (`high - low`), so the
//! first valid bar is `period - 1`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Ma, Tr};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Smoothing {
    Rma,
    Sma,
    Ema,
    Wma,
}

impl Smoothing {
    fn word(self) -> &'static str {
        match self {
            Self::Rma => "rma",
            Self::Sma => "sma",
            Self::Ema => "ema",
            Self::Wma => "wma",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: usize,
    pub smoothing: Smoothing,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 14,
            smoothing: Smoothing::Rma,
        }
    }
}

pub const OUTPUTS: &[&str] = &["atr"];

#[derive(Debug)]
pub struct State {
    tr: Tr,
    ma: Ma,
}

clone_fields!(State { tr, ma });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            tr: Tr::new(true),
            ma: Ma::new(p.smoothing.word(), p.period),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = self
            .ma
            .next(self.tr.next(bar.high, bar.low, bar.close), f64::NAN);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
