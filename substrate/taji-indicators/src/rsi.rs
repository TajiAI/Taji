//! `ta.rsi`: Wilder smoothing (`rma`, SMA-seeded) of per-change gains and losses, `RSI = 100 −
//! 100/(1 + avg_gain/avg_loss)`. A side under 1e-10 saturates, down side first, so a flat
//! series reads 100. First valid at index `length`. The smoothing MA (with Bollinger Bands) runs on the RSI.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: usize,
    /// Served for the dialog; no divergence is computed yet.
    pub divergence: bool,
    pub ma_type: MaType,
    pub ma_length: u32,
    pub bb_mult: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 14,
            divergence: false,
            ma_type: MaType::Sma,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["rsi", "ma", "bb_upper", "bb_lower"];

#[derive(Debug)]
pub struct State {
    rsi: stream::Rsi,
    smoothing: Smoothing,
}

clone_fields!(State { rsi, smoothing });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            rsi: stream::Rsi::new(p.length),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let rsi = self.rsi.next(src);
        let [ma, upper, lower] = self.smoothing.next(rsi, bar.volume);
        out.copy_from_slice(&[rsi, ma, upper, lower]);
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
    use crate::stream::testkit::{SIZES, bars, close};

    fn run(src: &[f64], length: usize) -> Vec<f64> {
        let p = Params {
            length,
            ..Params::default()
        };
        compute(&Bars::default(), src, &p).remove(0)
    }

    #[test]
    fn the_smoothing_ma_runs_on_the_rsi_and_is_sma_by_default() {
        let src: Vec<f64> = bars(80).iter().map(|b| b.close).collect();
        let got = compute(&Bars::default(), &src, &Params::default());
        let want = ma_of("sma", &got[0], &[], 14);
        close("ma", &got[1], &want);
        assert!(got[2].iter().chain(&got[3]).all(|v| v.is_nan()));
    }

    #[test]
    fn matches_the_textbook_wilder_values() {
        // length 3, changes +1 +1 -1 -1: seed avg_gain 2/3, avg_loss 1/3, then (4/9, 5/9).
        let got = run(&[10.0, 11.0, 12.0, 11.0, 10.0], 3);
        close(
            "rsi",
            &got,
            &[f64::NAN, f64::NAN, f64::NAN, 200.0 / 3.0, 400.0 / 9.0],
        );
    }

    #[test]
    fn a_flat_series_reads_100() {
        let got = run(&[50.0; 6], 3);
        assert!(got[..3].iter().all(|v| v.is_nan()));
        assert!(got[3..].iter().all(|&v| v == 100.0));
    }

    #[test]
    fn a_falling_series_reads_0() {
        let got = run(&[20.0, 19.0, 18.0, 17.0, 16.0], 3);
        assert!(got[3..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn a_side_under_1e_10_saturates_down_side_first() {
        // Both averages are under 1e-10: the down side is checked first, so 100.
        assert_eq!(run(&[1.0, 1.0, 1.0, 1.0 + 3e-11], 3)[3], 100.0);
        // Up average 5e-11, down 0.5: 0, where the formula gives about 1e-8.
        assert_eq!(run(&[1.0, 1.0 + 1e-10, 1e-10], 2)[2], 0.0);
    }

    #[test]
    fn stream_equals_a_plain_reference_over_five_sizes() {
        for n in SIZES {
            let src: Vec<f64> = bars(n).iter().map(|b| b.close).collect();
            let length = 14;
            let (mut up, mut down) = (0.0, 0.0);
            let mut want = vec![f64::NAN; n];
            for i in 1..n {
                let (u, d) = (
                    (src[i] - src[i - 1]).max(0.0),
                    (src[i - 1] - src[i]).max(0.0),
                );
                if i <= length {
                    up += u / length as f64;
                    down += d / length as f64;
                } else {
                    up = (up * (length as f64 - 1.0) + u) / length as f64;
                    down = (down * (length as f64 - 1.0) + d) / length as f64;
                }
                if i >= length {
                    want[i] = if down <= 1e-10 {
                        100.0
                    } else if up <= 1e-10 {
                        0.0
                    } else {
                        100.0 - 100.0 / (1.0 + up / down)
                    };
                }
            }
            close(&format!("rsi n={n}"), &run(&src, length), &want);
        }
    }
}
