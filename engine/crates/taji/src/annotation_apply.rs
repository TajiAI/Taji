//! Pure core of annotation-command application.
//!
//! `App::apply_annotation_command` (in `kernel.rs`) owns the `&mut self` plumbing:
//! resolving the **target pane**'s symbol (the pane the interaction
//! targeted, NOT the desk's primary chart pane), and sweeping inactive
//! same-symbol panes' dirty flags. This module owns the part that is pure over
//! the annotations map — get-or-create the [`AnnotationSet`] for the resolved
//! symbol, then apply + record via the canonical
//! [`record_and_apply`][taji_chart_objects::record_and_apply] entry point
//! (snapshot-capture → apply → record only on Ok) — so it
//! can be unit-tested without booting the kernel's `App`. Snapshot truth-table
//! knowledge lives with the entry point
//! (`taji_chart_objects::recording::needs_snapshot`), not here.
//!
//! Resolving the symbol from the **target pane** (not the active/primary pane)
//! is load-bearing: in a multi-chart split where the clicked pane renders a
//! different symbol than the desk's primary, an Add/Delete must hit the set
//! the user is looking at. The App passes the resolved [`Subject`] in;
//! [`apply_annotation_command_core`] get-or-creates that exact set, so the
//! "which symbol → which set" decision is unit-tested here (see
//! `apply_resolves_target_set_by_symbol`).

use std::collections::HashMap;

use taji_brokerage::Subject;
use taji_chart_objects::{AnnotationSet, ChartCommand, ChartCommandError, ChartObjectSource};

/// Get-or-create the [`AnnotationSet`] for `target` in `annotations`, then
/// apply + record `cmd` via the canonical
/// [`record_and_apply`][taji_chart_objects::record_and_apply] entry point
/// Snapshot-capture → apply → **record only on Ok**. A
/// failed apply records NOTHING — the dud-entry class (a stranded no-op
/// undo entry) is eliminated by construction. Returns the apply result so the
/// caller can log on `Err`.
///
/// `target` is the symbol resolved from the **interaction's target pane**:
/// the get-or-create + apply land on exactly that set, even when it differs from
/// the desk's primary chart pane's symbol. This is the unit-tested half of that
/// guarantee — see `apply_resolves_target_set_by_symbol`.
///
/// `source` is the provenance attribution stamped onto the undo entry (the App
/// passes a `User`-owned source for direct manipulation).
///
/// Indicator-shaped commands are out of scope for this helper (they route
/// through `ChartPane::apply_chart_command_unrecorded`); they are applied
/// with `registry: None`, which surfaces `RegistryRequired` (and records
/// nothing) rather than silently mis-recording.
pub fn apply_annotation_command_core(
    annotations: &mut HashMap<Subject, AnnotationSet>,
    target: &Subject,
    cmd: &ChartCommand,
    source: ChartObjectSource,
) -> Result<(), ChartCommandError> {
    let set = annotations
        .entry(target.clone())
        .or_insert_with(|| AnnotationSet::new(target.clone()));
    taji_chart_objects::record_and_apply(&mut set.state, cmd, source, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> Subject {
        text.parse().expect("an item")
    }
    use taji_chart_objects::{
        Anchor, Annotation, AnnotationAnchors, AnnotationScope, AnnotationStyle, ChartObjectState,
        DeskId, LineStyle, ObjectId, ObjectOwner,
    };

    fn source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId::new(),
            model: None,
            turn_id: None,
        }
    }

    fn style() -> AnnotationStyle {
        AnnotationStyle {
            color: 0xFF_FF_00_FF,
            width: 2.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        }
    }

    fn horizontal_ann(price: f64) -> Annotation {
        Annotation::horizontal(price, style(), AnnotationScope::Desk, source())
    }

    /// In a split the clicked pane's symbol may not be the desk's primary: the apply lands in the
    /// target's set, minted where the symbol has none, and in no other.
    #[test]
    fn apply_resolves_target_set_by_symbol() {
        for (case, present, target, price) in [
            (
                "one of two sets",
                vec![item("equity:AAPL"), item("equity:MSFT")],
                item("equity:MSFT"),
                110.0,
            ),
            ("a symbol with no set", vec![], item("equity:NVDA"), 500.0),
        ] {
            let mut annotations: HashMap<Subject, AnnotationSet> = present
                .iter()
                .map(|key| (key.clone(), AnnotationSet::new(key.clone())))
                .collect();
            let ann = horizontal_ann(price);
            let id = ann.id;
            apply_annotation_command_core(
                &mut annotations,
                &target,
                &ChartCommand::AddAnnotation { annotation: ann },
                source(),
            )
            .expect("add applies");

            assert!(
                annotations[&target].state.objects.contains_key(&id),
                "{case}: the annotation lands in the target's set"
            );
            for key in present.iter().filter(|key| **key != target) {
                assert!(
                    !annotations[key].state.objects.contains_key(&id),
                    "{case}: {key} is untouched"
                );
            }
        }
    }

    // ---- undo truth table ------------------------

    #[test]
    fn a_delete_removes_the_object_and_records_one_step_holding_it() {
        let mut annotations: HashMap<Subject, AnnotationSet> = HashMap::new();
        let key = item("equity:AAPL");
        let ann = horizontal_ann(110.0);
        let id = ann.id;

        apply_annotation_command_core(
            &mut annotations,
            &key,
            &ChartCommand::AddAnnotation { annotation: ann },
            source(),
        )
        .expect("add applies");
        assert!(annotations[&key].state.objects.contains_key(&id));
        let undo_before = annotations[&key].state.undo_stack.len();

        apply_annotation_command_core(
            &mut annotations,
            &key,
            &ChartCommand::Delete { id },
            source(),
        )
        .expect("delete applies");

        assert!(
            !annotations[&key].state.objects.contains_key(&id),
            "Delete must remove the object"
        );
        assert_eq!(
            annotations[&key].state.undo_stack.len(),
            undo_before + 1,
            "Delete records exactly one undo entry"
        );
        let last = annotations[&key]
            .state
            .undo_stack
            .entries()
            .last()
            .expect("one entry recorded");
        assert!(
            matches!(last.op, ChartCommand::Delete { .. }),
            "recorded op is the Delete"
        );
        assert!(
            last.pre_state.is_some(),
            "Delete must capture a pre-state snapshot so undo can revive the object"
        );
    }

    #[test]
    fn set_anchors_records_pre_state_and_undo_restores_byte_identically() {
        // The needs_snapshot wiring, proven end-to-end through the core: a
        // SetAnchors recorded via apply_annotation_command_core must carry a
        // pre-state snapshot (else its snapshot-based inverse can't restore), and
        // an undo through the same stack restores the annotation byte-identically.
        let mut annotations: HashMap<Subject, AnnotationSet> = HashMap::new();
        let key = item("equity:AAPL");
        let ann = horizontal_ann(110.0);
        let id = ann.id;
        annotations
            .entry(key.clone())
            .or_insert_with(|| AnnotationSet::new(key.clone()))
            .state
            .add(Box::new(ann))
            .expect("unique id");

        let ann_json = |state: &ChartObjectState| -> serde_json::Value {
            let obj = state.objects.get(&id).expect("present");
            let a = obj
                .as_any()
                .downcast_ref::<Annotation>()
                .expect("annotation");
            serde_json::to_value(a).expect("serialize")
        };
        let before = ann_json(&annotations[&key].state);

        apply_annotation_command_core(
            &mut annotations,
            &key,
            &ChartCommand::SetAnchors {
                id,
                anchors: AnnotationAnchors::Horizontal {
                    anchor: Anchor::PriceOnly { price: 222.0 },
                },
            },
            source(),
        )
        .expect("set_anchors applies");

        let last = annotations[&key]
            .state
            .undo_stack
            .entries()
            .last()
            .expect("one entry recorded");
        assert!(
            matches!(last.op, ChartCommand::SetAnchors { .. }),
            "recorded op is the SetAnchors"
        );
        assert!(
            last.pre_state.is_some(),
            "SetAnchors must capture a pre-state snapshot via needs_snapshot \
             (else its snapshot-based inverse can't restore)"
        );
        assert_ne!(
            ann_json(&annotations[&key].state),
            before,
            "anchors changed"
        );

        annotations
            .get_mut(&key)
            .unwrap()
            .state
            .undo(None)
            .expect("undo restores");
        assert_eq!(
            ann_json(&annotations[&key].state),
            before,
            "undo through the core restores the prior anchors byte-identically"
        );
    }

    #[test]
    fn delete_unknown_id_is_err_and_records_nothing() {
        // Record-on-Ok: a failed apply leaves ZERO entries, not a dud
        // entry with `pre_state: None`) — a failed
        // apply must never strand a no-op undo entry.
        let mut annotations: HashMap<Subject, AnnotationSet> = HashMap::new();
        let key = item("equity:AAPL");
        let ghost = ObjectId::new();
        let result = apply_annotation_command_core(
            &mut annotations,
            &key,
            &ChartCommand::Delete { id: ghost },
            source(),
        );
        assert!(matches!(
            result,
            Err(ChartCommandError::UnknownObject { .. })
        ));
        assert_eq!(
            annotations[&key].state.undo_stack.len(),
            0,
            "a failed apply records NOTHING"
        );
    }
}
