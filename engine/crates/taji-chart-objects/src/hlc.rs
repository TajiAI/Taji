//! Hybrid Logical Clock — process-local monotonic timestamps for the
//! undo log.
//!
//! Implements the HLC algorithm of Kulkarni et al. (2014) "Logical Physical
//! Clocks and Consistent Snapshots in Globally Distributed Databases" § 3.3,
//! simplified for Taji's use case (a process-local undo log).
//!
//! Reference implementations cross-validated:
//! - TigerBeetle `src/clocks/hlc.zig` (~120 lines)
//! - CockroachDB `pkg/util/hlc/hlc.go` (~250 lines)
//!
//! ## Why standalone instead of the `uhlc` crate
//!
//! `uhlc` is ~500 lines carrying its own UUID dependency, configurable
//! delta-max-drift policy, and async timestamp APIs Taji does not need.
//! The HLC algorithm itself is ~80 lines, so vendoring is a one-time
//! cost that avoids a future migration tax as our needs diverge from
//! upstream. Taji needs only `now()`, `observe(remote)`, and `Ord` for
//! sort — all delivered here.
//!
//! ## Concurrency primitive choice — `Mutex<HybridLogicalClock>`
//!
//! HLC timestamps are minted once per `ChartCommand` (sub-Hz in typical
//! interactive use; bursts during paste/import are still bounded by the
//! command bus throughput). At that rate a ~10 ns mutex acquire is
//! irrelevant; a lock-free `AtomicU64` packed-state design is more subtle
//! to verify and forces a wall-ms truncation to 32 bits (rollover in 2106
//! at the millisecond epoch). The mutex variant stores the full
//! `HybridLogicalClock` value and avoids both issues. Revisit only if
//! profiling shows a hot-path bottleneck.
//!
//! ## NodeId minting
//!
//! `NodeId` is a `u16` process-unique tiebreaker minted at `HlcClock::new()`.
//! It breaks wall-ms+logical ties deterministically. The `u16` is derived
//! from the low 16 bits of a fresh `Uuid::now_v7()` to avoid pulling
//! `rand` as a direct crate dependency.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use uuid::Uuid;

/// Hybrid Logical Clock timestamp. Combines a wall-clock millisecond reading
/// with a logical counter for sub-millisecond disambiguation and a node-id
/// tiebreaker, producing a value that is:
///
/// - **Strictly orderable** — total order via lexicographic
///   `(wall_ms, logical, node)` comparison; `Ord` is derived to match.
/// - **Monotonic across `now()` calls on a single `HlcClock`** — even when
///   the underlying wall clock steps backward (NTP nudge, VM resume).
/// - **Monotonic across `observe(remote)` calls** — the local clock
///   never returns a value `<=` the observed remote.
///
/// The three-field layout is the standard Kulkarni 2014 § 3.3 shape:
/// `wall_ms` carries physical time, `logical` ticks up on wall-ms ties to
/// preserve causality within a single millisecond, and `node` provides a
/// deterministic tiebreaker for the rare same-millisecond + same-logical
/// case (most relevant once CRDT cross-node sync ships).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HybridLogicalClock {
    /// Unix-epoch milliseconds. Bounded monotonic via `max(wall_now, last.wall_ms)`
    /// on every `now()` / `observe()`, so a backward wall-clock step never
    /// rewinds the HLC.
    pub wall_ms: u64,
    /// Sub-millisecond logical counter. Increments on wall-ms tie; resets to 0
    /// when wall-ms advances.
    pub logical: u32,
    /// Process-unique tiebreaker minted at `HlcClock::new()`.
    pub node: NodeId,
}

/// Process-local node identifier for HLC tiebreaking. A random `u16` minted at
/// [`HlcClock::new()`]. Sufficient for v1 (process-local undo log only); CRDT
/// cross-node use will need stronger node identity. See the module
/// rustdoc § "NodeId minting" for the migration path.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u16);

impl NodeId {
    /// Mint a fresh `NodeId` by truncating the low 16 bits of a `Uuid::now_v7()`.
    /// Using v7 (not v4) costs nothing extra here — both are 128-bit — and
    /// avoids adding `rand` as a direct dependency of this crate.
    #[must_use]
    #[allow(clippy::new_without_default)] // mints fresh randomness; Default would silently fire
    pub fn new() -> Self {
        let bytes = Uuid::now_v7().into_bytes();
        // Low 16 bits of the UUID are part of the random "rand_b" tail per RFC 9562,
        // so truncation preserves entropy.
        let lo = u16::from_be_bytes([bytes[14], bytes[15]]);
        Self(lo)
    }
}

/// Hybrid Logical Clock generator. Owns the monotonic `last` state across
/// `now()` / `observe()` calls. One instance per process; injectable wall
/// clock via [`HlcClock::new_with_clock`] for deterministic testing.
///
/// Internally a `Mutex<HybridLogicalClock>` per the module rustdoc
/// § "Concurrency primitive choice".
pub struct HlcClock {
    last: Mutex<HybridLogicalClock>,
    node: NodeId,
    wall_clock: Box<dyn Fn() -> u64 + Send + Sync>,
}

impl HlcClock {
    /// Construct a new HLC clock with a fresh random `NodeId` and the real
    /// system wall clock (`SystemTime::now()` → unix epoch ms, saturating to 0
    /// for pre-epoch system clocks). Pre-epoch wall clocks are a "should never
    /// happen on a production system" condition, but crashing the engine over
    /// a misconfigured RTC is gratuitous — `saturating_sub` semantics keep the
    /// monotonic invariant intact (the next `max(wall, last)` step recovers
    /// once the OS clock corrects).
    #[must_use]
    #[allow(clippy::new_without_default)] // mints fresh randomness via NodeId::new
    pub fn new() -> Self {
        Self::new_with_clock(default_wall_clock)
    }

    /// Construct with an injected wall-clock fn. Intended for tests that need
    /// to simulate NTP regression (wall clock stepping backward) or frozen
    /// time without race-prone real `sleep`s.
    #[must_use]
    pub fn new_with_clock(wall_clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        let node = NodeId::new();
        let now = wall_clock();
        let last = HybridLogicalClock {
            wall_ms: now,
            logical: 0,
            node,
        };
        Self {
            last: Mutex::new(last),
            node,
            wall_clock: Box::new(wall_clock),
        }
    }

    /// The `NodeId` this clock mints into every timestamp.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// Mint a new HLC timestamp.
    ///
    /// Algorithm (Kulkarni 2014 § 3.3 "Send / local"):
    /// 1. `wall_now = wall_clock()`
    /// 2. `new_wall = max(wall_now, last.wall_ms)` — never step backward.
    /// 3. If `new_wall == last.wall_ms`: `logical = last.logical + 1` (sub-ms
    ///    advancement). Otherwise: `logical = 0`.
    /// 4. Update `last` to the new value and return it.
    pub fn now(&self) -> HybridLogicalClock {
        let wall_now = (self.wall_clock)();
        let mut last = self
            .last
            .lock()
            .expect("invariant: hlc mutex never poisoned (no panic inside critical section)");

        let new_wall = wall_now.max(last.wall_ms);
        let new_logical = if new_wall == last.wall_ms {
            last.logical
                .checked_add(1)
                .expect("invariant: logical counter never overflows u32 within a single wall_ms")
        } else {
            0
        };

        let next = HybridLogicalClock {
            wall_ms: new_wall,
            logical: new_logical,
            node: self.node,
        };
        *last = next;
        next
    }

    /// Observe a remote HLC and advance the local clock so subsequent
    /// `now()` / `observe()` calls dominate both `last` and `remote`.
    /// Returns the post-observe local HLC.
    ///
    /// Algorithm (Kulkarni 2014 § 3.3 "Receive"):
    /// 1. `wall_now = wall_clock()`
    /// 2. `new_wall = max(wall_now, last.wall_ms, remote.wall_ms)`
    /// 3. Logical advances depending on which inputs tied `new_wall`:
    ///    - both `last` and `remote` tied: `max(last.logical, remote.logical) + 1`
    ///    - only `last` tied: `last.logical + 1`
    ///    - only `remote` tied: `remote.logical + 1`
    ///    - neither tied (wall_now strictly newer): `0`
    /// 4. Update `last` to the new value and return it.
    pub fn observe(&self, remote: HybridLogicalClock) -> HybridLogicalClock {
        let wall_now = (self.wall_clock)();
        let mut last = self
            .last
            .lock()
            .expect("invariant: hlc mutex never poisoned (no panic inside critical section)");

        let new_wall = wall_now.max(last.wall_ms).max(remote.wall_ms);
        let last_tied = new_wall == last.wall_ms;
        let remote_tied = new_wall == remote.wall_ms;
        let new_logical =
            match (last_tied, remote_tied) {
                (true, true) => last.logical.max(remote.logical).checked_add(1).expect(
                    "invariant: logical counter never overflows u32 within a single wall_ms",
                ),
                (true, false) => last.logical.checked_add(1).expect(
                    "invariant: logical counter never overflows u32 within a single wall_ms",
                ),
                (false, true) => remote.logical.checked_add(1).expect(
                    "invariant: logical counter never overflows u32 within a single wall_ms",
                ),
                (false, false) => 0,
            };

        let next = HybridLogicalClock {
            wall_ms: new_wall,
            logical: new_logical,
            node: self.node,
        };
        *last = next;
        next
    }
}

fn default_wall_clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
