//! Non-geometric annotation field patch + its tri-state label edit + inverse
//! synthesis.
//!
//! [`AnnotationPatch`] is the payload for
//! [`ChartCommand::UpdateAnnotation`][crate::command::ChartCommand] and carries
//! only NON-geometric fields. Geometry (anchors) is deliberately routed
//! elsewhere: absolute
//! [`ChartCommand::SetAnchors`][crate::command::ChartCommand]
//! (snapshot-invertible). [`AnnotationPatch::inverse_from`] computes
//! the undo patch from the pre-mutation [`Annotation`].

use super::primitive::Annotation;
use super::value_types::AnnotationStyle;

/// Non-geometric field patch for
/// [`ChartCommand::UpdateAnnotation`][crate::command::ChartCommand]. Struct-of-
/// `Option`: `None` = "leave this field unchanged". Geometry (anchors) is
/// deliberately NOT here — it goes through
/// [`ChartCommand::SetAnchors`][crate::command::ChartCommand]
/// (snapshot-invertible).
///
/// `PartialEq` (not `Eq` — [`AnnotationStyle`] holds `f32`) supports inverse
/// diffing in tests + future no-op-patch elision.
#[derive(
    Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct AnnotationPatch {
    /// New style, or `None` to leave the existing style unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<AnnotationStyle>,
    /// Label edit (tri-state via [`ClearableLabel`]), or `None` to leave the
    /// label untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<ClearableLabel>,
    /// New visibility bit, or `None` to leave it unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// New lock bit, or `None` to leave it unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    /// New z-order, or `None` to leave it unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i16>,
    /// Group edit, tri-state as `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<ClearableLabel>,
}

/// Tri-state label edit for a patch's `label`: `Set` writes a label,
/// `Clear` removes it. The third state — "leave the label untouched" — is the
/// ABSENCE of a `ClearableLabel` (i.e. the patch field is `None`), NOT a variant
/// here. So `label: None` = no change; `label: Some(Clear)` = remove the label;
/// `label: Some(Set(s))` = set the label to `s`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClearableLabel {
    /// Write this label string onto the annotation.
    Set(#[schemars(description = "The label to write.")] String),
    /// Remove the annotation's label (set it to `None`).
    Clear,
}

impl AnnotationPatch {
    /// Compute the inverse patch that undoes `forward` when applied to the
    /// annotation `forward` mutated, given the `prior` (pre-mutation)
    /// annotation. For each field the forward patch SET (`Some`), the inverse
    /// restores the prior value; fields the forward patch left `None` stay
    /// `None` in the inverse (an untouched field needs no restoration).
    ///
    /// Label restoration is tri-state-aware: if the forward patch touched the
    /// label, the inverse restores the prior label via `Set(prior)` when the
    /// prior label was present, or `Clear` when it was absent.
    #[must_use]
    pub fn inverse_from(prior: &Annotation, forward: &AnnotationPatch) -> AnnotationPatch {
        // `map(|_| prior.X)` maps over the forward field's PRESENCE only — it
        // discards the forward value and substitutes the prior one. So a forward
        // `Some(_)` (touched) yields an inverse that restores `prior`, and a
        // forward `None` (untouched) yields an inverse `None`.
        AnnotationPatch {
            style: forward.style.as_ref().map(|_| prior.style.clone()),
            label: forward.label.as_ref().map(|_| match &prior.label {
                Some(s) => ClearableLabel::Set(s.clone()),
                None => ClearableLabel::Clear,
            }),
            visible: forward.visible.map(|_| prior.visible),
            locked: forward.locked.map(|_| prior.locked),
            z_index: forward.z_index.map(|_| prior.z_index),
            group: forward.group.as_ref().map(|_| match &prior.group {
                Some(s) => ClearableLabel::Set(s.clone()),
                None => ClearableLabel::Clear,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::LineStyle;
    use crate::annotation::test_support::{test_scope, test_source, test_style};

    #[test]
    fn clearable_label_serde_roundtrip() {
        for c in [ClearableLabel::Set("hi".to_string()), ClearableLabel::Clear] {
            let j = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<ClearableLabel>(&j).unwrap(), c);
        }
        // Clear is a unit variant → snake_case bare string discriminant.
        assert_eq!(
            serde_json::to_string(&ClearableLabel::Clear).unwrap(),
            "\"clear\""
        );
    }

    #[test]
    fn annotation_patch_skips_none_fields_on_serialize() {
        // `skip_serializing_if = "Option::is_none"` → an empty patch is `{}`.
        let p = AnnotationPatch::default();
        assert_eq!(serde_json::to_string(&p).unwrap(), "{}");
        // A single-field patch carries only that field.
        let p = AnnotationPatch {
            visible: Some(false),
            ..Default::default()
        };
        let j = serde_json::to_string(&p).unwrap();
        assert!(j.contains("\"visible\":false"), "json: {j}");
        assert!(!j.contains("style"), "json: {j}");
    }

    #[test]
    fn an_inverse_patch_restores_each_touched_field_and_leaves_the_rest() {
        let set = |s: &str| Some(ClearableLabel::Set(s.to_string()));
        for (case, prior_label, forward, inverse) in [
            (
                "every field",
                Some("orig"),
                AnnotationPatch {
                    style: Some(AnnotationStyle {
                        color: 0xFF_00_FF_00,
                        width: 9.0,
                        line_style: LineStyle::Dotted,
                        opacity: 0.3,
                        text: None,
                    }),
                    label: set("new"),
                    visible: Some(false),
                    locked: Some(true),
                    z_index: Some(42),
                    group: set("levels"),
                },
                AnnotationPatch {
                    style: Some(test_style()),
                    label: set("orig"),
                    visible: Some(true),
                    locked: Some(false),
                    z_index: Some(1),
                    group: Some(ClearableLabel::Clear),
                },
            ),
            (
                "visible alone",
                None,
                AnnotationPatch {
                    visible: Some(false),
                    ..Default::default()
                },
                AnnotationPatch {
                    visible: Some(true),
                    ..Default::default()
                },
            ),
            (
                "a label set where there was none",
                None,
                AnnotationPatch {
                    label: set("added"),
                    ..Default::default()
                },
                AnnotationPatch {
                    label: Some(ClearableLabel::Clear),
                    ..Default::default()
                },
            ),
            (
                "a label cleared",
                Some("was"),
                AnnotationPatch {
                    label: Some(ClearableLabel::Clear),
                    ..Default::default()
                },
                AnnotationPatch {
                    label: set("was"),
                    ..Default::default()
                },
            ),
            (
                "nothing",
                None,
                AnnotationPatch::default(),
                AnnotationPatch::default(),
            ),
        ] {
            let mut prior =
                Annotation::horizontal(100.0, test_style(), test_scope(), test_source());
            prior.label = prior_label.map(str::to_string);
            prior.visible = true;
            prior.locked = false;
            prior.z_index = 1;
            assert_eq!(
                AnnotationPatch::inverse_from(&prior, &forward),
                inverse,
                "{case}"
            );
        }
    }
}
