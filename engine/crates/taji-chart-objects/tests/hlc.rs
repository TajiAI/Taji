//! HLC clock invariants.
//!
//! The monotonicity properties the rest of the chart-objects framework (the
//! undo log onward) relies on:
//!
//! 1. `now()` is strictly monotonic: across calls on a running wall clock, on
//!    wall-ms ties (the logical counter ticks), and across a backward step.
//! 2. `observe(remote)` advances past the remote.
//! 3. `Ord` is lexicographic `(wall_ms, logical, node)`.
//!
//! There is no concurrent-spawn test: it would need either a multi-threaded
//! tokio runtime dev-dependency (`rt-multi-thread` feature) or
//! `std::thread::spawn` + `Arc<HlcClock>` machinery, and the deterministic
//! tests below already cover the same invariants. CRDT cross-node sync is
//! out of scope.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use taji_chart_objects::hlc::{HlcClock, HybridLogicalClock, NodeId};

#[test]
fn now_always_advances_on_a_running_a_frozen_and_a_backward_wall_clock() {
    let clock = HlcClock::new();
    let mut prev = clock.now();
    for _ in 0..1000 {
        let next = clock.now();
        assert!(
            next > prev,
            "HLC must be strictly monotonic across now() calls (prev={prev:?}, next={next:?})"
        );
        prev = next;
    }

    // Frozen: every now() call sees the same wall_ms.
    let clock = HlcClock::new_with_clock(|| 12_345);
    let a = clock.now();
    let b = clock.now();
    let c = clock.now();
    assert_eq!(
        a.wall_ms, b.wall_ms,
        "frozen wall clock — wall_ms must match"
    );
    assert_eq!(
        b.wall_ms, c.wall_ms,
        "frozen wall clock — wall_ms must match"
    );
    assert!(b.logical > a.logical, "logical must tick when wall_ms ties");
    assert!(c.logical > b.logical, "logical must tick when wall_ms ties");

    // Stepped backward, as by an NTP nudge or a VM resume into an older host clock.
    let counter = Arc::new(AtomicU64::new(1_000_000)); // start at 1M ms
    let counter_for_clock = Arc::clone(&counter);
    let clock = HlcClock::new_with_clock(move || counter_for_clock.load(Ordering::Acquire));

    let before = clock.now();
    counter.store(500_000, Ordering::Release); // wall clock jumps 500_000 ms backward
    let after = clock.now();

    assert!(
        after > before,
        "HLC must not regress when the wall clock goes backward (before={before:?}, after={after:?})"
    );
    assert!(
        after.wall_ms >= before.wall_ms,
        "wall_ms must be monotonic via max(wall, last)"
    );
}

#[test]
fn hlc_observe_advances_past_remote() {
    let clock = HlcClock::new();
    let local_first = clock.now();
    let remote = HybridLogicalClock {
        wall_ms: local_first.wall_ms + 1_000_000, // 1000 sec in the future
        logical: 5,
        node: NodeId(99),
    };
    let post = clock.observe(remote);
    assert!(
        post > remote,
        "post-observe local HLC must dominate remote (post={post:?}, remote={remote:?})"
    );
    assert!(
        post.wall_ms >= remote.wall_ms,
        "wall_ms must advance to at least the remote's wall_ms"
    );
}

#[test]
fn hlc_ord_matches_lamport() {
    // Lexicographic (wall_ms, logical, node) ordering.
    let a = HybridLogicalClock {
        wall_ms: 1,
        logical: 0,
        node: NodeId(0),
    };
    let b = HybridLogicalClock {
        wall_ms: 1,
        logical: 1,
        node: NodeId(0),
    };
    let c = HybridLogicalClock {
        wall_ms: 1,
        logical: 1,
        node: NodeId(1),
    };
    let d = HybridLogicalClock {
        wall_ms: 2,
        logical: 0,
        node: NodeId(0),
    };
    assert!(a < b, "logical breaks tie when wall_ms matches");
    assert!(b < c, "node breaks tie when wall_ms + logical match");
    assert!(c < d, "wall_ms dominates lower-order fields");
}
