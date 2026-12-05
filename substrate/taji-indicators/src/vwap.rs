//! VWAP: `ta.vwap` of the source `src` (hlc3 by default)
//! restarting on an anchor, with three bands.
//!
//! # Anchor
//!
//! `anchor` is an [`Anchor`] word (`"session"` … `"century"`, `"earnings"`,
//! `"dividends"`, `"splits"`; any other reads as `"session"`); the cumulative
//! Σ(price·vol) restarts on each bar [`Anchor::starts`] says opens a period
//! against the last-processed bar. A period also opens on the first bar
//! processed, mid-session or not, as `na(src[1])`; an event
//! does not, so every output is NaN until the first bar the host marks with
//! it. On a daily series `"session"` makes every bar its own group: VWAP is
//! the bar's source and the stdev width is float residue.
//!
//! # Bands
//!
//! `σ² = Σ(price²·vol)/Σvol − vwap²` (clamped to
//! `≥ 0`), `basis = (vwap + σ) − vwap` under `"stdev"`, `vwap·0.01` under
//! `"percent"`; band k is `vwap ± basis·band_mult_k`, NaN while `band_k` is
//! false (an off band is hidden). `hide_on_dwm` makes every output NaN
//! on a series of a day or longer (`timeframe.isdwm`).
//!
//! # NaN handling (na-skip)
//!
//! A bar whose source, `volume` or session date is non-finite leaves the
//! sums untouched and outputs NaN; after an na source the next bar opens a
//! period, as `na(src[1])` (an event anchor's aside).

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::anchor::{Anchor, Period};
use crate::stream::{self, Bar, Stream};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BandsMode {
    Stdev,
    Percent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub hide_on_dwm: bool,
    /// One of [`Anchor::WORDS`]; any other reads as `"session"`.
    pub anchor: String,
    pub bands_mode: BandsMode,
    pub band_1: bool,
    pub band_mult_1: f64,
    pub band_2: bool,
    pub band_mult_2: f64,
    pub band_3: bool,
    pub band_mult_3: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            hide_on_dwm: false,
            anchor: "session".to_string(),
            bands_mode: BandsMode::Stdev,
            band_1: true,
            band_mult_1: 1.0,
            band_2: false,
            band_mult_2: 2.0,
            band_3: false,
            band_mult_3: 3.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &[
    "vwap", "upper_1", "lower_1", "upper_2", "lower_2", "upper_3", "lower_3",
];

const DAY: i64 = 86_400;

#[derive(Clone, Debug)]
pub struct State {
    anchor: Anchor,
    hide_on_dwm: bool,
    bands_mode: BandsMode,
    /// Per band, its multiplier while shown.
    bands: [Option<f64>; 3],
    prev_date: Option<f64>,
    /// A period opened: an event anchor's first comes with its first event.
    open: bool,
    cum_pv: f64,
    cum_v: f64,
    cum_p2v: f64,
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let band = |on: bool, mult: f64| on.then_some(mult);
        Self {
            anchor: Anchor::from_word(&p.anchor).unwrap_or(Anchor::Period(Period::Session)),
            hide_on_dwm: p.hide_on_dwm,
            bands_mode: p.bands_mode,
            bands: [
                band(p.band_1, p.band_mult_1),
                band(p.band_2, p.band_mult_2),
                band(p.band_3, p.band_mult_3),
            ],
            prev_date: None,
            open: false,
            cum_pv: 0.0,
            cum_v: 0.0,
            cum_p2v: 0.0,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        let (s, v) = (src, bar.volume);
        if !self.anchor.dated(bar) {
            return;
        }
        if !s.is_finite() {
            // `na(src[1])`: the next bar opens a period, an event's aside.
            if let Anchor::Period(_) = self.anchor {
                self.prev_date = None;
            }
            return;
        }
        if !v.is_finite() {
            return;
        }
        if self.anchor.starts(self.prev_date, bar) {
            (self.cum_pv, self.cum_v, self.cum_p2v) = (0.0, 0.0, 0.0);
            self.open = true;
        }
        self.prev_date = Some(bar.date);
        if !self.open {
            return;
        }
        self.cum_pv += s * v;
        self.cum_v += v;
        self.cum_p2v += s * s * v;

        if self.hide_on_dwm && bar.span >= DAY {
            return;
        }
        let vwap = self.cum_pv / self.cum_v;
        out[0] = vwap;
        if !vwap.is_finite() {
            return;
        }
        let basis = match self.bands_mode {
            BandsMode::Stdev => {
                let var = (self.cum_p2v / self.cum_v - vwap * vwap).max(0.0);
                (vwap + var.sqrt()) - vwap
            }
            BandsMode::Percent => vwap * 0.01,
        };
        for (k, mult) in self.bands.iter().enumerate() {
            if let Some(mult) = mult {
                out[1 + 2 * k] = vwap + basis * mult;
                out[2 + 2 * k] = vwap - basis * mult;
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

    fn bar(date: f64, x: f64) -> Bar {
        Bar {
            high: x,
            low: x,
            close: x,
            volume: 100.0,
            date,
            span: 300,
            ..Bar::default()
        }
    }

    fn run(p: &Params, bars: &[Bar]) -> Vec<[f64; 7]> {
        let mut s = State::new(p);
        bars.iter()
            .map(|b| {
                let mut out = [0.0; 7];
                s.next(b, b.close, &mut out);
                out
            })
            .collect()
    }

    /// An na source mid-session (a plot source's warm-up) reads NaN and the
    /// next bar opens a period, as `na(src[1])`.
    #[test]
    fn the_bar_after_an_na_source_opens_a_period() {
        let d = 20_240_102.0;
        let bars = [bar(d, 10.0), bar(d, f64::NAN), bar(d, 20.0), bar(d, 30.0)];
        let out = run(&Params::default(), &bars);
        assert!(out[1][0].is_nan());
        assert_eq!([out[2][0], out[3][0]], [20.0, 25.0]);
    }

    /// A bar no session holds (a hole) reads NaN and leaves the sums, so the
    /// session's next bar continues them.
    #[test]
    fn a_hole_reads_nan_and_its_session_continues() {
        let d = 20_240_102.0;
        let bars = [bar(d, 10.0), bar(f64::NAN, 50.0), bar(d, 20.0)];
        let out = run(&Params::default(), &bars);
        assert_eq!(out[0][0], 10.0);
        assert!(out[1].iter().all(|v| v.is_nan()));
        assert_eq!(out[2][0], 15.0);
    }

    #[test]
    fn a_sessions_first_bar_bands_are_the_formulas_float_residue() {
        let (high, low, close, volume) = (10.3, 9.9, 10.15, 3258.0);
        let x = (high + low + close) / 3.0;
        let mut s = State::new(&Params::default());
        let mut out = [0.0; 7];
        for date in [20_240_102.0, 20_240_103.0] {
            let bar = Bar {
                high,
                low,
                close,
                volume,
                date,
                ..Bar::default()
            };
            s.next(&bar, x, &mut out);
        }
        let vwap = x * volume / volume;
        let basis = (vwap + (x * x * volume / volume - vwap * vwap).sqrt()) - vwap;
        assert!(basis > 0.0);
        assert_eq!(out[..3], [vwap, vwap + basis, vwap - basis]);
        assert!(out[3..].iter().all(|v| v.is_nan()));
    }

    /// `na(src[1])`: the first loaded bar opens a period,
    /// mid-session or mid-week, for every calendar anchor.
    #[test]
    fn a_mid_period_origin_starts_every_anchor() {
        // Thursday's two bars, then Friday's two.
        let bars = [
            bar(20_261_022.0, 10.0),
            bar(20_261_022.0, 12.0),
            bar(20_261_023.0, 20.0),
            bar(20_261_023.0, 30.0),
        ];
        for (anchor, want) in [
            ("session", [10.0, 11.0, 20.0, 25.0]),
            ("week", [10.0, 11.0, 14.0, 18.0]),
        ] {
            let p = Params {
                anchor: anchor.to_string(),
                ..Params::default()
            };
            let got: Vec<f64> = run(&p, &bars).iter().map(|o| o[0]).collect();
            assert_eq!(got, want, "{anchor}");
        }
    }

    /// No event period opens at the origin: na until
    /// the first marked bar, which resets whatever bar of its date it is.
    #[test]
    fn an_event_anchor_is_na_until_its_first_event_and_resets_on_each() {
        let div = crate::anchor::Event::Dividends.bit();
        let marked = |date, x, events| Bar {
            events,
            ..bar(date, x)
        };
        let bars = [
            bar(20_261_020.0, 10.0),
            marked(20_261_021.0, 20.0, div),
            marked(20_261_021.0, 30.0, div),
            bar(20_261_022.0, 40.0),
            marked(20_261_023.0, 50.0, div),
        ];
        let p = Params {
            anchor: "dividends".to_string(),
            ..Params::default()
        };
        let got: Vec<f64> = run(&p, &bars).iter().map(|o| o[0]).collect();
        assert!(got[0].is_nan());
        assert_eq!(got[1..], [20.0, 25.0, 30.0, 50.0]);
        let splits = Params {
            anchor: "splits".to_string(),
            ..Params::default()
        };
        assert!(run(&splits, &bars).iter().all(|o| o[0].is_nan()));
    }

    #[test]
    fn each_band_is_its_multiple_of_the_basis_and_nan_while_off() {
        let bars = [bar(20_261_022.0, 10.0), bar(20_261_022.0, 12.0)];
        let p = Params {
            band_1: false,
            band_2: true,
            band_mult_2: 2.5,
            band_3: true,
            ..Params::default()
        };
        let o = run(&p, &bars)[1];
        assert!(o[1].is_nan() && o[2].is_nan());
        assert_eq!(o[3..], [13.5, 8.5, 14.0, 8.0]);
        let percent = Params {
            bands_mode: BandsMode::Percent,
            ..p
        };
        let o = run(&percent, &bars)[1];
        assert_eq!(
            o[3..5],
            [11.0 + 11.0 * 0.01 * 2.5, 11.0 - 11.0 * 0.01 * 2.5]
        );
    }

    #[test]
    fn hide_on_dwm_blanks_a_daily_or_longer_series_only() {
        let hide = Params {
            hide_on_dwm: true,
            ..Params::default()
        };
        let intraday = bar(20_261_022.0, 10.0);
        assert_eq!(run(&hide, &[intraday])[0][0], 10.0);
        for span in [DAY, 7 * DAY] {
            let long = Bar { span, ..intraday };
            assert!(run(&hide, &[long])[0].iter().all(|v| v.is_nan()), "{span}");
            assert_eq!(run(&Params::default(), &[long])[0][0], 10.0, "{span}");
        }
    }

    #[test]
    fn an_unknown_bands_mode_is_refused() {
        assert!(stream::step::<State>(&serde_json::json!({"bands_mode": "atr"})).is_err());
    }
}
