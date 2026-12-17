//! Injectable time source Closed set: live `Wall` or replay-driven
//! `Virtual`. The core (actor/reconcile/halt) holds a read-only `Clock`; only the
//! feed/driver that OWNS the `Arc<VirtualClock>` can advance it, so a seat
//! or actor can never move time.
//!
//! `Wall` reads `taji_brokerage::clock`; the workspace `clippy.toml` disallows
//! any other wall-clock read so a virtual clock can never reach a live daemon
//! via a stray one.

use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub enum Clock {
    Wall,
    Virtual(Arc<VirtualClock>),
}

impl Clock {
    pub fn now(&self) -> jiff::Timestamp {
        match self {
            Clock::Wall => taji_brokerage::clock::now(),
            Clock::Virtual(v) => v.now(),
        }
    }
    pub fn is_wall(&self) -> bool {
        matches!(self, Clock::Wall)
    }
    /// Resolve at the first instant `now() >= t`.
    ///
    /// `Wall` is a real sleep in passes of at most 30 s, each reading the wall
    /// again: a wall stepped back is slept on until it reads `t`, and one
    /// stepped forward, or a machine that slept, is late by a pass at most. `Virtual`
    /// wakes on every `set`/`advance` of the
    /// owning clock, so a periodic task can wait on REPLAY time rather than on
    /// the wall -- which is the only way a task whose period is measured in
    /// minutes ever runs during a replay that crosses a session in seconds.
    /// Read-only still: a waiter cannot move the clock it waits on.
    pub async fn sleep_until(&self, t: jiff::Timestamp) {
        match self {
            Clock::Wall => loop {
                let now = taji_brokerage::clock::now();
                if t <= now {
                    return;
                }
                let Ok(d) = std::time::Duration::try_from(t - now) else {
                    return;
                };
                tokio::time::sleep(nap(d)).await;
            },
            Clock::Virtual(v) => {
                // Subscribe BEFORE the first read, so a `set` landing between the
                // read and the await is not lost.
                let mut rx = v.changed.subscribe();
                loop {
                    if v.now() >= t {
                        return;
                    }
                    // `Err` is the sender dropped, which cannot happen while `v`
                    // is held -- return rather than spin.
                    if rx.changed().await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// Read-write virtual clock. WRITE capability (`set`/`advance`) stays with the
/// owner of the `Arc`; the core sees only `Clock` and can only read `now()`.
pub struct VirtualClock {
    now: Mutex<jiff::Timestamp>,
    /// Bumped on every move of `now`, so [`Clock::sleep_until`]'s waiters can
    /// re-read it. A counter and not the instant itself: the waiters compare
    /// against `now()` under the mutex, and a `watch` of the timestamp would be
    /// a second copy of the same truth.
    changed: tokio::sync::watch::Sender<u64>,
}

impl VirtualClock {
    pub fn new(start: jiff::Timestamp) -> Self {
        Self {
            now: Mutex::new(start),
            changed: tokio::sync::watch::channel(0).0,
        }
    }
    pub fn now(&self) -> jiff::Timestamp {
        *self.now.lock().unwrap()
    }
    pub fn set(&self, t: jiff::Timestamp) {
        *self.now.lock().unwrap() = t;
        self.changed.send_modify(|v| *v += 1);
    }
    pub fn advance(&self, secs: i64) {
        use jiff::ToSpan;
        {
            let mut g = self.now.lock().unwrap();
            *g = g
                .checked_add(secs.seconds())
                .expect("virtual clock advance cannot overflow trading-era timestamps");
        }
        self.changed.send_modify(|v| *v += 1);
    }
}

/// How long one pass of a wall sleep waits out of `left`.
fn nap(left: std::time::Duration) -> std::time::Duration {
    left.min(std::time::Duration::from_secs(30))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The timer counts no time a machine slept and nothing of a wall stepped forward, so a
    /// wall sleep reads the wall again at least every 30 s.
    #[test]
    fn a_wall_sleep_naps_at_most_thirty_seconds() {
        let secs = std::time::Duration::from_secs;
        assert_eq!(nap(secs(3600)), secs(30));
        assert_eq!(nap(secs(7)), secs(7));
    }

    #[test]
    fn virtual_clock_advances_and_wall_is_wall() {
        let start: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let vc = Arc::new(VirtualClock::new(start));
        let c = Clock::Virtual(vc.clone());
        assert!(!c.is_wall());
        assert_eq!(c.now(), start);
        vc.advance(60);
        assert_eq!(c.now(), "2026-07-06T14:31:00Z".parse().unwrap());
        assert!(Clock::Wall.is_wall());
    }

    #[tokio::test]
    async fn virtual_sleep_until_wakes_on_set_and_returns_when_already_past() {
        let start: jiff::Timestamp = "2026-09-01T20:05:00Z".parse().unwrap();
        let target: jiff::Timestamp = "2026-09-01T20:06:00Z".parse().unwrap();
        let vc = Arc::new(VirtualClock::new(start));
        let c = Clock::Virtual(vc.clone());
        let waiter = tokio::spawn({
            let c = c.clone();
            async move { c.sleep_until(target).await }
        });
        // Two moves, the first still short of the target: a waiter woken early
        // must go back to waiting rather than resolve.
        vc.set("2026-09-01T20:05:30Z".parse().unwrap());
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished(), "20:05:30 is not yet 20:06");
        vc.advance(30);
        waiter
            .await
            .expect("the waiter resolves once the clock reaches the instant");
        // Already past: resolves without any further move.
        c.sleep_until(start).await;
    }

    #[tokio::test]
    async fn wall_sleep_until_returns_promptly_for_a_past_instant() {
        let past: jiff::Timestamp = "2020-01-01T00:00:00Z".parse().unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            Clock::Wall.sleep_until(past),
        )
        .await
        .expect("a past instant is not slept on");
    }
}
