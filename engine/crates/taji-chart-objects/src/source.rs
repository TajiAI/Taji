//! `ChartObjectSource` — provenance metadata attached to every ChartObject.
//!
//! Every annotation, indicator, and future chart object carries source attribution so
//! the Inspector can display "drawn by the agent in turn 7 on desk abc123".
//!
//! `ObjectOwner::Builtin` distinguishes shipped-with-Taji indicators
//! (EMA / Bollinger / RSI starters) from `Agent` (auto-applied
//! via the agent write path — engine-stamped at ingest, never agent-supplied)
//! and `User` (direct user gesture).

use serde::{Deserialize, Serialize};

// Canonical `DeskId` / `TurnId` live in `taji-types::ids`; re-exported so
// chart-object callers name them from one crate.
pub use taji_types::{DeskId, TurnId};

/// Provenance attached to every chart object.
///
/// `desk_id` is mandatory (one extra UUID per object; enables cross-desk audit). `model`
/// / `turn_id` are present for `Agent` owners, absent for `User` and `Builtin`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChartObjectSource {
    pub owner: ObjectOwner,
    /// The desk it was drawn on.
    #[schemars(with = "String")]
    pub desk_id: DeskId,
    /// The model that drew it; absent unless `owner` is `agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The agent's turn that drew it; absent unless `owner` is `agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub turn_id: Option<TurnId>,
}

/// Who created this chart object.
///
/// `Builtin` is for shipped-with-Taji indicators (EMA / Bollinger / RSI starters). Distinct from `Agent` (auto-applied via the agent write path,
/// engine-stamped at ingest) and `User` (direct user gesture). Lets the Inspector show a "Built-in"
/// badge without inspecting source paths, and lets future audit/analytics
/// partition by provenance.
///
/// `#[non_exhaustive]` per engine-wide convention for cross-boundary enums
/// (matches `taji-types::Liveness` / `Session` / `OrderSide` / etc.): adding a
/// variant is a non-breaking change for
/// downstream `match` sites that already carry a `_ => {}` wildcard arm.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ObjectOwner {
    User,
    Agent,
    Builtin,
}
