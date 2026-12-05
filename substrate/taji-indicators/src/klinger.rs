//! Klinger Oscillator, the simplified one: signed volume `sv` (the volume, negated when hlc3 fell), `ema(sv, 34) − ema(sv, 55)` and its 13 EMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Change;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["kvo", "signal"];

#[derive(Debug)]
pub struct State {
    change: Change,
    fast: stream::Ema,
    slow: stream::Ema,
    signal: stream::Ema,
}

clone_fields!(State {
    change,
    fast,
    slow,
    signal
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_p: &Params) -> Self {
        Self {
            change: Change::new(1),
            fast: stream::Ema::new(34),
            slow: stream::Ema::new(55),
            signal: stream::Ema::new(13),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let chg = self.change.next((bar.high + bar.low + bar.close) / 3.0);
        // The first bar's change is na, which is not >= 0.
        let sv = if chg >= 0.0 { bar.volume } else { -bar.volume };
        out[0] = self.fast.next(sv) - self.slow.next(sv);
        out[1] = self.signal.next(out[0]);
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

    fn ema(x: &[f64], n: usize) -> Vec<f64> {
        let alpha = 2.0 / (n as f64 + 1.0);
        let mut out = vec![f64::NAN; x.len()];
        let mut value = f64::NAN;
        for i in 0..x.len() {
            if i + 1 == n {
                value = x[..n].iter().sum::<f64>() / n as f64;
            } else if i >= n {
                value = alpha * x[i] + (1.0 - alpha) * value;
            } else {
                continue;
            }
            out[i] = value;
        }
        out
    }

    /// `ema` over the values from the first finite one, as it does a series that starts na.
    fn ema_from(x: &[f64], n: usize) -> Vec<f64> {
        let Some(first) = x.iter().position(|v| v.is_finite()) else {
            return vec![f64::NAN; x.len()];
        };
        let mut out = vec![f64::NAN; first];
        out.extend(ema(&x[first..], n));
        out
    }

    fn reference(h: &[f64], l: &[f64], c: &[f64], v: &[f64]) -> Vec<Vec<f64>> {
        let sv: Vec<f64> = (0..v.len())
            .map(|i| {
                let up = i > 0
                    && (h[i] + l[i] + c[i]) / 3.0 - (h[i - 1] + l[i - 1] + c[i - 1]) / 3.0 >= 0.0;
                if up { v[i] } else { -v[i] }
            })
            .collect();
        let (fast, slow) = (ema(&sv, 34), ema(&sv, 55));
        let kvo: Vec<f64> = fast.iter().zip(&slow).map(|(f, s)| f - s).collect();
        let signal = ema_from(&kvo, 13);
        vec![kvo, signal]
    }

    fn run(h: &[f64], l: &[f64], c: &[f64], v: &[f64]) -> Vec<Vec<f64>> {
        let bars = Bars {
            high: h,
            low: l,
            close: c,
            volume: v,
            ..Bars::default()
        };
        compute(&bars, c, &Params {})
    }

    #[test]
    fn the_first_bar_is_down_and_an_unchanged_hlc3_is_up() {
        let n = 80;
        let flat = vec![10.0; n];
        let v: Vec<f64> = (0..n).map(|i| 1.0 + (i % 7) as f64).collect();
        let got = run(&flat, &flat, &flat, &v);
        let want = reference(&flat, &flat, &flat, &v);
        close("kvo", &got[0], &want[0]);
        close("signal", &got[1], &want[1]);
        // sv = -1 then +volume: the 34 EMA seeds at bar 33 from the sum of -1 and 33 volumes.
        let seed = (-v[0] + v[1..34].iter().sum::<f64>()) / 34.0;
        let slow = (-v[0] + v[1..55].iter().sum::<f64>()) / 55.0;
        let alpha = 2.0 / 35.0;
        let mut fast = seed;
        for x in &v[34..54] {
            fast = alpha * x + (1.0 - alpha) * fast;
        }
        // At bar 54 the 34 EMA has advanced from its seed over bars 34..=54.
        fast = alpha * v[54] + (1.0 - alpha) * fast;
        close("kvo at 54", &got[0][54..55], &[fast - slow]);
    }

    #[test]
    fn stream_equals_a_plain_reference_over_five_sizes() {
        for n in SIZES {
            let b = bars(n);
            let col = |f: fn(&Bar) -> f64| -> Vec<f64> { b.iter().map(f).collect() };
            let (h, l, c, v) = (
                col(|b| b.high),
                col(|b| b.low),
                col(|b| b.close),
                col(|b| b.volume),
            );
            let got = run(&h, &l, &c, &v);
            let want = reference(&h, &l, &c, &v);
            // A difference of two EMAs of ±volume cancels: the bound is the volume's, not the value's.
            let scale = v.iter().fold(1.0, |m: f64, x| m.max(*x));
            for (label, g, w) in [("kvo", &got[0], &want[0]), ("signal", &got[1], &want[1])] {
                for (i, (g, w)) in g.iter().zip(w).enumerate() {
                    let ok = if w.is_nan() {
                        g.is_nan()
                    } else {
                        (g - w).abs() <= 1e-12 * scale
                    };
                    assert!(ok, "{label} n={n} i={i}: got {g}, want {w}");
                }
            }
        }
    }
}
