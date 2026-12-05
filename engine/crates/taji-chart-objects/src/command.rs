//! [`ChartCommand`] enum — the per-object mutation channel.
//!
//! The universal per-object operations are visibility, lock,
//! z-order, delete, and clone.
//!
//! The indicator-shape variants (`AddIndicator` /
//! `UpdateIndicator` / `RemoveIndicator`) use the
//! [`IndicatorRegistry`][crate::registry::IndicatorRegistry] seam that lets
//! them dispatch into the indicator host without inverting the
//! `taji-indicators-host → taji-chart-objects` dep direction.
//!
//! The annotation-shape variants are `AddAnnotation` /
//! `UpdateAnnotation`. Annotation deletion reuses the universal `Delete`
//! variant (the inverse-synthesis truth table dispatches on the snapshot
//! payload), so there is no separate `RemoveAnnotation`.
//!
//! `SetAnchors` is the absolute-geometry write (`{time, price}`
//! anchors). Its undo inverse is snapshot-based.
//!
//! There is no proposal / ghost-render variant: the agent write path is
//! auto-apply + HLC undo + engine-stamped provenance.
//!
//! `apply(&self, state, registry)` is borrow-not-consume —
//! it supports idempotent re-run (crosshair sync). The `registry` parameter is `Option<...>` so
//! non-indicator dispatchers don't pay the bridging cost; indicator variants
//! short-circuit to [`ChartCommandError::RegistryRequired`] when absent.

use serde::{Deserialize, Serialize};

use crate::geometry::{AnchorDelta, ChartCommandError, ChartObjectState};
use crate::id::ObjectId;
use crate::registry::IndicatorRegistry;
use crate::source::ChartObjectSource;

/// Per-object mutation command: the universal subset, the indicator
/// variants and the annotation variants.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChartCommand {
    SetVisible {
        id: ObjectId,
        visible: bool,
    },
    SetLocked {
        id: ObjectId,
        locked: bool,
    },
    SetZOrder {
        id: ObjectId,
        z_index: i16,
    },
    Delete {
        id: ObjectId,
    },
    Clone {
        id: ObjectId,
        offset: AnchorDelta,
        new_id: ObjectId,
    },
    /// Add a new indicator binding. `id` is minted by the dispatcher (catalog
    /// UI / Inspector); `source` is the provenance attribution.
    /// The apply path delegates construction to the
    /// supplied [`IndicatorRegistry`].
    AddIndicator {
        id: ObjectId,
        definition: String,
        params: serde_json::Value,
        source: ChartObjectSource,
    },

    /// Replace the parameters of an existing indicator binding; `None` keeps
    /// them. The apply path delegates the
    /// `as_any_mut` downcast + params write to the registry so the concrete
    /// `IndicatorBinding` type stays private to `taji-indicators-host`.
    UpdateIndicator {
        id: ObjectId,
        #[serde(default)]
        new_params: Option<serde_json::Value>,
    },

    /// Remove an indicator binding. Inverse synthesis restores it from the
    /// captured pre-state snapshot — symmetric with
    /// `Delete`, but `RemoveIndicator` exists as a separate variant so the
    /// apply path can short-circuit on intent (indicator-aware deletes don't
    /// have to grow the spatial-index walk that future annotation deletes
    /// will need).
    RemoveIndicator {
        id: ObjectId,
    },

    /// Add a new annotation. `annotation` carries its own minted `id` + full
    /// state (primitive / style / scope / source). Mirrors `AddIndicator`'s
    /// no-routing shape — the dispatcher selects which
    /// [`ChartObjectState`][crate::geometry::ChartObjectState] by the pane's
    /// symbol BEFORE apply, and `annotation.source.desk_id` already carries
    /// desk routing; routing is therefore not a substrate-command concern.
    /// The inverse is `Delete { id: annotation.id }`.
    AddAnnotation {
        annotation: crate::annotation::Annotation,
    },

    /// Patch the non-geometric fields of an existing annotation (style / label /
    /// visible / locked / z_index). Geometry goes through `SetAnchors`, NOT here.
    /// Inverse synthesis restores the touched fields from the captured pre-state
    /// snapshot via [`AnnotationPatch::inverse_from`][crate::annotation::AnnotationPatch::inverse_from].
    UpdateAnnotation {
        id: ObjectId,
        patch: crate::annotation::AnnotationPatch,
    },

    /// Replace the absolute anchor geometry of an existing annotation.
    /// `anchors` is variant-shaped, so a `SetAnchors` can change coordinates but NOT an
    /// annotation's primitive shape (`Horizontal` ↔ `Trendline` ↔ `Rectangle`);
    /// a shape mismatch is
    /// [`ChartCommandError::AnchorShapeMismatch`][crate::geometry::ChartCommandError].
    /// Inverse synthesis is **snapshot-based** — it restores the prior anchors
    /// verbatim from the captured pre-state. Lock-gated.
    SetAnchors {
        id: ObjectId,
        anchors: crate::annotation::AnnotationAnchors,
    },
}

impl ChartCommand {
    /// Apply this command to the given state. Borrow-not-consume so the same
    /// command can be re-applied (idempotency invariant).
    ///
    /// The `registry` parameter is required by the indicator-shaped variants
    /// (`AddIndicator` / `UpdateIndicator`) and
    /// otherwise unused — non-indicator dispatchers pass `None`. Indicator
    /// variants short-circuit to [`ChartCommandError::RegistryRequired`] when
    /// `registry` is `None`.
    ///
    /// Every variant dispatches over concrete `ChartObject` impls. There is no
    /// agent Propose/Accept variant — the agent write path auto-applies.
    ///
    /// # Errors
    /// - [`ChartCommandError::UnknownObject`] — target id not present in
    ///   `state.objects` (variants that target an existing object).
    /// - [`ChartCommandError::RegistryRequired`] — indicator variant applied
    ///   with `registry: None`.
    /// - [`ChartCommandError::Registry`] — registry returned an error
    ///   (`HandleMissing` / `TypeMismatch` / `InvalidParams`).
    /// - [`ChartCommandError::SpatialIndexInvariantViolation`] — bubbled
    ///   from `ChartObjectState::add` / `remove` when the structural
    ///   invariant is broken.
    /// - [`ChartCommandError::AnchorShapeMismatch`] — `SetAnchors` whose
    ///   anchors shape does not match the target annotation's primitive.
    pub fn apply(
        &self,
        state: &mut ChartObjectState,
        registry: Option<&dyn IndicatorRegistry>,
    ) -> Result<(), ChartCommandError> {
        match self {
            ChartCommand::SetVisible { id, visible } => {
                state.mutate(*id, |obj| obj.set_visible(*visible))?;
                Ok(())
            }

            // SetLocked / SetZOrder are non-geometric — they don't move the
            // object, so `mutate`'s post-write `spatial_index.update` is a
            // no-op-cost identical-box reinsert. These are gesture-frequency
            // (toolbar click), not frame-frequency, so the redundant reinsert
            // is acceptable; do NOT add a separate non-spatial mutate path.
            ChartCommand::SetLocked { id, locked } => {
                state.mutate(*id, |o| o.set_locked(*locked))?;
                Ok(())
            }
            ChartCommand::SetZOrder { id, z_index } => {
                state.mutate(*id, |o| o.set_z_index(*z_index))?;
                Ok(())
            }
            ChartCommand::Delete { id } => {
                // NOT lock-gated: delete is an explicit, undoable destructive
                // intent; lock guards against accidental drag/reshape, not
                // deletion.
                state
                    .remove(*id)
                    .map(|_| ())
                    .ok_or(ChartCommandError::UnknownObject { id: *id })
            }
            ChartCommand::Clone { id, offset, new_id } => {
                let mut clone = state
                    .objects
                    .get(id)
                    .ok_or(ChartCommandError::UnknownObject { id: *id })?
                    .clone_with(*new_id);
                clone.translate(*offset); // bar-pinned objects no-op
                state.add(clone)?;
                Ok(())
            }

            ChartCommand::AddIndicator {
                id,
                definition,
                params,
                source,
            } => {
                let reg = registry.ok_or(ChartCommandError::RegistryRequired)?;
                let binding = reg.get_or_build(definition, params.clone(), *id, source.clone())?;
                state.add(binding)?;
                Ok(())
            }

            ChartCommand::UpdateIndicator { id, new_params } => {
                let reg = registry.ok_or(ChartCommandError::RegistryRequired)?;
                // The downcast lives inside `apply_update_params` so the
                // concrete `IndicatorBinding` type stays host-private. We
                // capture any registry error from inside the closure (which
                // is `FnOnce(&mut dyn ChartObject)` and can't return a
                // `Result`) and surface it after `mutate` returns.
                let new_params = new_params.clone();
                let mut registry_err: Option<crate::registry::RegistryError> = None;
                state.mutate(*id, |obj| {
                    if let Some(new_params) = new_params
                        && let Err(e) = reg.apply_update_params(obj, new_params)
                    {
                        registry_err = Some(e);
                    }
                })?;
                if let Some(e) = registry_err {
                    return Err(ChartCommandError::Registry(e));
                }
                Ok(())
            }

            ChartCommand::RemoveIndicator { id } => {
                if state.remove(*id).is_none() {
                    return Err(ChartCommandError::UnknownObject { id: *id });
                }
                Ok(())
            }

            ChartCommand::AddAnnotation { annotation } => {
                // Clone because `apply` is `&self` (borrow-not-consume: the
                // command may be re-applied (redo).
                // The `?` surfaces `DuplicateObject` from the
                // uniqueness guard on a blind double-apply (a redo after undo
                // never trips it — the inverse `Delete` freed the id first).
                state.add(Box::new(annotation.clone()))?;
                Ok(())
            }

            ChartCommand::UpdateAnnotation { id, patch } => {
                // The closure is `FnOnce(&mut dyn ChartObject)` and can't return
                // a `Result`. A downcast miss (the id resolves to a
                // non-Annotation object) is a caller bug, not a recoverable
                // runtime condition — `debug_assert!` makes it loud in dev and a
                // no-op in release WITHOUT growing a new `ChartCommandError`
                // variant (mirrors `UpdateIndicator`'s "downcast is host-private"
                // spirit; an annotation downcast needs no registry, so the
                // registry_err out-var pattern isn't needed here). The
                // `UnknownObject` case is still surfaced via `mutate`'s `?`.
                state.mutate(*id, |obj| {
                    if let Some(a) = obj
                        .as_any_mut()
                        .downcast_mut::<crate::annotation::Annotation>()
                    {
                        if let Some(style) = &patch.style {
                            a.style = style.clone();
                        }
                        if let Some(label) = &patch.label {
                            a.label = match label {
                                crate::annotation::ClearableLabel::Set(s) => Some(s.clone()),
                                crate::annotation::ClearableLabel::Clear => None,
                            };
                        }
                        if let Some(visible) = patch.visible {
                            a.visible = visible;
                        }
                        if let Some(locked) = patch.locked {
                            a.locked = locked;
                        }
                        if let Some(z_index) = patch.z_index {
                            a.z_index = z_index;
                        }
                        if let Some(group) = &patch.group {
                            a.group = match group {
                                crate::annotation::ClearableLabel::Set(s) => Some(s.clone()),
                                crate::annotation::ClearableLabel::Clear => None,
                            };
                        }
                    } else {
                        debug_assert!(false, "UpdateAnnotation on non-Annotation object {id:?}");
                    }
                })?;
                Ok(())
            }

            ChartCommand::SetAnchors { id, anchors } => {
                ensure_unlocked(state, *id)?;
                // Variant-match guard, BEFORE `mutate` (whose closure is
                // infallible and can't surface an error). `SetAnchors` replaces
                // anchor coordinates but must NOT change an annotation's
                // primitive shape. The id is resolved at runtime (the agent
                // addresses an existing object), so a wrong-shape payload is a
                // recoverable malformed command → structured `AnchorShapeMismatch`.
                // A non-Annotation target is a caller bug (mirrors
                // `UpdateAnnotation`) → `debug_assert!` + no-op. `ensure_unlocked`
                // already proved the id exists, so a `None` downcast here means
                // "exists but is not an Annotation".
                match state
                    .objects
                    .get(id)
                    .and_then(|o| o.as_any().downcast_ref::<crate::annotation::Annotation>())
                {
                    Some(a) if anchors.matches_primitive(&a.primitive) => {
                        if let (
                            crate::annotation::AnnotationPrimitive::Position(p),
                            crate::annotation::AnnotationAnchors::Position {
                                entry: crate::annotation::Anchor::TimePrice { price, .. },
                                stop,
                                target,
                                ..
                            },
                        ) = (&a.primitive, anchors)
                            && !p.side.orders(*stop, *price, *target)
                        {
                            return Err(ChartCommandError::PositionSideOrder { id: *id });
                        }
                    }
                    Some(_) => return Err(ChartCommandError::AnchorShapeMismatch { id: *id }),
                    None => {
                        debug_assert!(false, "SetAnchors on non-Annotation object {id:?}");
                        return Ok(());
                    }
                }
                state.mutate(*id, |obj| {
                    if let Some(a) = obj
                        .as_any_mut()
                        .downcast_mut::<crate::annotation::Annotation>()
                    {
                        a.set_anchors(anchors);
                    }
                })?;
                Ok(())
            }
        }
    }
}

/// Geometry-mutation guard: `Err(UnknownObject)` if `id` is absent,
/// `Err(Locked)` if the object is locked, else `Ok`. Gates `SetAnchors`
/// only — non-geometric ops (`SetLocked` / `SetZOrder` / `SetVisible`) and
/// `Delete` / `Clone` are not lock-gated.
fn ensure_unlocked(state: &ChartObjectState, id: ObjectId) -> Result<(), ChartCommandError> {
    match state.objects.get(&id) {
        None => Err(ChartCommandError::UnknownObject { id }),
        Some(o) if o.locked() => Err(ChartCommandError::Locked { id }),
        Some(_) => Ok(()),
    }
}
