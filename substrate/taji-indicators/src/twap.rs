//! Time-weighted average price: the mean of the source since the anchor period opened, the period the bar's `session_date`, its week or its month. An na source makes the rest of its period NaN, as `prices += source`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::primitives::civil;
use crate::stream::{self, Bar, Stream};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    /// `"session"`, `"week"` or `"month"`.
    pub anchor: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            anchor: "session".into(),
        }
    }
}

pub const OUTPUTS: &[&str] = &["twap"];

/// The anchor period's id for a session date, `None` where it does not resolve.
type AnchorId = fn(f64) -> Option<f64>;

#[derive(Clone, Debug)]
pub struct State {
    anchor: AnchorId,
    period: Option<f64>,
    total: f64,
    count: f64,
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let anchor: AnchorId = match p.anchor.as_str() {
            "week" => civil::week_anchor,
            "month" => civil::month_anchor,
            _ => |date| date.is_finite().then_some(date),
        };
        Self {
            anchor,
            period: None,
            total: 0.0,
            count: 0.0,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = f64::NAN;
        let id = (self.anchor)(bar.date);
        if id.is_none() {
            return;
        }
        if id != self.period {
            (self.period, self.total, self.count) = (id, 0.0, 0.0);
        }
        self.total += src;
        self.count += 1.0;
        out[0] = self.total / self.count;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An na source poisons the period's sum, as `prices +=
    /// source`: NaN until the next period opens.
    #[test]
    fn an_na_source_reads_nan_until_the_next_period() {
        let mut s = State::new(&Params::default());
        let out: Vec<f64> = [
            (20_240_102.0, 10.0),
            (20_240_102.0, f64::NAN),
            (20_240_102.0, 20.0),
            (20_240_103.0, 30.0),
        ]
        .iter()
        .map(|&(date, x)| {
            let mut out = [0.0];
            s.next(
                &Bar {
                    date,
                    ..Bar::default()
                },
                x,
                &mut out,
            );
            out[0]
        })
        .collect();
        assert_eq!(out[0], 10.0);
        assert!(out[1].is_nan() && out[2].is_nan(), "{out:?}");
        assert_eq!(out[3], 30.0);
    }

    /// A bar no session holds (a hole) reads NaN and leaves the mean, so the
    /// session's next bar continues it.
    #[test]
    fn a_hole_reads_nan_and_its_session_continues() {
        let d = 20_240_102.0;
        let mut s = State::new(&Params::default());
        let out: Vec<f64> = [(d, 10.0), (f64::NAN, 50.0), (d, 20.0)]
            .iter()
            .map(|&(date, x)| {
                let mut out = [0.0];
                s.next(
                    &Bar {
                        date,
                        ..Bar::default()
                    },
                    x,
                    &mut out,
                );
                out[0]
            })
            .collect();
        assert_eq!(out[0], 10.0);
        assert!(out[1].is_nan());
        assert_eq!(out[2], 15.0);
    }
}
