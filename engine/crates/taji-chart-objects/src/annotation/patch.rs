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

/// Tri-state label edit for [`AnnotationPatch::label`]: `Set` writes a label,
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
    fn annotation_patch_default_is_all_none() {
        let p = AnnotationPatch::default();
        assert!(p.style.is_none());
        assert!(p.label.is_none());
        assert!(p.visible.is_none());
        assert!(p.locked.is_none());
        assert!(p.z_index.is_none());
    }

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
    fn inverse_from_restores_each_touched_field() {
        let mut prior = Annotation::horizontal(100.0, test_style(), test_scope(), test_source());
        prior.label = Some("orig".to_string());
        prior.visible = true;
        prior.locked = false;
        prior.z_index = 1;
        let prior_style = prior.style.clone();

        // Forward patch touches every field (label → Set a new value).
        let new_style = AnnotationStyle {
            color: 0xFF_00_FF_00,
            width: 9.0,
            line_style: LineStyle::Dotted,
            opacity: 0.3,
            text: None,
        };
        let forward = AnnotationPatch {
            style: Some(new_style),
            label: Some(ClearableLabel::Set("new".to_string())),
            visible: Some(false),
            locked: Some(true),
            z_index: Some(42),
            group: Some(ClearableLabel::Set("levels".to_string())),
        };
        let inv = AnnotationPatch::inverse_from(&prior, &forward);
        assert_eq!(inv.style, Some(prior_style));
        // prior label was Some("orig") → inverse Set("orig").
        assert_eq!(inv.label, Some(ClearableLabel::Set("orig".to_string())));
        assert_eq!(inv.visible, Some(true));
        assert_eq!(inv.locked, Some(false));
        assert_eq!(inv.z_index, Some(1));
        assert_eq!(inv.group, Some(ClearableLabel::Clear), "no prior group");
    }

    #[test]
    fn inverse_from_untouched_fields_stay_none() {
        let prior = Annotation::horizontal(100.0, test_style(), test_scope(), test_source());
        // Forward patch touches ONLY visible.
        let forward = AnnotationPatch {
            visible: Some(false),
            ..Default::default()
        };
        let inv = AnnotationPatch::inverse_from(&prior, &forward);
        assert_eq!(inv.visible, Some(prior.visible));
        assert!(inv.style.is_none(), "untouched style stays None");
        assert!(inv.label.is_none(), "untouched label stays None");
        assert!(inv.locked.is_none());
        assert!(inv.z_index.is_none());
    }

    #[test]
    fn inverse_from_label_tri_state() {
        // prior label None + forward Set → inverse Clear (restore the absence).
        let mut prior = Annotation::horizontal(1.0, test_style(), test_scope(), test_source());
        prior.label = None;
        let forward = AnnotationPatch {
            label: Some(ClearableLabel::Set("added".to_string())),
            ..Default::default()
        };
        let inv = AnnotationPatch::inverse_from(&prior, &forward);
        assert_eq!(inv.label, Some(ClearableLabel::Clear));

        // prior label Some + forward Clear → inverse Set(prior).
        prior.label = Some("was".to_string());
        let forward = AnnotationPatch {
            label: Some(ClearableLabel::Clear),
            ..Default::default()
        };
        let inv = AnnotationPatch::inverse_from(&prior, &forward);
        assert_eq!(inv.label, Some(ClearableLabel::Set("was".to_string())));

        // prior label None + forward None → inverse None (untouched).
        prior.label = None;
        let forward = AnnotationPatch::default();
        let inv = AnnotationPatch::inverse_from(&prior, &forward);
        assert!(inv.label.is_none());
    }
}
