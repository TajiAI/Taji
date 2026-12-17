//! `ta.sma`: the window mean of `src` over `period` bars; NaN for the first `period - 1`, and the optional smoothing MA of it.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: usize,
    pub ma_type: MaType,
    pub ma_length: u32,
    pub bb_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 9,
            ma_type: MaType::None,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["sma", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    sma: stream::Sma,
    smoothing: Smoothing,
}

clone_fields!(State { sma, smoothing });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            sma: stream::Sma::new(p.period),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let sma = self.sma.next(src);
        let [ma, upper, lower] = self.smoothing.next(sma, bar.volume);
        out.copy_from_slice(&[sma, ma, upper, lower]);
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

    fn run(src: &[f64], p: &Params) -> Vec<Vec<f64>> {
        compute(&Bars::default(), src, p)
    }

    #[test]
    fn the_smoothing_ma_runs_on_the_sma_not_the_source() {
        let src: Vec<f64> = bars(60).iter().map(|b| b.close).collect();
        let p = Params {
            period: 5,
            ma_type: MaType::Sma,
            ma_length: 7,
            ..Params::default()
        };
        let got = run(&src, &p);
        let sma = ma_of("sma", &src, &[], 5);
        close("sma", &got[0], &sma);
        close("ma", &got[1], &ma_of("sma", &sma, &[], 7));
        assert!(got[2].iter().chain(&got[3]).all(|v| v.is_nan()));
    }

    #[test]
    fn the_default_is_nine_with_no_smoothing() {
        let got = run(
            &[1.0, 2.0, 3.0],
            &Params {
                period: 2,
                ..Params::default()
            },
        );
        close("sma", &got[0], &[f64::NAN, 1.5, 2.5]);
        assert_eq!(Params::default().period, 9);
        assert!(got[1..].iter().flatten().all(|v| v.is_nan()));
    }
}
