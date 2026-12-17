//! Prior-day levels: the high, low and close of the vendor's daily bar of the trading day before each bar's (a future's daily close is its vendor's, settlement or last print), the bar the kernel hands it ([`Stream::daily`], `Daily::Prior`) and the header's previous close reads. NaN where none is handed (that bar missing, the batch path), on daily+ bars and for a toggled-off level.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream};

/// One day, in seconds: the intraday-only guard.
const DAILY_PERIOD_SECS: i64 = 86_400;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub high: bool,
    pub low: bool,
    pub close: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            high: true,
            low: true,
            close: true,
        }
    }
}

pub const OUTPUTS: &[&str] = &["pdh", "pdl", "pdc"];

#[derive(Clone, Debug)]
pub struct State {
    on: [bool; 3],
    /// The high, low and close handed for the coming bar.
    handed: Option<[f64; 3]>,
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            on: [p.high, p.low, p.close],
            handed: None,
        }
    }

    fn daily(&mut self, rows: &[f64]) {
        if let Some(row) = rows.as_chunks::<7>().0.last() {
            self.handed = Some([row[2], row[3], row[4]]);
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        let Some(levels) = self.handed.take() else {
            return;
        };
        if bar.span >= DAILY_PERIOD_SECS {
            return;
        }
        for ((o, v), on) in out.iter_mut().zip(levels).zip(self.on) {
            if on {
                *o = v;
            }
        }
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(high: f64, low: f64, close: f64) -> [f64; 7] {
        [0.0, 0.0, high, low, close, 0.0, 20_240_122.0]
    }

    fn bar() -> Bar {
        Bar {
            high: 1_000.0,
            low: 1.0,
            close: 500.0,
            span: 1_800,
            date: 20_240_123.0,
            phase: 1.0,
            ..Bar::default()
        }
    }

    /// A bar serves the daily bar handed for it, and a bar handed none
    /// serves NaN, never the one before's.
    #[test]
    fn a_bar_serves_the_daily_bar_handed_for_it() {
        let mut s = State::new(&Params::default());
        let mut out = [0.0; 3];
        s.daily(&row(30.0, 5.0, 25.0));
        s.next(&bar(), 0.0, &mut out);
        assert_eq!(out, [30.0, 5.0, 25.0]);
        s.next(&bar(), 0.0, &mut out);
        assert!(out.iter().all(|v| v.is_nan()));
    }

    #[test]
    fn a_toggled_off_level_and_daily_charts_are_nan() {
        let mut s = State::new(&Params {
            low: false,
            ..Params::default()
        });
        let mut out = [0.0; 3];
        s.daily(&row(30.0, 5.0, 25.0));
        s.next(&bar(), 0.0, &mut out);
        assert!(out[1].is_nan() && out[0] == 30.0 && out[2] == 25.0);
        s.daily(&row(30.0, 5.0, 25.0));
        let daily = Bar {
            span: DAILY_PERIOD_SECS,
            ..bar()
        };
        s.next(&daily, 0.0, &mut out);
        assert!(out.iter().all(|v| v.is_nan()));
    }
}
