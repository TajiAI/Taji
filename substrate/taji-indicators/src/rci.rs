//! Rank Correlation Index: Spearman's rho of tie-averaged price rank against time rank over `length`, x100. The smoothing MA runs on it.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::smoothing::{MaType, Smoothing};
use crate::stream::{self, Bar, Stream, clone_fields};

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
            length: 10,
            ma_type: MaType::Sma,
            ma_length: 14,
            bb_mult: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["rci", "ma", "bb_upper", "bb_lower"];

/// Spearman's rho over the last `length` values, x100: the Pearson correlation
/// of their tie-averaged price ranks with their time ranks (a rising window is
/// positive). na until `length + 1` values were pushed (the first
/// value is its `length`-th bar after the first), while any value in the
/// window is non-finite, for `length < 2`, and for a flat window.
#[derive(Debug)]
pub struct Rci {
    ring: Vec<f64>,
    pos: usize,
    count: usize,
}

clone_fields!(Rci { ring, pos, count });

impl Rci {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            ring: vec![f64::NAN; length],
            pos: 0,
            count: 0,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        let n = self.ring.len();
        if n < 2 {
            return f64::NAN;
        }
        self.ring[self.pos] = x;
        self.pos = (self.pos + 1) % n;
        self.count = (self.count + 1).min(n + 1);
        if self.count <= n || self.ring.iter().any(|v| !v.is_finite()) {
            return f64::NAN;
        }
        // Chronological index `p` is ring slot `(pos + p) % n` and time rank
        // `p`. A price's rank is the 0-indexed average over ties:
        // `below + (equal − 1)/2`; both rank sets average `(n − 1)/2`.
        let mid = (n - 1) as f64 / 2.0;
        let (mut cross, mut spread) = (0.0, 0.0);
        for p in 0..n {
            let x = self.ring[(self.pos + p) % n];
            let (mut below, mut equal) = (0_usize, 0_usize);
            for &y in &self.ring {
                if y < x {
                    below += 1;
                } else if y == x {
                    equal += 1;
                }
            }
            let rank = (2 * below + equal - 1) as f64 / 2.0 - mid;
            cross += rank * (p as f64 - mid);
            spread += rank * rank;
        }
        let n_f = n as f64;
        let time_spread = n_f * (n_f * n_f - 1.0) / 12.0;
        if spread == 0.0 {
            return f64::NAN;
        }
        cross / (spread * time_spread).sqrt() * 100.0
    }
}

#[derive(Debug)]
pub struct State {
    rci: Rci,
    smoothing: Smoothing,
}

clone_fields!(State { rci, smoothing });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            rci: Rci::new(p.length as usize),
            smoothing: Smoothing::new(p.ma_type, p.ma_length, p.bb_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let rci = self.rci.next(src);
        let [ma, upper, lower] = self.smoothing.next(rci, bar.volume);
        out.copy_from_slice(&[rci, ma, upper, lower]);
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
    fn rci_is_pearson_of_tie_averaged_ranks_from_the_length_plus_first_bar() {
        // 11 made-up closes, with a tie at 101.75: 32.82689935872349.
        let src = [
            100.0, 100.5, 101.0, 101.5, 102.0, 101.75, 101.75, 101.25, 101.625, 101.875, 101.125,
        ];
        let mut rci = Rci::new(10);
        let got: Vec<f64> = src.iter().map(|&x| rci.next(x)).collect();
        assert!(got[..10].iter().all(|v| v.is_nan()));
        assert!(
            (got[10] - 32.826_899_358_723_49).abs() < 1e-12,
            "{}",
            got[10]
        );
        let mut up = Rci::new(5);
        let rising: Vec<f64> = (1..8).map(|x| up.next(f64::from(x))).collect();
        assert_eq!(rising[5..], [100.0, 100.0]);
        let mut flat = Rci::new(5);
        assert!((0..8).all(|_| flat.next(1.0).is_nan()));
    }

    #[test]
    fn the_smoothing_ma_runs_on_the_rci_and_is_sma_14_by_default() {
        let src: Vec<f64> = bars(80).iter().map(|b| b.close).collect();
        let got = compute(&Bars::default(), &src, &Params::default());
        assert_eq!(Params::default().length, 10);
        close("ma", &got[1], &ma_of("sma", &got[0], &[], 14));
        assert!(got[2].iter().chain(&got[3]).all(|v| v.is_nan()));
    }
}
