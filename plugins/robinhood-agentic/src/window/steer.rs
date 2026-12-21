//! What bounds the window's steering, kept in `Shared` across Chrome lives: a budget of steers per rolling minute
//! and day ([`Cap::limit`]), and a ring of steer-backs whose tenth within 30 minutes stops steering until Reopen.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

use super::refusals::{Blocked, Cap};

/// Steer-backs within [`BACKS_SPAN`] that stop steering.
const BACKS: usize = 10;
const BACKS_SPAN: Duration = Duration::from_secs(30 * 60);

/// Each steer spent over the last day, oldest first.
#[derive(Default)]
pub(crate) struct Budget(VecDeque<Instant>);

impl Budget {
    /// The cap a steer at `now` would pass, and when the first steer it counts ages out; the later reset if both.
    pub(crate) fn capped(&self, now: Instant) -> Option<Blocked> {
        [Cap::Minute, Cap::Day]
            .into_iter()
            .filter_map(|cap| {
                let (steers, span) = cap.limit();
                let within = (self.0.iter().rev())
                    .take_while(|t| now.saturating_duration_since(**t) < span)
                    .count();
                (within >= steers).then(|| (self.0[self.0.len() - steers] + span, cap))
            })
            .max_by_key(|(until, _)| *until)
            .map(|(until, cap)| Blocked::Capped { cap, until })
    }

    /// The steers spent over the last day.
    #[cfg(test)]
    pub(crate) fn spent(&self) -> usize {
        self.0.len()
    }

    /// A steer at `now` spent, or the cap it would pass.
    pub(crate) fn spend(&mut self, now: Instant) -> Result<(), Blocked> {
        if let Some(capped) = self.capped(now) {
            return Err(capped);
        }
        let (_, day) = Cap::Day.limit();
        while self
            .0
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= day)
        {
            self.0.pop_front();
        }
        self.0.push_back(now);
        Ok(())
    }
}

/// Each steer-back within the last 30 minutes, oldest first: a return to Taji's layout, or a re-steer of a symbol
/// the chart's button had confirmed.
#[derive(Default)]
pub(crate) struct Backs(VecDeque<Instant>);

impl Backs {
    /// One steer-back at `now`: whether it is the tenth within 30 minutes.
    pub(crate) fn back(&mut self, now: Instant) -> bool {
        while self
            .0
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > BACKS_SPAN)
        {
            self.0.pop_front();
        }
        self.0.push_back(now);
        self.0.len() >= BACKS
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn the_21st_steer_in_a_minute_is_capped_until_the_first_ages_out() {
        let t0 = Instant::now();
        let mut budget = Budget::default();
        for i in 0..20 {
            assert_eq!(budget.spend(t0 + i * S), Ok(()), "steer {i}");
        }
        let capped = Blocked::Capped {
            cap: Cap::Minute,
            until: t0 + 60 * S,
        };
        assert_eq!(budget.spend(t0 + 30 * S), Err(capped));
        assert_eq!(
            budget.capped(t0 + 59 * S),
            Some(capped),
            "refused, not spent"
        );
        assert_eq!(budget.spend(t0 + 60 * S), Ok(()), "the first aged out");
        assert_eq!(
            budget.spend(t0 + 60 * S),
            Err(Blocked::Capped {
                cap: Cap::Minute,
                until: t0 + 61 * S
            }),
            "the second ages out next"
        );
    }

    #[test]
    fn the_1001st_steer_in_a_day_is_capped_until_the_first_ages_out() {
        let t0 = Instant::now();
        let mut budget = Budget::default();
        for i in 0..1000 {
            assert_eq!(budget.spend(t0 + i * 3 * S), Ok(()), "steer {i}");
        }
        let day = 24 * 3600 * S;
        let capped = Blocked::Capped {
            cap: Cap::Day,
            until: t0 + day,
        };
        assert_eq!(budget.spend(t0 + 3600 * S), Err(capped));
        assert_eq!(budget.capped(t0 + day - S), Some(capped));
        assert_eq!(budget.spend(t0 + day), Ok(()), "the first aged out");
    }

    #[test]
    fn ten_steer_backs_within_30_minutes_stop_and_ten_over_31_do_not() {
        let t0 = Instant::now();
        let mut backs = Backs::default();
        assert!(!backs.back(t0));
        for i in 2..10 {
            assert!(!backs.back(t0 + i * 60 * S), "steer-back at {i} min");
        }
        assert!(!backs.back(t0 + 31 * 60 * S), "the first aged out");
        assert!(backs.back(t0 + 32 * 60 * S), "ten within 30 minutes");
        backs.clear();
        assert!(!backs.back(t0 + 33 * 60 * S), "cleared");
    }
}
