//! Keltner Channels: `ma(src) ± range·mult`, `ma` an EMA or SMA
//! over `period`, `range` the Wilder average of the true range over
//! `atr_length`, the true range itself, or the Wilder average of `high − low`
//! over `period`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Rma, Stream, clone_fields};
use crate::ta::{Ma, Tr};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BandsStyle {
    Atr,
    Tr,
    Range,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
    pub mult: f64,
    pub use_ema: bool,
    pub bands_style: BandsStyle,
    pub atr_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 20,
            mult: 2.0,
            use_ema: true,
            bands_style: BandsStyle::Atr,
            atr_length: 10,
        }
    }
}

pub const OUTPUTS: &[&str] = &["upper", "basis", "lower"];

/// KC Width's basis `ema(close)` and smoothed range `ema(span)`, `span` the
/// true range (`ta.tr(true)`, `high − low` on bar 0) or `high − low`: the
/// math of KC Width, all three first valid at `period − 1`.
#[derive(Debug)]
pub(crate) struct BasisRange {
    basis: Ema,
    range: Ema,
    tr: Option<Tr>,
}

clone_fields!(BasisRange { basis, range, tr });

impl BasisRange {
    pub(crate) fn new(period: u32, use_true_range: bool) -> Self {
        Self {
            basis: Ema::new(period as usize),
            range: Ema::new(period as usize),
            tr: use_true_range.then(|| Tr::new(true)),
        }
    }

    pub(crate) fn next(&mut self, bar: &Bar) -> (f64, f64) {
        let span = match &mut self.tr {
            Some(tr) => tr.next(bar.high, bar.low, bar.close),
            None => bar.high - bar.low,
        };
        (self.basis.next(bar.close), self.range.next(span))
    }
}

#[derive(Debug)]
pub struct State {
    basis: Ma,
    tr: Tr,
    /// `None` for the bare true range.
    range: Option<Rma>,
    style: BandsStyle,
    mult: f64,
}

clone_fields!(State {
    basis,
    tr,
    range,
    style,
    mult
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let range = match p.bands_style {
            BandsStyle::Atr => Some(Rma::new(p.atr_length as usize)),
            BandsStyle::Tr => None,
            BandsStyle::Range => Some(Rma::new(p.period as usize)),
        };
        Self {
            basis: Ma::new(if p.use_ema { "ema" } else { "sma" }, p.period as usize),
            tr: Tr::new(true),
            range,
            style: p.bands_style,
            mult: p.mult,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let basis = self.basis.next(src, f64::NAN);
        let tr = self.tr.next(bar.high, bar.low, bar.close);
        let span = if self.style == BandsStyle::Range {
            bar.high - bar.low
        } else {
            tr
        };
        let range = self.range.as_mut().map_or(span, |r| r.next(span));
        out[0] = basis + self.mult * range;
        out[1] = basis;
        out[2] = basis - self.mult * range;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
