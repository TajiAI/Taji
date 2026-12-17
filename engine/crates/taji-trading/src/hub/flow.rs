//! The kernel's order-flow history: `<store root>/flow.db`, a SQLite file in WAL mode
//! (`synchronous = NORMAL`) beside `taji.duckdb` and outside its rebuild, `:memory:` for
//! `Store::memory`; one write connection behind a `Mutex`, reads on their own. Its own
//! `meta.version` (1) migrates in place and never deletes the file. A `datasets` row is a
//! symbol's book (`depth`) or prints (`trades`) whatever the provider; a `segments` row is
//! one zstd body of a dataset's tier over a watched `[from_ms, to_ms)` (a keyframe's equal,
//! `tier_ms` 0; prints `tier_ms` 0 too), stamped `recorded` or `bought` with its provider
//! (and a bought one's pull), keyed `(dataset, tier_ms, from_ms, origin)`, its `size` the
//! body's length. A segment row is its own coverage: there is no span table. A run is a chain
//! of segments of one tier, origin and provider, each `from_ms` the one before's `to_ms`.
//! The tiers are [`TIERS_MS`], each dividing the next; a segment never crosses its tier's
//! [`window_ms`], so none crosses a UTC day.

pub mod codec;
pub mod db;
pub mod fold;
pub mod read;

/// A book's column widths, ms: each divides the next and the window's slice steps divide or are them.
pub const TIERS_MS: [i64; 7] = [100, 1_000, 15_000, 60_000, 900_000, 3_600_000, 86_400_000];
/// How often, ms, a run's minute opens on a keyframe.
pub const KEY_EVERY_MS: i64 = 900_000;

/// A tier's segment window: a minute for 100 ms, 1 s and 15 s; an hour for 60 s and 15 min; a day for 1 h and 1 d.
/// A keyframe's and the prints' tier, 0, is sealed by the minute.
#[must_use]
pub const fn window_ms(tier_ms: i64) -> i64 {
    if tier_ms < 60_000 {
        60_000
    } else if tier_ms < 3_600_000 {
        3_600_000
    } else {
        86_400_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tier_divides_the_next_and_its_window_and_each_window_divides_a_day() {
        for pair in TIERS_MS.windows(2) {
            assert_eq!(pair[1] % pair[0], 0, "{pair:?}");
        }
        for tier in TIERS_MS {
            assert_eq!(window_ms(tier) % tier, 0, "{tier}");
            assert_eq!(86_400_000 % window_ms(tier), 0, "{tier}");
        }
        assert_eq!(window_ms(0), 60_000);
        assert_eq!(KEY_EVERY_MS % window_ms(0), 0);
    }
}
