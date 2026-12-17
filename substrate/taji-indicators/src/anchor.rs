//! Anchor periods: whether a bar starts a new one, for every anchored
//! consumer (built-in VWAP, a script's `input.anchor`, a plugin).
//!
//! A period is a calendar span of session dates. Week and Month start on the
//! period's first bar by trade date, so a holiday-shifted first day is still
//! the period's first bar. An [`Event`] is a corporate event the host marks on
//! each bar of its session date ([`Bar::events`]); the compute never reads
//! data itself. A time anchor ([`since`]) is one period from a picked instant.

use crate::primitives::civil;
use crate::stream::Bar;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Session,
    Week,
    Month,
    Quarter,
    Year,
    Decade,
    Century,
}

impl Period {
    pub const WORDS: &'static [&'static str] = &[
        "session", "week", "month", "quarter", "year", "decade", "century",
    ];

    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "session" => Self::Session,
            "week" => Self::Week,
            "month" => Self::Month,
            "quarter" => Self::Quarter,
            "year" => Self::Year,
            "decade" => Self::Decade,
            "century" => Self::Century,
            _ => return None,
        })
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
            Self::Decade => "decade",
            Self::Century => "century",
        }
    }
}

/// A corporate event an anchor restarts on, and a script's `data.events` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Earnings,
    Dividends,
    Splits,
}

impl Event {
    pub const ALL: [Self; 3] = [Self::Earnings, Self::Dividends, Self::Splits];

    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.word() == word)
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Earnings => "earnings",
            Self::Dividends => "dividends",
            Self::Splits => "splits",
        }
    }

    /// Its bit in [`Bar::events`].
    #[must_use]
    pub fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// What restarts an anchored figure: a calendar period or a corporate event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Period(Period),
    Event(Event),
}

impl Anchor {
    /// [`Period::WORDS`], then each [`Event`]'s.
    pub const WORDS: &'static [&'static str] = &[
        "session",
        "week",
        "month",
        "quarter",
        "year",
        "decade",
        "century",
        "earnings",
        "dividends",
        "splits",
    ];

    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Period::from_word(word)
            .map(Self::Period)
            .or_else(|| Event::from_word(word).map(Self::Event))
    }

    /// Whether `bar` starts a new period after a bar of session date
    /// `prev_date` (`None` at the origin): a period's [`starts`]; an event's
    /// first bar on a session date it marks. Unlike a period, the origin opens
    /// no event period unless it is marked.
    #[must_use]
    pub fn starts(self, prev_date: Option<f64>, bar: &Bar) -> bool {
        match self {
            Self::Period(p) => starts(p, prev_date, bar),
            Self::Event(e) => {
                bar.events & e.bit() != 0
                    && bar.date.is_finite()
                    && prev_date.is_none_or(|prev| prev != bar.date)
            }
        }
    }

    /// Whether `bar` has a session date it can read.
    #[must_use]
    pub fn dated(self, bar: &Bar) -> bool {
        match self {
            Self::Period(p) => period_of(p, bar.date).is_some(),
            Self::Event(_) => bar.date.is_finite(),
        }
    }
}

/// The `yyyymmdd` of the calendar start of `period`'s span holding session date `date`
/// (Session: `date` itself); `None` on a NaN or malformed date.
#[must_use]
pub fn period_of(period: Period, date: f64) -> Option<f64> {
    let (year, month, _) = civil::ymd(date)?;
    let first = |y: i32, m: u32| civil::ymd_to_yyyymmdd(y, m, 1);
    Some(match period {
        Period::Session => date,
        Period::Week => return civil::week_anchor(date),
        Period::Month => first(year, month),
        Period::Quarter => first(year, (month - 1) / 3 * 3 + 1),
        Period::Year => first(year, 1),
        Period::Decade => first(year - year % 10, 1),
        Period::Century => first(year - year % 100, 1),
    })
}

/// Whether `bar` starts a new period: with `prev_date` (the previous bar's session date), its period
/// differs; without (the origin bar), always, as `na(src[1])` opens one on the first bar.
#[must_use]
pub fn starts(period: Period, prev_date: Option<f64>, bar: &Bar) -> bool {
    let Some(this) = period_of(period, bar.date) else {
        return false;
    };
    prev_date.is_none_or(|prev| period_of(period, prev).is_some_and(|p| p != this))
}

/// A time anchor's `starts` and `period_start` on the bar opening at `time`
/// (UTC seconds): one period from the first bar opening at or after `at` (UTC
/// milliseconds; `None` starts none), never reset; `held` is the previous
/// bar's `period_start`, NaN outside the period. `period_start` is the start
/// bar's open.
#[must_use]
pub fn since(at: Option<i64>, held: Option<f64>, time: i64) -> (bool, f64) {
    match held.filter(|p| !p.is_nan()) {
        Some(start) => (false, start),
        None if at.is_some_and(|at| time.saturating_mul(1000) >= at) => (true, time as f64),
        None => (false, f64::NAN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(date: f64, opens: bool) -> Bar {
        Bar {
            date,
            opens,
            ..Bar::default()
        }
    }

    #[test]
    fn period_of_a_date() {
        let d = 20_261_022.0;
        let at = |p| period_of(p, d);
        assert_eq!(at(Period::Session), Some(20_261_022.0));
        assert_eq!(at(Period::Week), Some(20_261_019.0));
        assert_eq!(at(Period::Month), Some(20_261_001.0));
        assert_eq!(at(Period::Quarter), Some(20_261_001.0));
        assert_eq!(at(Period::Year), Some(20_260_101.0));
        assert_eq!(at(Period::Decade), Some(20_200_101.0));
        assert_eq!(at(Period::Century), Some(20_000_101.0));
        assert_eq!(period_of(Period::Week, f64::NAN), None);
        assert_eq!(period_of(Period::Session, 20_260_231.0), None);
    }

    #[test]
    fn starts_with_a_previous_date() {
        let starts = |p, prev, date| starts(p, Some(prev), &bar(date, false));
        assert!(starts(Period::Week, 20_261_016.0, 20_261_019.0));
        // Labor Day week begins on Tuesday.
        assert!(starts(Period::Week, 20_260_904.0, 20_260_908.0));
        assert!(!starts(Period::Week, 20_261_021.0, 20_261_022.0));
        assert!(starts(Period::Quarter, 20_260_331.0, 20_260_401.0));
        assert!(!starts(Period::Quarter, 20_260_430.0, 20_260_501.0));
        assert!(starts(Period::Session, 20_261_021.0, 20_261_022.0));
        assert!(!starts(Period::Week, 20_261_021.0, f64::NAN));
        assert!(!starts(Period::Week, f64::NAN, 20_261_022.0));
    }

    #[test]
    fn anchor_words_are_the_periods_then_the_events() {
        let words: Vec<&str> = Period::WORDS
            .iter()
            .copied()
            .chain(Event::ALL.map(Event::word))
            .collect();
        assert_eq!(Anchor::WORDS, words);
        for &word in Anchor::WORDS {
            assert!(Anchor::from_word(word).is_some(), "{word}");
        }
    }

    #[test]
    fn an_event_starts_on_the_first_marked_bar_of_its_date_only() {
        let dividends = Anchor::Event(Event::Dividends);
        let marked = |date, events| Bar {
            date,
            events,
            ..Bar::default()
        };
        let d = 20_261_022.0;
        let div = Event::Dividends.bit();
        assert!(!dividends.starts(None, &marked(d, 0)));
        assert!(dividends.starts(None, &marked(d, div)));
        assert!(dividends.starts(Some(d - 1.0), &marked(d, div)));
        assert!(!dividends.starts(Some(d), &marked(d, div)));
        assert!(!dividends.starts(Some(d - 1.0), &marked(d, Event::Splits.bit())));
        assert!(!dividends.starts(None, &marked(f64::NAN, div)));
    }

    #[test]
    fn every_period_starts_at_the_origin() {
        let origin = |p, date, opens| starts(p, None, &bar(date, opens));
        for &word in Period::WORDS {
            let p = Period::from_word(word).unwrap();
            // Mid-week, mid-session: the first loaded bar opens a period.
            assert!(origin(p, 20_261_021.0, false), "{word}");
            assert!(origin(p, 20_261_019.0, true), "{word}");
            assert!(!origin(p, f64::NAN, true), "{word}");
        }
    }

    #[test]
    fn a_time_anchor_starts_once_on_the_first_bar_at_or_after_its_instant() {
        let at = Some(1_700_000_900_000);
        let mut held = None;
        let got: Vec<(bool, f64)> = [1_700_000_000, 1_700_000_600, 1_700_001_200, 1_700_001_800]
            .map(|t| {
                let r = since(at, held, t);
                held = Some(r.1);
                r
            })
            .into();
        assert!(got[..2].iter().all(|r| !r.0 && r.1.is_nan()), "{got:?}");
        assert_eq!(got[2], (true, 1_700_001_200.0));
        assert_eq!(got[3], (false, 1_700_001_200.0));
        assert_eq!(since(at, None, 1_700_000_900), (true, 1_700_000_900.0));
        assert!(since(None, None, 1_700_001_200).1.is_nan());
    }
}
