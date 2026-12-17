//! The `client_order_id`s this adapter stakes at Alpaca.

use taji_plugin::vendor::brokerage::OrderIntent;

/// The `client_order_id` every intent stakes:
/// `taji-{intent_id}`, e.g. `taji-0198f6c1-1111-7abc-8def-0123456789ab`.
/// 41 characters, well inside Alpaca's `maxLength: 128`.
///
/// Infallible by construction -- no symbol is encoded, so there is no charset
/// to refuse -- and pure: no clock, no randomness, no instance state. The
/// intent is journaled BEFORE any wire call, so a post-crash retry re-reads
/// the same intent and re-derives the same id. One intent, one venue order.
///
/// # Why it takes the intent rather than its `Uuid`
/// This crate depends on `uuid` only as a dev-dependency, so the type cannot
/// be named in non-test code here, and adding the dependency is not worth a
/// manifest change. Taking the whole intent costs nothing
/// -- the function is still a pure function of the intent alone -- and it
/// cannot be handed a `Uuid` that is not an `intent_id`.
#[must_use]
pub fn taji_client_order_id(intent: &OrderIntent) -> String {
    format!("taji-{}", intent.intent_id)
}

/// The `client_order_id` a `PATCH` stakes on the replacement of
/// `replaced`, the venue id it re-prices: each order is replaced at most once,
/// so the key is unique per replace and a resent `PATCH` reuses it.
#[must_use]
pub fn replace_client_order_id(replaced: &str) -> String {
    format!("taji-r-{replaced}")
}
