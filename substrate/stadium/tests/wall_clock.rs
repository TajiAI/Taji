//! [`Clock::Wall`]'s sleep against a wall that does not keep pace with
//! tokio's timer. This binary's wall is pinned frozen: it reads as a wall
//! stepped back by every moment slept.

use stadium::clock::Clock;

const PIN: &str = "2026-07-06T15:00:00Z";

/// A sleep whose timer ends while the wall still reads before the instant
/// sleeps again: it resolves only once the wall reads the instant.
#[tokio::test(start_paused = true)]
async fn a_wall_sleep_resolves_only_once_the_wall_reads_its_instant() {
    taji_types::clock::pin_process(PIN);
    let at = PIN.parse::<jiff::Timestamp>().unwrap() + jiff::SignedDuration::from_millis(50);
    let slept = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        Clock::Wall.sleep_until(at),
    )
    .await;
    assert!(slept.is_err(), "resolved at {} for {at}", Clock::Wall.now());
}
