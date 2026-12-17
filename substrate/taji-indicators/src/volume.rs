//! Volume: each bar's volume and its `ma_length` SMA. Its colours are its def's paint.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub ma_length: u32,
    /// Colour by close against the previous close, not the open: the paint's ([`crate::defs::Rule::Candle`]).
    pub prev_close: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            ma_length: 20,
            prev_close: false,
        }
    }
}

pub const OUTPUTS: &[&str] = &["volume", "ma"];

#[derive(Debug)]
pub struct State(stream::Sma);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(stream::Sma::new(p.ma_length as usize))
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = bar.volume;
        out[1] = self.0.next(bar.volume);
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

    fn run(volume: &[f64], ma_length: u32) -> Vec<Vec<f64>> {
        let bars = Bars {
            volume,
            ..Bars::default()
        };
        let p = Params {
            ma_length,
            ..Params::default()
        };
        compute(&bars, volume, &p)
    }

    #[test]
    fn the_volume_and_its_sma() {
        let got = run(&[2.0, 4.0, 6.0, 8.0], 2);
        close("volume", &got[0], &[2.0, 4.0, 6.0, 8.0]);
        close("ma", &got[1], &[f64::NAN, 3.0, 5.0, 7.0]);
    }

    #[test]
    fn a_missing_volume_column_is_na() {
        let got = compute(&Bars::default(), &[1.0, 2.0], &Params::default());
        assert!(got.iter().flatten().all(|v| v.is_nan()));
    }

    #[test]
    fn stream_equals_a_plain_reference_over_five_sizes() {
        for n in SIZES {
            let volume: Vec<f64> = bars(n).iter().map(|b| b.volume).collect();
            let got = run(&volume, 20);
            let want: Vec<f64> = (0..n)
                .map(|i| {
                    if i < 19 {
                        f64::NAN
                    } else {
                        volume[i - 19..=i].iter().sum::<f64>() / 20.0
                    }
                })
                .collect();
            close(&format!("volume n={n}"), &got[0], &volume);
            close(&format!("ma n={n}"), &got[1], &want);
        }
    }
}
