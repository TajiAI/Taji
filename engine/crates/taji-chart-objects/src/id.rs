//! `ObjectId` — UUID v7 (time-ordered) identity for chart objects.
//!
//! v7 over v4 because: (1) time-sortable for natural insertion order in indexes,
//! (2) embedded ms-precision timestamp for "when was this drawn" debugging,
//! (3) 128-bit collision resistance (RFC 9562). Agents may mint their own v7
//! ObjectIds for an annotation (engine validates uniqueness on apply via
//! the `ChartCommand` bus at apply time).
//!
//! `Copy` because `Uuid` is 16 bytes and `ObjectId` appears in spatial-index +
//! logging hot paths. `#[serde(transparent)]` so JSON emits the bare UUID
//! string (`"01918f7e-6cf1-7a3a-8b5b-..."`) rather than a 1-element tuple.
//! Mirrors the `DeskId` / `TurnId` precedent in `taji-types::ids`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Time-ordered identity for one chart object (annotation, indicator series,
/// or future ChartObject variant). UUID v7.
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub Uuid);

// ObjectId mints a globally unique, time-stamped UUID v7 on every call. Implementing
// `Default` here would be semantically wrong — `Default::default()` is contracted to
// return an identity-like value (`""`, `[]`, `None`), not to mint a fresh unique ID
// as a hidden side-effect. A `Default` impl would silently fire on every
// `#[derive(Default)]` over a parent struct containing an `ObjectId`, breaking the
// "engine/agent are the only legitimate minters" invariant. Mirrors
// the `DeskId` / `TurnId` precedent in `taji-types::ids`.
#[allow(clippy::new_without_default)]
impl ObjectId {
    /// Mint a new time-ordered ObjectId (UUID v7).
    #[must_use]
    pub fn new() -> Self {
        Self(taji_types::ids::mint("object"))
    }

    /// Wrap a pre-existing UUID as an `ObjectId`. Intended for agent-minted
    /// IDs arriving over the wire: agents mint their own v7 ObjectIds for
    /// an annotation, and the engine validates uniqueness via the
    /// `ChartCommand` bus at apply time. Also useful for
    /// deserialization round-trips in tests.
    #[must_use]
    pub fn from_uuid(u: Uuid) -> Self {
        Self(u)
    }
}

/// Parse the bare-UUID wire form back into an `ObjectId` (the inverse of the
/// `#[serde(transparent)]` Display shape). Mirrors the `TurnId` / `DeskId`
/// `FromStr` precedent in `taji-types::ids`. Consumers: the window's per-object
/// Revert intent carries the id as a string.
impl std::str::FromStr for ObjectId {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

// Hand-written `JsonSchema` rather than the `schemars` `uuid1`
// feature: `ObjectId` is `#[serde(transparent)]` over a `Uuid`, so on the wire
// it is a bare UUID string. We describe exactly that — a `string` with the
// standard `"uuid"` format — without pulling a `schemars` uuid integration
// (smaller derive surface, and the wire shape is fully specified by us, not by
// the `uuid` crate's serde impl). Trait method signatures match schemars 1.2.1
// (`schema_name -> Cow<'static, str>`, `json_schema(&mut SchemaGenerator) -> Schema`).
//
// `inline_schema() -> true` + a module-path-qualified `schema_id()` mirror
// schemars' own `uuid::Uuid` impl (`json_schema_impls/uuid1.rs`): a leaf
// UUID-string with no inner `$ref` should be **inlined** at every use site
// rather than hoisted into `$defs` + referenced — the agent-facing per-tool
// schemas read cleaner when an `id` field is a literal string
// leaf, not a `{"$ref": "#/$defs/ObjectId"}`. The `concat!(module_path!(), ...)`
// id keeps two distinct types from colliding on the bare name `"ObjectId"`.
impl schemars::JsonSchema for ObjectId {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ObjectId")
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed(concat!(module_path!(), "::ObjectId"))
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "format": "uuid",
            "description": "Chart-object identity (UUID v7). Reference an EXISTING \
                object by the id you learned from the chart read model — never \
                invent one. On `update`/`delete` an id that does not resolve to a \
                live object is rejected with a structured `unknown_object` error.",
        })
    }
}
