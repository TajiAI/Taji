//! Structured error contract for the agent-facing chart-mutation surface
//!
//! One violation shape, defined ONCE here and reused at both validation points
//! (the schema gate and the imperative post-decode checks),
//! so the model always receives the same machine-branchable error regardless of
//! which layer rejected the command. The `code` field — not the prose
//! `message` — is the version-stable signal the model branches on: a UI-only
//! bare `String` error would not round-trip into the model's self-correction
//! loop (the wire answers a refused verb with an [`IngestRejection`]).
//!
//! Shape follows RFC 9457 (Problem Details) for the violation envelope and
//! RFC 6901 (JSON Pointer) for the `pointer` field. Deliberately NOT the
//! flat-`format!`-String pattern in `taji-indicators-host`, an anti-pattern here.
//!
//! This module defines the types; `agent_ingest` produces them. A couple of
//! convenience constructors are provided so callers don't hand-build the common
//! single-violation rejection.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The machine-branchable reason a single agent command field / envelope was
/// rejected. `#[non_exhaustive]` per the crate convention for
/// cross-boundary enums, which evolve additively — new codes are
/// added, never removed or repurposed, so a months-old binary that emits a code
/// a newer agent doesn't recognize, and vice versa, both degrade gracefully.
///
/// Serializes snake_case so the wire codes are `unknown_kind`, `missing_field`,
/// etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ViolationCode {
    /// The command `kind` (the tool name) is not one this engine implements.
    /// The graceful-degradation path for a newer agent offering a tool an older
    /// engine lacks. Synonym surface for the
    /// `unsupported_command` case at the routing boundary; kept distinct so a
    /// gate can report "I parsed a kind tag but don't know it" separately from
    /// "no tool by that name exists."
    UnknownKind,
    /// A required field was absent from a known command.
    MissingField,
    /// A field was present but of the wrong JSON type (e.g. string where a
    /// number was required).
    TypeMismatch,
    /// A numeric field fell outside its schema `range` — e.g.
    /// opacity > 1.0, a negative width, or an anchor price/time off the band.
    OutOfRange,
    /// A numeric field was NaN or infinite (the `is_finite()` defense-in-depth
    /// check). Distinct from [`Self::OutOfRange`]: range catches
    /// large-but-finite magnitudes; this catches non-finite ones.
    NotFinite,
    /// A member a command's nested type does not declare (the wire
    /// contract: refused, never ignored).
    AdditionalProperty,
    /// The decoded envelope exceeded the byte-size cap (Layer B).
    EnvelopeTooLarge,
    /// The decoded envelope exceeded the nesting-depth cap (Layer B).
    EnvelopeTooDeep,
    /// A cross-field invariant failed (Layer B) — e.g. rectangle corners
    /// coincident on an axis, trendline endpoints identical, or a `time_range`
    /// with `start >= end`.
    CrossFieldInvariant,
    /// A referenced [`ObjectId`](crate::id::ObjectId) did not resolve to a live
    /// object — the `update`/`delete` reference is never an
    /// insert key.
    UnknownObject,
    /// A referenced desk id did not resolve.
    UnknownDesk,
    /// A referenced pane id did not resolve.
    UnknownPane,
    /// A referenced split id is no split of the layout.
    UnknownSplit,
    /// A referenced layout id is no layout of the desk.
    UnknownLayout,
    /// The command tool name is syntactically fine but this engine build does
    /// not support it (the round-trips-to-model
    /// degradation path for version skew).
    UnsupportedCommand,
    /// A referenced indicator definition did not resolve to a registered indicator
    /// in this engine's bundled catalog: the catalog-bind reference
    /// failure class; the model should pick a definition from the catalog in the
    /// tool description.
    UnknownIndicator,
    /// Indicator `params` failed the indicator's own host-side param schema
    /// at apply (per-indicator schemas cannot ride the
    /// tool schema). The message names the offending field.
    InvalidParams,
    /// The target pane has no authoritative data yet (its chart is still
    /// loading behind the skeleton, or it holds zero bars): the
    /// nav `set_visible_range` rejection class for a pre-reveal pane: a
    /// TRANSIENT condition (unlike [`Self::UnsupportedCommand`]); the model
    /// can retry after data arrives, which a read of the chart node shows.
    PaneNotReady,
    /// The target's state is not what the client said it expected (`expect`):
    /// another client changed it since. Nothing applied; read it again.
    Changed,
    /// A pane's `props` do not fit its kind's schema.
    BadProps,
    /// `props` for a pane kind that holds none.
    NoProps,
}

/// One structured violation (RFC 9457 + RFC 6901).
///
/// `code` is the stable, branchable signal; `pointer` is an RFC-6901 JSON
/// Pointer into the rejected payload (e.g. `/style/opacity`, `""` for the
/// envelope root); `message` is human prose for logs/UI; `suggestion` carries a
/// did-you-mean hint (from an enum-options or additional-property mismatch) when
/// one is available.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SchemaViolation {
    /// The machine-branchable violation reason.
    pub code: ViolationCode,
    /// RFC-6901 JSON Pointer into the rejected payload. Empty string `""`
    /// addresses the whole document (the envelope root).
    pub pointer: String,
    /// Human-readable description of the violation, for logs and UI.
    pub message: String,
    /// Optional did-you-mean hint (e.g. the closest valid enum value, or the
    /// expected field name for an additional-property), or `None` when no
    /// actionable suggestion exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl SchemaViolation {
    /// A violation with no suggestion.
    #[must_use]
    pub fn new(
        code: ViolationCode,
        pointer: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            pointer: pointer.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// A violation carrying a did-you-mean suggestion.
    #[must_use]
    pub fn with_suggestion(
        code: ViolationCode,
        pointer: impl Into<String>,
        message: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self {
            code,
            pointer: pointer.into(),
            message: message.into(),
            suggestion: Some(suggestion.into()),
        }
    }
}

/// The rejection envelope returned when an agent command fails validation.
/// Collects every violation of the layer that failed (not first-only): schema
/// violations come first, and the imperative ones only once the payload passes
/// the schema. The ingest gate dedups by `(pointer, code)` and caps the count
/// (~20) before populating this.
///
/// `command_kind` is the tool name (`chart.add_annotation`, …) when it could be
/// determined, or `None` when the payload was too malformed to identify the
/// command (e.g. a missing/unknown `kind` at the routing boundary).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IngestRejection {
    /// The tool name the rejection applies to, when identifiable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_kind: Option<String>,
    /// Every collected violation (deduped + capped by the gate).
    pub violations: Vec<SchemaViolation>,
}

impl IngestRejection {
    /// A rejection carrying a single violation, with the command kind known.
    #[must_use]
    pub fn single(command_kind: impl Into<String>, violation: SchemaViolation) -> Self {
        Self {
            command_kind: Some(command_kind.into()),
            violations: vec![violation],
        }
    }

    /// A rejection carrying a single violation with no identifiable command
    /// kind (the payload was too malformed to route).
    #[must_use]
    pub fn anonymous(violation: SchemaViolation) -> Self {
        Self {
            command_kind: None,
            violations: vec![violation],
        }
    }
}

/// The machine-branchable code on a RUNTIME refusal: the payload was fine and
/// the live state refused. Distinct from [`ViolationCode`] ("your payload is
/// defective — fix it and retry"); usually NOT retryable as-is.
/// `#[non_exhaustive]` per the crate convention for cross-boundary enums.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RuntimeRejectionCode {
    /// `focus_pane` while the user holds the camera: keep narrating; do not retry.
    UserTookFocus,
    /// A frozen historical window outside the data corpus (`message` carries
    /// the available extent; never clamped).
    RangeUnavailable,
    /// A layout preset with fewer panes than the Desk has: applying it would
    /// close panes, which the verb never does (`message` carries both counts).
    WouldCloseUserPanes,
    /// A split that would leave a half under its panes' least size.
    NoRoom,
    /// `popup` of one kind while a pane of another kind is the popup: close
    /// that one first.
    PopupOpen,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn violation_code_serializes_snake_case() {
        // The wire spellings are snake_case (the model branches on the
        // exact code string).
        let cases = [
            (ViolationCode::UnknownKind, "\"unknown_kind\""),
            (ViolationCode::MissingField, "\"missing_field\""),
            (ViolationCode::TypeMismatch, "\"type_mismatch\""),
            (ViolationCode::OutOfRange, "\"out_of_range\""),
            (ViolationCode::NotFinite, "\"not_finite\""),
            (ViolationCode::AdditionalProperty, "\"additional_property\""),
            (ViolationCode::EnvelopeTooLarge, "\"envelope_too_large\""),
            (ViolationCode::EnvelopeTooDeep, "\"envelope_too_deep\""),
            (
                ViolationCode::CrossFieldInvariant,
                "\"cross_field_invariant\"",
            ),
            (ViolationCode::UnknownObject, "\"unknown_object\""),
            (ViolationCode::UnknownDesk, "\"unknown_desk\""),
            (ViolationCode::UnknownPane, "\"unknown_pane\""),
            (ViolationCode::UnknownSplit, "\"unknown_split\""),
            (ViolationCode::UnsupportedCommand, "\"unsupported_command\""),
            (ViolationCode::UnknownIndicator, "\"unknown_indicator\""),
            (ViolationCode::InvalidParams, "\"invalid_params\""),
            (ViolationCode::PaneNotReady, "\"pane_not_ready\""),
            (ViolationCode::UnknownLayout, "\"unknown_layout\""),
            (ViolationCode::Changed, "\"changed\""),
        ];
        for (code, expected) in cases {
            assert_eq!(serde_json::to_string(&code).unwrap(), expected);
            // Round-trips back.
            assert_eq!(
                serde_json::from_str::<ViolationCode>(expected).unwrap(),
                code
            );
        }
    }

    #[test]
    fn ingest_rejection_serializes_with_snake_case_code() {
        let rej = IngestRejection::single(
            "chart.add_annotation",
            SchemaViolation::new(
                ViolationCode::OutOfRange,
                "/style/opacity",
                "opacity must be within [0, 1]",
            ),
        );
        let j = serde_json::to_string(&rej).unwrap();
        assert!(
            j.contains("\"command_kind\":\"chart.add_annotation\""),
            "{j}"
        );
        assert!(j.contains("\"code\":\"out_of_range\""), "{j}");
        assert!(j.contains("\"pointer\":\"/style/opacity\""), "{j}");
        // No suggestion → field omitted by skip_serializing_if.
        assert!(!j.contains("suggestion"), "{j}");
        // Round-trips.
        assert_eq!(serde_json::from_str::<IngestRejection>(&j).unwrap(), rej);
    }

    #[test]
    fn anonymous_rejection_omits_command_kind() {
        let rej = IngestRejection::anonymous(SchemaViolation::with_suggestion(
            ViolationCode::UnknownKind,
            "",
            "no tool named `add_indicator`",
            "did you mean `add_annotation`?",
        ));
        let j = serde_json::to_string(&rej).unwrap();
        assert!(!j.contains("command_kind"), "{j}");
        assert!(
            j.contains("\"suggestion\":\"did you mean `add_annotation`?\""),
            "{j}"
        );
    }
}
