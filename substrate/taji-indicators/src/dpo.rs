//! Detrended price oscillator: `close − sma(close, length)[back]`, or `close[back] − sma(close, length)`
//! centered, with `back = length/2 + 1`. Centered, the plot draws `back` bars earlier (`Def::offsets`), the
//! stream emits it unshifted.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::Hist;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub centered: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 21,
            centered: false,
        }
    }
}

#[must_use]
pub fn offsets(p: &Params) -> Vec<i32> {
    let back = i32::try_from(p.length / 2 + 1).unwrap_or(i32::MAX);
    vec![if p.centered { -back } else { 0 }]
}

pub const OUTPUTS: &[&str] = &["dpo"];

#[derive(Debug)]
pub struct State {
    ma: Sma,
    back: Hist,
    centered: bool,
}

clone_fields!(State { ma, back, centered });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            ma: Sma::new(len),
            back: Hist::new(len / 2 + 1),
            centered: p.centered,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let ma = self.ma.next(bar.close);
        out[0] = if self.centered {
            self.back.next(bar.close) - ma
        } else {
            bar.close - self.back.next(ma)
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_takes_the_close_from_back_bars_ago_and_draws_back_bars_earlier() {
        let close: Vec<f64> = (0..12).map(|i| f64::from(i * i)).collect();
        let run = |centered: bool| {
            let p = Params {
                length: 4,
                centered,
            };
            let mut s = State::new(&p);
            let out: Vec<f64> = close
                .iter()
                .map(|&c| {
                    let mut out = [f64::NAN];
                    s.next(
                        &Bar {
                            close: c,
                            ..Bar::default()
                        },
                        c,
                        &mut out,
                    );
                    out[0]
                })
                .collect();
            (out, offsets(&p))
        };
        // length 4: back = 3.
        let ma = |i: usize| close[i - 3..=i].iter().sum::<f64>() / 4.0;
        let (plain, off) = run(false);
        assert_eq!(off, [0]);
        assert_eq!(plain[8], close[8] - ma(5));
        let (centered, off) = run(true);
        assert_eq!(off, [-3]);
        assert_eq!(centered[8], close[5] - ma(8));
    }
}
