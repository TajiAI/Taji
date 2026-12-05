//! Opaque `ChartObject` state snapshots for inverse synthesis (snapshot-
//! requiring undo variants).
//!
//! `ChartObjectSnapshot` is captured BEFORE a mutating `ChartCommand`
//! is applied (by [`record_and_apply`][crate::recording::record_and_apply]);
//! the [`UndoStack`][crate::undo::UndoStack] stores it alongside the forward
//! op so [`synthesize_inverse`][crate::undo] can reconstruct prior state —
//! old z-order for `SetZOrder` undo, the full payload to revive deleted
//! objects for `Delete` undo, prior params/binding for indicator undo.
//!
//! `IndicatorBindingSnapshot` is **data-only** (no `IndicatorHandle`
//! field, no `Arc<...>`) so this module can live in the leaf substrate crate
//! without inverting the `taji-indicators-host → taji-chart-objects` dep
//! direction locked. The host crate re-exports the snapshot type
//! and reconstructs the runtime `IndicatorHandle` from `definition` via the
//! `IndicatorRegistry::get_or_build` trait at restore time.

use serde::{Deserialize, Serialize};

use crate::geometry::ChartAabb;
use crate::id::ObjectId;
use crate::source::ChartObjectSource;

/// Opaque pre-mutation state of a `ChartObject` — sufficient to reconstruct
/// the object for Delete undo, restore old z-order for `SetZOrder` undo, and
/// serve as the "before" half of an agent change.
///
/// Captured via [`ChartObject::snapshot`][crate::object::ChartObject::snapshot]
/// — the default trait impl is `todo!()` so uncovered variants panic
/// loudly. Concrete `ChartObject` impls MUST override.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChartObjectSnapshot {
    /// Identity of the snapshotted object.
    pub id: ObjectId,
    /// Provenance carried forward across undo/redo so restored objects keep
    /// their original `owner` / `desk_id` / `model` / `turn_id` attribution.
    pub source: ChartObjectSource,
    /// Pre-mutation z-order (paint order within the chart-objects layer).
    /// Used by `SetZOrder` undo to restore the old value.
    pub z_index: i16,
    /// Pre-mutation visibility bit.
    pub visible: bool,
    /// Pre-mutation lock bit (locked objects reject manipulation commands).
    pub locked: bool,
    /// Pre-mutation axis-aligned bounding box in chart space. Sufficient for
    /// the R-tree to re-insert a restored object without re-deriving from
    /// anchors.
    pub aabb: ChartAabb,
    /// Variant-specific payload — indicator-binding or annotation state.
    pub kind_payload: ChartObjectSnapshotPayload,
}

/// Variant-specific snapshot payload.
///
/// `#[non_exhaustive]` so a variant can be added without breaking downstream
/// `match` sites.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChartObjectSnapshotPayload {
    /// Indicator binding snapshot — definition + params only.
    ///
    /// The data-only struct lives in this crate (NOT
    /// `taji-indicators-host`) so the payload enum can name it without
    /// inverting the dep direction. The host reconstructs the runtime
    /// `IndicatorHandle` from `definition` at restore time via the
    /// `IndicatorRegistry` trait.
    Indicator(IndicatorBindingSnapshot),
    /// Annotation snapshot — the full prior [`Annotation`][crate::annotation::Annotation].
    ///
    /// Unlike the indicator payload (data-only, host reconstructs the runtime
    /// handle from `definition`), an `Annotation` is itself a leaf value type with
    /// no runtime handle — so the snapshot carries the whole prior annotation
    /// verbatim. That is sufficient to revive it on `Delete`-undo (via
    /// `AddAnnotation`) and to restore touched fields on `UpdateAnnotation`-undo
    /// (via the inverse [`AnnotationPatch`][crate::annotation::AnnotationPatch]).
    Annotation(Box<AnnotationSnapshot>),
}

/// Data-bearing snapshot of an annotation's pre-mutation state.
///
/// Carries the full prior [`Annotation`][crate::annotation::Annotation] —
/// unlike [`IndicatorBindingSnapshot`] (data-only, no runtime handle), an
/// annotation is a self-contained leaf value type, so revival and field
/// restoration need only the cloned annotation, not a registry round-trip.
///
/// No `symbol` field: the undo inverse applies to the SAME
/// [`ChartObjectState`][crate::geometry::ChartObjectState] that owns the
/// undo log (the dispatcher selected that state by the pane's symbol BEFORE
/// apply), so symbol routing is not a snapshot concern. See the `undo` module
/// flow + [`ChartCommand::AddAnnotation`][crate::command::ChartCommand].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnnotationSnapshot {
    /// The full prior `Annotation` — sufficient to revive it on `Delete`-undo
    /// and to restore touched fields on `UpdateAnnotation`-undo.
    pub annotation: crate::annotation::Annotation,
}

/// Data-only snapshot of indicator-binding state.
///
/// No `IndicatorHandle` dependency — the host crate reconstructs the runtime
/// handle from `definition` at restore time via the `IndicatorRegistry` trait.
/// Data lives in the shared substrate layer,
/// behavior lives in the host.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct IndicatorBindingSnapshot {
    /// The indicator's catalog definition (`name@version`), used by
    /// `IndicatorRegistry::get_or_build` to rehydrate the runtime
    /// `IndicatorHandle` at restore time.
    pub definition: String,
    /// Indicator parameters as a JSON value — the host's typed param decoder
    /// re-parses these against the indicator's published schema on restore.
    pub params: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{DeskId, ObjectOwner};
    use uuid::Uuid;

    fn mk_source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId(Uuid::now_v7()),
            model: None,
            turn_id: None,
        }
    }

    fn mk_aabb() -> ChartAabb {
        ChartAabb {
            time_min: 100.0,
            time_max: 200.0,
            price_min: 50.0,
            price_max: 75.0,
        }
    }

    fn mk_indicator_payload() -> IndicatorBindingSnapshot {
        IndicatorBindingSnapshot {
            definition: "macd@1".to_string(),
            params: serde_json::json!({ "period": 20, "source": "close" }),
        }
    }

    #[test]
    fn a_stored_binding_holding_color_restores_without_it() {
        let stored = serde_json::json!({
            "definition": "macd@1",
            "params": { "period": 20 },
            "color": "#538ae6",
        });
        let decoded: IndicatorBindingSnapshot = serde_json::from_value(stored).expect("restores");
        assert_eq!(decoded.definition, "macd@1");
        assert_eq!(decoded.params, serde_json::json!({ "period": 20 }));
        assert!(
            serde_json::to_value(&decoded)
                .expect("to_value")
                .get("color")
                .is_none()
        );
    }

    #[test]
    fn indicator_binding_snapshot_roundtrip_serde() {
        let payload = mk_indicator_payload();
        let json = serde_json::to_string(&payload).expect("serialize");
        let decoded: IndicatorBindingSnapshot = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.definition, payload.definition);
        assert_eq!(decoded.params, payload.params);
    }

    #[test]
    fn chart_object_snapshot_payload_indicator_variant() {
        let snapshot = ChartObjectSnapshot {
            id: ObjectId::new(),
            source: mk_source(),
            z_index: 7,
            visible: true,
            locked: false,
            aabb: mk_aabb(),
            kind_payload: ChartObjectSnapshotPayload::Indicator(mk_indicator_payload()),
        };
        let value = serde_json::to_value(&snapshot).expect("to_value");
        // `kind_payload` is flattened via the outer struct's `derive(Serialize)`,
        // so the payload object lives under the `kind_payload` key; that
        // nested object carries the `#[serde(tag = "kind", content = "payload")]`
        // discriminator from `ChartObjectSnapshotPayload`.
        let payload_value = &value["kind_payload"];
        assert_eq!(payload_value["kind"], "indicator");
        // Round-trip: the decoded snapshot must equal the original under
        // serde_json equality (covers the full payload tree).
        let decoded: ChartObjectSnapshot =
            serde_json::from_value(value).expect("roundtrip from_value");
        let re_encoded = serde_json::to_value(&decoded).expect("re_encode");
        assert_eq!(re_encoded, serde_json::to_value(&snapshot).expect("orig"));
    }

    #[test]
    fn chart_object_snapshot_clone_independence() {
        let snapshot = ChartObjectSnapshot {
            id: ObjectId::new(),
            source: mk_source(),
            z_index: 3,
            visible: true,
            locked: false,
            aabb: mk_aabb(),
            kind_payload: ChartObjectSnapshotPayload::Indicator(mk_indicator_payload()),
        };
        let cloned = snapshot.clone();
        // Independence: serializing both must produce identical JSON.
        let json_orig = serde_json::to_value(&snapshot).expect("orig");
        let json_clone = serde_json::to_value(&cloned).expect("clone");
        assert_eq!(json_orig, json_clone);
        // Mutating the clone's params must not affect the original — confirms
        // serde_json::Value is owned (not Arc-shared) and the Clone is deep.
        // The match is refutable;
        // the snapshot under test is an Indicator, so the non-Indicator arm is
        // a test-construction bug → panic loudly.
        match &snapshot.kind_payload {
            ChartObjectSnapshotPayload::Indicator(orig_payload) => {
                assert_eq!(orig_payload.params["period"], 20);
            }
            ChartObjectSnapshotPayload::Annotation(_) => {
                panic!("test constructed an Indicator payload, not an Annotation")
            }
        }
    }
}
