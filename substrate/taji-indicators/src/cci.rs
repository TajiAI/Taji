//! `ta.cci`: `(src − sma) / (0.015·mad)` over `length`; a flat window is NaN. The smoothing MA runs on the CCI.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Mad;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub ma_type: MaType,
    pub ma_length: u32,
    pub bb_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 20,
            ma_type: MaType::Sma,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["cci", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    sma: stream::Sma,
    mad: Mad,
    smoothing: Smoothing,
}

clone_fields!(State {
    sma,
    mad,
    smoothing
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            sma: stream::Sma::new(length),
            mad: Mad::new(length),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let (ma, md) = (self.sma.next(src), self.mad.next(src));
        let cci = if md == 0.0 {
            f64::NAN
        } else {
            (src - ma) / (0.015 * md)
        };
        let [ma, upper, lower] = self.smoothing.next(cci, bar.volume);
        out.copy_from_slice(&[cci, ma, upper, lower]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::ma_of;
    use crate::stream::testkit::{bars, close};

    #[test]
    fn the_smoothing_ma_runs_on_the_cci_and_is_sma_by_default() {
        let bs = bars(80);
        let src: Vec<f64> = bs
            .iter()
            .map(|b| (b.high + b.low + b.close) / 3.0)
            .collect();
        let got = compute(&Bars::default(), &src, &Params::default());
        let cci = &got[0];
        assert_eq!(Params::default().length, 20);
        close("ma", &got[1], &ma_of("sma", cci, &[], 14));
        assert!(got[2].iter().chain(&got[3]).all(|v| v.is_nan()));
    }
}
