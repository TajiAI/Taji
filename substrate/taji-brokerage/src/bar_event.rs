//! `BarEvent` — the streaming surface consumed by the hub's feed.
//!
//! Providers expose `Streaming::subscribe_bars` as a `broadcast::Receiver<BarEvent>`.
//! The hub's feed (`taji-trading::hub::feed`) folds each event into its series:
//!
//! | `BarEvent` variant | Effect                                                    |
//! |--------------------|-----------------------------------------------------------|
//! | `Seam(bars)`       | the connect burst: closed bars, each past the watermark   |
//! | `Live(snapshot)`   | a closed bar appends, an in-progress one updates the tail |
//! | `Updated(snapshot)` | provider-driven retroactive correction, not forwarded     |
//!
//! # Why `Seam` (not a flat stream of `BarSnapshot`s)?
//!
//! `Seam` marks the provider's connect burst: a sorted, deduped slice of
//! closed bars delivered in one event, so the feed can drop the window still
//! forming (`is_closed` is not trustworthy inside it) before any bar reaches
//! the series.
//!
//! # Invariants on the producer
//!
//! - `Seam(bars)`:
//!   - `bars` is sorted ascending by `bar.time`.
//!   - No duplicate timestamps within the slice.
//!   - Every bar satisfies `bar.is_canonical(timeframe)` for the
//!     subscribe's timeframe.
//!   - All bars are CLOSED; the live in-progress bar belongs in `Live`.
//! - `Live(snapshot)`:
//!   - `snapshot.bar.is_canonical(timeframe)`.
//!   - `snapshot.is_closed` distinguishes finalized bars (append path)
//!     from the current in-progress bar (update path).
//! - `Updated(snapshot)`:
//!   - `snapshot.is_closed == true` (corrections never apply to in-progress bars).
//!   - `snapshot.bar.time` MUST match a previously-emitted `Live` closed
//!     bar's timestamp; the variant represents a retroactive OHLCV
//!     correction from the provider (some emit ~30s after minute-close when
//!     a late trade is applied).
//!   - Consumers MUST NOT re-evaluate the decision; the one for that
//!     minute was already issued. Default routing is
//!     audit-log + store correction only.
//!
//! The chart pipeline trusts these invariants; `validate_bars` in
//! `taji-types` gives callers a single-pass checker when debugging.

use taji_types::{BarSnapshot, OHLCV};

/// Streaming event emitted by `Streaming::subscribe_bars`.
///
/// See module docs for variant semantics and producer invariants.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum BarEvent {
    /// Batched seam: a sorted, deduped, closed-only slice of bars
    /// finalized by the provider's internal seam relay (e.g. dxLink
    /// burst-buffer).
    Seam(Vec<OHLCV>),

    /// Single live bar (closed or in-progress).
    Live(BarSnapshot),

    /// Retroactive correction to a previously-emitted closed bar. The
    /// provider has applied a late-arriving trade (or other adjustment)
    /// and is broadcasting the corrected OHLCV. `snapshot.is_closed`
    /// is always `true`; `snapshot.bar.time` matches an earlier `Live`
    /// emission. Consumers MUST NOT re-evaluate the decision.
    Updated(BarSnapshot),
}
