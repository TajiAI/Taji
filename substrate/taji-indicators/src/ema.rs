//! `ta.ema`: `alpha = 2/(period+1)`, seeded with the SMA of the first `period` values (na
//! before), then `prev + alpha·(src − prev)`; and the optional smoothing MA of it.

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

pub const OUTPUTS: &[&str] = &["ema", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    ema: stream::Ema,
    smoothing: Smoothing,
}

clone_fields!(State { ema, smoothing });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            ema: stream::Ema::new(p.period),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let ema = self.ema.next(src);
        let [ma, upper, lower] = self.smoothing.next(ema, bar.volume);
        out.copy_from_slice(&[ema, ma, upper, lower]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testkit::{SIZES, bars, close};

    fn run(src: &[f64], period: usize) -> Vec<f64> {
        let p = Params {
            period,
            ..Params::default()
        };
        compute(&Bars::default(), src, &p).remove(0)
    }

    #[test]
    fn na_until_the_sma_seed_then_the_recurrence() {
        // period 3: seed at bar 2 = mean(1, 2, 6) = 3; alpha 0.5.
        let got = run(&[1.0, 2.0, 6.0, 5.0, 1.0], 3);
        close("ema", &got, &[f64::NAN, f64::NAN, 3.0, 4.0, 2.5]);
    }

    #[test]
    fn a_constant_series_stays_constant_from_the_seed() {
        let got = run(&[100.0; 6], 3);
        assert!(got[..2].iter().all(|v| v.is_nan()));
        assert!(got[2..].iter().all(|&v| (v - 100.0).abs() < 1e-12));
    }

    #[test]
    fn period_one_is_the_source() {
        close("ema 1", &run(&[1.0, 5.0, 2.0], 1), &[1.0, 5.0, 2.0]);
    }

    #[test]
    fn stream_equals_a_plain_reference_over_five_sizes() {
        for n in SIZES {
            let src: Vec<f64> = bars(n).iter().map(|b| b.close).collect();
            let period = 20;
            let alpha = 2.0 / (period as f64 + 1.0);
            let mut want = vec![f64::NAN; n];
            let mut prev = src[..period].iter().sum::<f64>() / period as f64;
            want[period - 1] = prev;
            for i in period..n {
                prev += alpha * (src[i] - prev);
                want[i] = prev;
            }
            close(&format!("ema n={n}"), &run(&src, period), &want);
        }
    }

    #[test]
    fn the_smoothing_ma_runs_on_the_ema_not_the_source() {
        let src: Vec<f64> = bars(60).iter().map(|b| b.close).collect();
        let p = Params {
            period: 5,
            ma_type: MaType::Sma,
            ma_length: 7,
            ..Params::default()
        };
        let got = compute(&Bars::default(), &src, &p);
        let ema = run(&src, 5);
        close("ema", &got[0], &ema);
        close(
            "ma",
            &got[1],
            &crate::primitives::ma_of("sma", &ema, &[], 7),
        );
    }
}
