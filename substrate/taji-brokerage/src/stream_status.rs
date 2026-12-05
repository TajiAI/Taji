//! `StreamStatus` — provider-level connection liveness signal.
//!
//! Emitted by streaming providers on a dedicated broadcast channel, separate
//! from the per-subscription `BarEvent` stream.
//!
//! Providers emit transitions only (debounced) — consecutive identical states
//! are collapsed. Consumers may miss the very first `Connected` if they
//! subscribe after the channel went idle; the pipeline compensates by
//! emitting a synthetic initial `Connected` whenever `subscribe_bars`
//! succeeds.

/// Provider-level connection status.
///
/// - `Connected`: WS is open and the provider is receiving data.
/// - `Reconnecting`: connection dropped; provider is actively retrying.
///   Bars are NOT arriving during this state.
/// - `Disconnected`: reconnect attempts exhausted. Provider is dormant
///   until the next user action (new `subscribe_bars`) retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamStatus {
    Connected,
    Reconnecting,
    Disconnected,
}
