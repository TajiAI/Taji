//! Test waits: the one hang guard, and the polls that stop at it. A hang guard
//! is never a budget: a correct run never comes near it
//! (`docs/contribute/test-strategy.md`). Behind the `testing` feature, which
//! only `[dev-dependencies]` turn on.

use std::time::{Duration, Instant};

/// The deadline past which a wait is a hang, not a slow machine.
pub const HANG: Duration = Duration::from_secs(60);

/// Polls `done`, yielding the thread between polls, until it holds; panics naming
/// `what` past [`HANG`].
pub fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + HANG;
    while !done() {
        assert!(Instant::now() < end, "{what}: not within {HANG:?}");
        std::thread::yield_now();
    }
}

/// [`until`] for a task: sleeps 5 ms on tokio's clock between polls; the
/// deadline is the wall's, so a paused clock still ends at [`HANG`].
pub async fn until_async(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + HANG;
    while !done() {
        assert!(Instant::now() < end, "{what}: not within {HANG:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_returns_once_done_holds() {
        let mut polls = 0;
        until("three polls", || {
            polls += 1;
            polls == 3
        });
        assert_eq!(polls, 3);
    }

    #[tokio::test]
    async fn until_async_returns_once_done_holds() {
        let mut polls = 0;
        until_async("three polls", || {
            polls += 1;
            polls == 3
        })
        .await;
        assert_eq!(polls, 3);
    }
}
