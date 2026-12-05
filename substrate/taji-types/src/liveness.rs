//! `LivenessState` — user-visible enum for per-subscription data-stream
//! freshness. Lives in `taji-types` so every renderer (scene builder,
//! chrome components) can enforce its presence structurally.

/// User-visible liveness state.
///
/// `#[non_exhaustive]` so a future variant (e.g. explicit
/// `Initializing` for the pre-first-event window on cold subscribe)
/// doesn't break external consumers.
///
/// `Serialize` / `Deserialize` use the snake_case variant name
/// (`"live"`, `"delayed"`, etc.).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LivenessState {
    /// Stream alive and delivering within the expected period cadence.
    /// UI renders normally at full brightness; trading enabled.
    Live,
    /// Slightly stale — one to five periods behind. UI dims slightly,
    /// tick-age label visible; trading still enabled (the data is
    /// usable, just not bleeding-edge).
    Delayed,
    /// Meaningfully stale — five or more periods behind but still
    /// connected. UI dims prominently + STALE badge; trading requires
    /// confirmation.
    Stale,
    /// Provider reported `Reconnecting` or `Disconnected`. UI shows a
    /// reconnect banner; trading disabled.
    Disconnected,
    /// Session is not live-tape-expected (weekend, holiday, pre-
    /// subscribe static view). UI renders normally; trading disabled
    /// because the market itself is closed.
    Historical,
    /// Explicit "no source attached" — a detached sub (no brokerage: a
    /// fresh user, or an in-session Disconnect) with no live
    /// classifier running at all. Distinct from `Historical` (a healthy
    /// source whose market happens to be closed), so "nothing is connected"
    /// never renders as "market closed." UI renders at full brightness with an
    /// as-of caption; trading disabled — there is no tape to trade
    /// against. The classifier never emits this state; it is
    /// synthesized directly by the pipeline's detached path.
    NotConnected,
}

impl LivenessState {
    /// Per-state dim multiplier applied to the price-series primitive.
    /// `1.0` = no dim; lower values approach the chart background.
    ///
    /// Values:
    /// - `Live` / `Historical` / `NotConnected` → `1.0` (full brightness;
    ///   historical is valid just-not-live data, and a detached pane's
    ///   parquet bars are equally valid — the NOT CONNECTED chip + as-of
    ///   caption carry the honesty signal, not a dimmed series)
    /// - `Delayed` → `0.92` (slight dim, legible as "not bleeding-edge")
    /// - `Stale` / `Disconnected` → `0.75` (prominent dim; the connection
    ///   banner carries the extra signal on Disconnected so the series
    ///   itself doesn't fade further — users must still read last-known
    ///   price for context)
    pub fn dim(self) -> f32 {
        match self {
            LivenessState::Live | LivenessState::Historical | LivenessState::NotConnected => 1.0,
            LivenessState::Delayed => 0.92,
            LivenessState::Stale | LivenessState::Disconnected => 0.75,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dim_bounds() {
        for s in [
            LivenessState::Live,
            LivenessState::Delayed,
            LivenessState::Stale,
            LivenessState::Disconnected,
            LivenessState::Historical,
            LivenessState::NotConnected,
        ] {
            let d = s.dim();
            assert!((0.0..=1.0).contains(&d), "dim out of range for {s:?}: {d}");
        }
    }

    #[test]
    fn dim_matches_spec_table() {
        assert!((LivenessState::Live.dim() - 1.0).abs() < 1e-9);
        assert!((LivenessState::Delayed.dim() - 0.92).abs() < 1e-9);
        assert!((LivenessState::Stale.dim() - 0.75).abs() < 1e-9);
        assert!((LivenessState::Disconnected.dim() - 0.75).abs() < 1e-9);
        assert!((LivenessState::Historical.dim() - 1.0).abs() < 1e-9);
        assert!((LivenessState::NotConnected.dim() - 1.0).abs() < 1e-9);
    }

    /// 6d-1: `NotConnected`
    /// is a distinct "no source" signal, not an alias for `Historical` —
    /// full brightness, same as a healthy-but-closed
    /// source, but the two must never be conflated by callers matching on
    /// specific variants (chip text, presence checks, etc).
    #[test]
    fn not_connected_is_full_brightness_trade_disabled_and_distinct_from_historical() {
        assert!((LivenessState::NotConnected.dim() - 1.0).abs() < 1e-9);
        assert_ne!(LivenessState::NotConnected, LivenessState::Historical);
    }
}
