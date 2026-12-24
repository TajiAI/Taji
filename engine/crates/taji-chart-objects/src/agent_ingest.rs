//! The validate-before-deserialize ingest gate for agent chart commands, with
//! structured rejections.
//!
//! [`ingest_chart_command`] is the single chokepoint every agent-issued
//! mutation passes through before it can touch chart state. It takes the raw
//! `tool_use` (the tool name + its JSON input) and returns either a validated,
//! typed [`AgentCommand`] or a structured [`IngestRejection`], which the wire
//! answers a refused verb with.
//!
//! # Two-layer validation
//!
//! 1. **Layer A — schema gate.** The raw JSON is validated against the SAME
//!    per-tool `schemars` schema that is shipped to the agent
//!    ([`agent_tool_schemas`]) — one source of truth, validated by
//!    `jsonschema` (the version the indicator-host param path already uses).
//!    This catches structure / type / required / numeric-range / unknown-kind
//!    violations and reports each with an RFC-6901 pointer. It is run BEFORE
//!    `serde_json::from_value`, so a malformed payload never reaches a typed
//!    decode that would discard the per-field locations the model needs.
//! 2. **Layer B — imperative invariants on the decoded value.** The checks the
//!    schema cannot express: `f64` **finiteness** (NaN/Inf — see the note
//!    below), **strict price positivity** (`price > 0`; the schema's
//!    `minimum: 0` is a deliberately generous overflow guard per the
//!    `Anchor` rustdoc), **cross-field invariants** (rectangle non-degenerate,
//!    trendline endpoints distinct, `TimeRange.start < end`),
//!    **anchor-variant ↔ primitive** agreement (a `horizontal` needs a price;
//!    a `trendline`/`rectangle` corner needs both axes), and **color-string
//!    validity** (the one fallible free-form field — validated here so a bad
//!    color is rejected in the same turn as geometry; the color→`u32` *mapping*
//!    still happens in the dispatcher's DTO `TryFrom`).
//!
//! Envelope **size + depth caps** run first (before the validator) so a
//! pathologically nested payload can never drive the validator into deep
//! recursion.
//!
//! # Strictness posture — load-bearing
//!
//! A command's nested types carry `additionalProperties: false`, so this gate
//! refuses an unknown member there (`additional_property`,
//! [`tests::an_unknown_style_member_is_refused`]); only a command's root
//! tolerates one, and the wire refuses that first. It **hard-rejects unknown
//! KINDS / tool names** (`unsupported_command` / `unknown_kind`) — you cannot
//! apply a mutation you cannot interpret.
//!
//! # On the NaN/Inf check being defense-in-depth
//!
//! A `serde_json::Value` decoded from JSON text can never hold a non-finite
//! `f64` (`serde_json::Number` rejects NaN/Inf), so the finiteness arm is
//! unreachable through the only v1 caller shape (a JSON `tool_use` input). It
//! is kept deliberately: the gate is THE chokepoint feeding f64 anchors into
//! NaN-fragile R-tree / GPU chart-space math, and a future non-JSON transport
//! (or a programmatically-built command) must not be able to bypass it. The
//! arm is exercised directly in [`tests::layer_b_rejects_non_finite_anchor`].

use std::sync::LazyLock;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::agent_command::{
    AddAnnotationCmd, AddIndicatorCmd, AddPaneCmd, AgentCommand, DeleteObjectCmd, FocusPaneCmd,
    MovePaneCmd, PopupCmd, RemoveIndicatorCmd, RemovePaneCmd, ResizeCmd, SetAnchorsCmd, SetKindCmd,
    SetLayoutCmd, SetSymbolCmd, SetTimeframeCmd, SetVisibleRangeCmd, TOOL_ADD_ANNOTATION,
    TOOL_ADD_INDICATOR, TOOL_ADD_PANE, TOOL_DELETE_OBJECT, TOOL_FOCUS_PANE, TOOL_MOVE_PANE,
    TOOL_POPUP, TOOL_REMOVE_INDICATOR, TOOL_REMOVE_PANE, TOOL_RESIZE, TOOL_SET_ANCHORS,
    TOOL_SET_KIND, TOOL_SET_LAYOUT, TOOL_SET_SYMBOL, TOOL_SET_TIMEFRAME, TOOL_SET_VISIBLE_RANGE,
    TOOL_UPDATE_ANNOTATION, TOOL_UPDATE_INDICATOR, UpdateAnnotationCmd, UpdateIndicatorCmd,
    agent_tool_schemas,
};
use crate::agent_dto::{AgentPaneKind, AgentStyle};
use crate::agent_error::{IngestRejection, SchemaViolation, ViolationCode};
use crate::annotation::{Anchor, AnnotationAnchors, AnnotationPrimitive, Levels, PositionSide};

/// Hard cap on a decoded command envelope's serialized byte size (Layer B).
/// The largest legitimate command (a rectangle with two anchors, a full style,
/// and a label) is well under 1 KiB; 64 KiB is a generous abuse
/// guard, not a functional limit.
pub const MAX_ENVELOPE_BYTES: usize = 64 * 1024;

/// Hard cap on a command envelope's JSON nesting depth (Layer B). The
/// deepest legitimate v1 path is root → `primitive` → `payload` → `anchor` →
/// leaf (~5); 32 is a generous abuse guard.
pub const MAX_ENVELOPE_DEPTH: usize = 32;

/// Max violations carried in one [`IngestRejection`]. A model rarely emits this
/// many distinct mistakes; the cap bounds a pathological fan-out. The list is
/// deduped by `(pointer, code)` before the cap is applied.
pub const MAX_VIOLATIONS: usize = 20;

/// Recursion-depth ceiling for the `oneOf`/`anyOf` error flattener. Our nesting
/// is at most `primitive` → `anchor` (2 enum levels); 8 is generous headroom.
const MAX_FLATTEN_DEPTH: usize = 8;

/// Which agent tool a `tool_use` names. The single routing source of truth so
/// the validator lookup and the typed decode agree (no `unreachable!`).
#[derive(Debug, Clone, Copy)]
enum Tool {
    Add,
    Update,
    Delete,
    SetAnchors,
    AddIndicator,
    UpdateIndicator,
    RemoveIndicator,
    SetSymbol,
    SetTimeframe,
    SetVisibleRange,
    SetLayout,
    AddPane,
    RemovePane,
    FocusPane,
    SetKind,
    MovePane,
    Resize,
    Popup,
}

fn route(tool_name: &str) -> Option<Tool> {
    match tool_name {
        TOOL_ADD_ANNOTATION => Some(Tool::Add),
        TOOL_UPDATE_ANNOTATION => Some(Tool::Update),
        TOOL_DELETE_OBJECT => Some(Tool::Delete),
        TOOL_SET_ANCHORS => Some(Tool::SetAnchors),
        TOOL_ADD_INDICATOR => Some(Tool::AddIndicator),
        TOOL_UPDATE_INDICATOR => Some(Tool::UpdateIndicator),
        TOOL_REMOVE_INDICATOR => Some(Tool::RemoveIndicator),
        TOOL_SET_SYMBOL => Some(Tool::SetSymbol),
        TOOL_SET_TIMEFRAME => Some(Tool::SetTimeframe),
        TOOL_SET_VISIBLE_RANGE => Some(Tool::SetVisibleRange),
        TOOL_SET_LAYOUT => Some(Tool::SetLayout),
        TOOL_ADD_PANE => Some(Tool::AddPane),
        TOOL_REMOVE_PANE => Some(Tool::RemovePane),
        TOOL_FOCUS_PANE => Some(Tool::FocusPane),
        TOOL_SET_KIND => Some(Tool::SetKind),
        TOOL_MOVE_PANE => Some(Tool::MovePane),
        TOOL_RESIZE => Some(Tool::Resize),
        TOOL_POPUP => Some(Tool::Popup),
        _ => None,
    }
}

/// The compiled per-tool validators, built ONCE from [`agent_tool_schemas`] and
/// reused for every ingest (the schemas are static; compiling per-call would be
/// wasteful on the command hot path — the indicator host reuses its validator
/// the same way).
static VALIDATORS: LazyLock<Vec<(&'static str, jsonschema::Validator)>> = LazyLock::new(|| {
    agent_tool_schemas()
        .into_iter()
        .map(|(name, schema)| {
            let value = serde_json::to_value(&schema)
                .expect("invariant: a schemars Schema serializes to a JSON value");
            let validator = jsonschema::validator_for(&value).expect(
                "invariant: a generated agent tool schema compiles into a jsonschema validator",
            );
            (name, validator)
        })
        .collect()
});

fn validator_for_tool(tool_name: &str) -> Option<&'static jsonschema::Validator> {
    VALIDATORS
        .iter()
        .find(|(n, _)| *n == tool_name)
        .map(|(_, v)| v)
}

/// Validate a raw agent `tool_use` and decode it into a typed [`AgentCommand`],
/// or return a structured [`IngestRejection`].
///
/// `tool_name` is the `tool_use.name` (`chart.add_annotation`, …); `raw` is the
/// `tool_use.input` JSON. This performs NO routing to a desk/pane, NO id
/// minting, NO provenance stamping, and NO DTO→internal mapping — those are the
/// dispatcher's job. It is pure and offline-testable.
///
/// # Errors
///
/// Returns [`IngestRejection`] when the tool name is unknown, the payload
/// exceeds the envelope caps, fails the schema gate (Layer A), fails to decode,
/// or violates an imperative invariant (Layer B). The rejection collects every
/// violation of the layer that failed (deduped + capped); Layer B runs only on a
/// payload that passed Layer A, so its violations show after the schema's are fixed.
pub fn ingest_chart_command(tool_name: &str, raw: &Value) -> Result<AgentCommand, IngestRejection> {
    let Some(tool) = route(tool_name) else {
        return Err(unknown_tool_rejection(tool_name));
    };

    // Envelope caps FIRST — never feed a pathological payload to the validator.
    if let Some(rejection) = envelope_caps(tool_name, raw) {
        return Err(rejection);
    }

    // Layer A — schema gate (shared source of truth with the agent side).
    let validator = validator_for_tool(tool_name)
        .expect("invariant: a routed tool always has a compiled validator");
    let violations = flatten_schema_errors(validator, raw);
    if !violations.is_empty() {
        return Err(finalize(Some(tool_name), violations));
    }

    // Decode the now-schema-valid payload into the typed per-tool command.
    let command: AgentCommand = match tool {
        Tool::Add => decode::<AddAnnotationCmd>(tool, raw)?.into(),
        Tool::Update => decode::<UpdateAnnotationCmd>(tool, raw)?.into(),
        Tool::Delete => decode::<DeleteObjectCmd>(tool, raw)?.into(),
        Tool::SetAnchors => decode::<SetAnchorsCmd>(tool, raw)?.into(),
        Tool::AddIndicator => decode::<AddIndicatorCmd>(tool, raw)?.into(),
        Tool::UpdateIndicator => decode::<UpdateIndicatorCmd>(tool, raw)?.into(),
        Tool::RemoveIndicator => decode::<RemoveIndicatorCmd>(tool, raw)?.into(),
        Tool::SetSymbol => decode::<SetSymbolCmd>(tool, raw)?.into(),
        Tool::SetTimeframe => decode::<SetTimeframeCmd>(tool, raw)?.into(),
        Tool::SetVisibleRange => decode::<SetVisibleRangeCmd>(tool, raw)?.into(),
        Tool::SetLayout => decode::<SetLayoutCmd>(tool, raw)?.into(),
        Tool::AddPane => decode::<AddPaneCmd>(tool, raw)?.into(),
        Tool::RemovePane => decode::<RemovePaneCmd>(tool, raw)?.into(),
        Tool::FocusPane => decode::<FocusPaneCmd>(tool, raw)?.into(),
        Tool::SetKind => decode::<SetKindCmd>(tool, raw)?.into(),
        Tool::MovePane => decode::<MovePaneCmd>(tool, raw)?.into(),
        Tool::Resize => decode::<ResizeCmd>(tool, raw)?.into(),
        Tool::Popup => decode::<PopupCmd>(tool, raw)?.into(),
    };

    // Layer B — imperative invariants the schema cannot express.
    let violations = layer_b_checks(&command);
    if !violations.is_empty() {
        return Err(finalize(Some(tool_name), violations));
    }

    Ok(command)
}

/// An unknown tool name — the version-skew graceful-degradation path.
/// `unsupported_command` (not `unknown_kind`) because the discriminant
/// IS the tool name and no tool by this name exists in this engine build.
fn unknown_tool_rejection(tool_name: &str) -> IngestRejection {
    let known = [
        TOOL_ADD_ANNOTATION,
        TOOL_UPDATE_ANNOTATION,
        TOOL_DELETE_OBJECT,
        TOOL_SET_ANCHORS,
        TOOL_ADD_INDICATOR,
        TOOL_UPDATE_INDICATOR,
        TOOL_REMOVE_INDICATOR,
        TOOL_SET_SYMBOL,
        TOOL_SET_TIMEFRAME,
        TOOL_SET_VISIBLE_RANGE,
        TOOL_SET_LAYOUT,
        TOOL_ADD_PANE,
        TOOL_REMOVE_PANE,
        TOOL_FOCUS_PANE,
        TOOL_SET_KIND,
        TOOL_MOVE_PANE,
        TOOL_RESIZE,
        TOOL_POPUP,
    ]
    .join(", ");
    IngestRejection::anonymous(SchemaViolation::with_suggestion(
        ViolationCode::UnsupportedCommand,
        "",
        format!("`{tool_name}` is not a chart command this engine implements"),
        format!("known commands: {known}"),
    ))
}

/// Envelope size + depth caps (Layer B, run pre-schema).
///
/// **Depth is checked FIRST, with a hard-bounded walk.** The cap's documented
/// purpose is to protect against pathological nesting from a future non-JSON
/// caller (a JSON-text-parsed `Value` is already depth-limited by serde_json's
/// parser). A naive `1 + max(children)` measurement would itself recurse the
/// full tree — overflowing the stack on the very input the cap exists to reject.
/// [`within_depth`] bails the instant it descends past the cap (≤ `MAX+1`
/// frames), and running it before [`serde_json::to_string`] guarantees the
/// unbounded serializer only ever sees a within-depth value.
fn envelope_caps(tool_name: &str, raw: &Value) -> Option<IngestRejection> {
    if !within_depth(raw, MAX_ENVELOPE_DEPTH) {
        return Some(IngestRejection::single(
            tool_name,
            SchemaViolation::new(
                ViolationCode::EnvelopeTooDeep,
                "",
                format!("command nests deeper than the {MAX_ENVELOPE_DEPTH}-level limit"),
            ),
        ));
    }
    // Safe now: the value is ≤ MAX_ENVELOPE_DEPTH deep, so `to_string`'s
    // recursion is bounded. `to_string` cannot fail for a `Value`.
    let bytes = serde_json::to_string(raw).map(|s| s.len()).unwrap_or(0);
    if bytes > MAX_ENVELOPE_BYTES {
        return Some(IngestRejection::single(
            tool_name,
            SchemaViolation::new(
                ViolationCode::EnvelopeTooLarge,
                "",
                format!("command is {bytes} bytes, over the {MAX_ENVELOPE_BYTES}-byte limit"),
            ),
        ));
    }
    None
}

/// Whether `v` nests no deeper than `budget` levels, descending at most
/// `budget + 1` frames before bailing — so the depth guard is self-protecting
/// and never overflows on the pathological input it exists to reject. A scalar
/// is depth 0; each object/array consumes one level of budget.
fn within_depth(v: &Value, budget: usize) -> bool {
    match v {
        Value::Object(map) => budget > 0 && map.values().all(|c| within_depth(c, budget - 1)),
        Value::Array(items) => budget > 0 && items.iter().all(|c| within_depth(c, budget - 1)),
        _ => true,
    }
}

/// Decode a schema-valid payload into a typed command, mapping a decode failure
/// to a structured violation. After Layer A the only realistic failure is a
/// well-typed string that is not a valid object id (UUID) on `update`/`delete`
/// (the schema asserts `type: string`, not the `uuid` format).
fn decode<T: DeserializeOwned + Into<AgentCommand>>(
    tool: Tool,
    raw: &Value,
) -> Result<T, IngestRejection> {
    // Borrow-decode (`&Value: Deserializer`) — no deep clone of the tree.
    T::deserialize(raw).map_err(|e| {
        let (pointer, message) = match tool {
            Tool::Update
            | Tool::Delete
            | Tool::SetAnchors
            | Tool::UpdateIndicator
            | Tool::RemoveIndicator => {
                ("/id", format!("`id` is not a valid object id (uuid): {e}"))
            }
            // The pattern admits a count past the interval limits (`1441`).
            Tool::SetTimeframe => ("/timeframe", e.to_string()),
            Tool::Add
            | Tool::AddIndicator
            | Tool::SetSymbol
            | Tool::SetVisibleRange
            | Tool::SetLayout
            | Tool::AddPane
            | Tool::RemovePane
            | Tool::FocusPane
            | Tool::SetKind
            | Tool::MovePane
            | Tool::Resize
            | Tool::Popup => ("", format!("could not decode command: {e}")),
        };
        IngestRejection::single(
            tool_name_of(tool),
            SchemaViolation::new(ViolationCode::TypeMismatch, pointer, message),
        )
    })
}

fn tool_name_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Add => TOOL_ADD_ANNOTATION,
        Tool::Update => TOOL_UPDATE_ANNOTATION,
        Tool::Delete => TOOL_DELETE_OBJECT,
        Tool::SetAnchors => TOOL_SET_ANCHORS,
        Tool::AddIndicator => TOOL_ADD_INDICATOR,
        Tool::UpdateIndicator => TOOL_UPDATE_INDICATOR,
        Tool::RemoveIndicator => TOOL_REMOVE_INDICATOR,
        Tool::SetSymbol => TOOL_SET_SYMBOL,
        Tool::SetTimeframe => TOOL_SET_TIMEFRAME,
        Tool::SetVisibleRange => TOOL_SET_VISIBLE_RANGE,
        Tool::SetLayout => TOOL_SET_LAYOUT,
        Tool::AddPane => TOOL_ADD_PANE,
        Tool::RemovePane => TOOL_REMOVE_PANE,
        Tool::FocusPane => TOOL_FOCUS_PANE,
        Tool::SetKind => TOOL_SET_KIND,
        Tool::MovePane => TOOL_MOVE_PANE,
        Tool::Resize => TOOL_RESIZE,
        Tool::Popup => TOOL_POPUP,
    }
}

// ---- Layer A: jsonschema error → SchemaViolation flattening -----------------

/// Run the validator and flatten its (possibly `oneOf`-nested) errors into a
/// flat, deduped, model-actionable [`SchemaViolation`] list.
fn flatten_schema_errors(validator: &jsonschema::Validator, raw: &Value) -> Vec<SchemaViolation> {
    let mut out = Vec::new();
    for err in validator.iter_errors(raw) {
        flatten_one(&err, &mut out, 0);
    }
    out
}

/// Map one `jsonschema` error into [`SchemaViolation`]s. A `oneOf`/`anyOf`
/// failure is recursed into: tagged-union fields (our `primitive` / `anchor` /
/// `scope`) report a single noisy "not valid under any of the schemas" at the
/// enum path, but the *useful* leaf (a bad price, an unknown kind) lives in the
/// nested `context`. We recover it by selecting the branch the instance
/// *intended* (the one whose discriminant `const` matched) and recursing into
/// its errors; if no branch's discriminant matched, the discriminant itself is
/// unknown (`unknown_kind`) with a did-you-mean of the valid options.
fn flatten_one(err: &jsonschema::ValidationError, out: &mut Vec<SchemaViolation>, depth: usize) {
    use jsonschema::error::ValidationErrorKind as K;

    if depth >= MAX_FLATTEN_DEPTH {
        out.push(terminal_violation(err));
        return;
    }

    match err.kind() {
        // `OneOfNotValid`/`AnyOf` = no branch matched: every branch carries
        // errors, so the flattener always finds the intended leaf. The
        // never-swallow guard below is belt-and-suspenders: if branch flattening
        // somehow yields nothing, fall back to the parent error so a real
        // rejection is never silently dropped (Layer A would wrongly "pass").
        // `OneOfMultipleValid` is intentionally NOT here — its branches are the
        // ones that MATCHED (no errors), so it falls to the terminal arm.
        K::OneOfNotValid { context } | K::AnyOf { context } => {
            let before = out.len();
            flatten_branches(context, out, depth);
            if out.len() == before {
                out.push(terminal_violation(err));
            }
        }
        _ => out.push(terminal_violation(err)),
    }
}

/// Pick the intended branch of a failed `oneOf`/`anyOf` and recurse, or report
/// an unknown discriminant when no branch matched its tag.
fn flatten_branches(
    context: &[Vec<jsonschema::ValidationError>],
    out: &mut Vec<SchemaViolation>,
    depth: usize,
) {
    let mut candidates: Vec<&Vec<jsonschema::ValidationError>> = Vec::new();
    let mut expected_kinds: Vec<String> = Vec::new();
    // The discriminant mismatch to attribute the `unknown_kind` to (pointer +
    // the offending value), taken from the first branch that reported one.
    let mut bad_discriminant: Option<(String, String)> = None;

    for branch in context {
        let mut has_discriminant_mismatch = false;
        for e in branch {
            if let Some(expected) = discriminant_mismatch(e) {
                has_discriminant_mismatch = true;
                let expected_str = value_to_string(&expected);
                if !expected_kinds.contains(&expected_str) {
                    expected_kinds.push(expected_str);
                }
                bad_discriminant.get_or_insert_with(|| {
                    (e.instance_path().to_string(), value_to_string(e.instance()))
                });
            }
        }
        if !has_discriminant_mismatch {
            candidates.push(branch);
        }
    }

    match candidates.as_slice() {
        // Exactly one branch matched its discriminant — recurse into its errors.
        [branch] => {
            for e in *branch {
                flatten_one(e, out, depth + 1);
            }
        }
        // No branch matched its discriminant — the discriminant value is unknown.
        [] => {
            let (pointer, bad) = bad_discriminant.unwrap_or_else(|| (String::new(), String::new()));
            out.push(SchemaViolation::with_suggestion(
                ViolationCode::UnknownKind,
                pointer,
                format!("`{bad}` is not a recognized kind"),
                format!("expected one of: {}", expected_kinds.join(", ")),
            ));
        }
        // Multiple candidates — the discriminant didn't disambiguate.
        _ => {
            // The common tagged-union case: the `kind` tag is ABSENT (not
            // present-but-wrong), so no branch reports a `const` mismatch and
            // every branch instead reports a `required: kind`. Recursing into one
            // arbitrary branch (min-errors) would surface a spurious field the
            // agent never chose (e.g. `…/time` for an untagged price anchor) AND
            // drop the others. Detect this and emit the single genuine error:
            // the missing discriminant.
            if let Some(pointer) = missing_kind_pointer(&candidates) {
                out.push(SchemaViolation::new(
                    ViolationCode::MissingField,
                    pointer,
                    "missing required `kind` discriminant".to_string(),
                ));
            } else if let Some(violation) = const_choices(&candidates) {
                out.push(violation);
            } else if let Some(branch) = candidates.iter().min_by_key(|b| b.len()) {
                // Genuinely ambiguous non-discriminated `oneOf` (not reachable for
                // our tagged unions) — best-effort recurse into the simplest branch.
                for e in *branch {
                    flatten_one(e, out, depth + 1);
                }
            }
        }
    }
}

/// A `oneOf` of bare consts (an enum whose variants carry docs) that the value
/// matched none of: one violation naming every accepted value, not the first
/// branch's alone. `None` when any branch is more than one const failure at one
/// path.
fn const_choices(candidates: &[&Vec<jsonschema::ValidationError>]) -> Option<SchemaViolation> {
    use jsonschema::error::ValidationErrorKind as K;
    let mut accepted = Vec::new();
    for branch in candidates {
        let [err] = branch.as_slice() else {
            return None;
        };
        let K::Constant { expected_value } = err.kind() else {
            return None;
        };
        accepted.push(value_to_string(expected_value));
    }
    let [first, ..] = candidates else {
        return None;
    };
    let err = &first[0];
    if candidates
        .iter()
        .any(|branch| branch[0].instance_path().to_string() != err.instance_path().to_string())
    {
        return None;
    }
    Some(SchemaViolation::with_suggestion(
        ViolationCode::TypeMismatch,
        err.instance_path().to_string(),
        format!(
            "`{}` is not an accepted value",
            value_to_string(err.instance())
        ),
        format!("allowed values: {}", accepted.join(", ")),
    ))
}

/// In a multi-candidate `oneOf` where the tag is absent, every branch reports a
/// `required: "kind"`. Return the RFC-6901 pointer to that missing discriminant
/// (`{enum_path}/kind`) from the first such error, or `None` if this is not a
/// missing-tag situation.
fn missing_kind_pointer(candidates: &[&Vec<jsonschema::ValidationError>]) -> Option<String> {
    use jsonschema::error::ValidationErrorKind as K;
    for branch in candidates {
        for e in *branch {
            if let K::Required { property } = e.kind()
                && property.as_str() == Some("kind")
            {
                return Some(format!("{}/kind", e.instance_path()));
            }
        }
    }
    None
}

/// If `err` is a discriminant (tag) mismatch — a `const`/`enum` failure on a
/// path ending in `/kind` — return the expected tag value(s). Used to identify
/// the intended `oneOf` branch and to build the did-you-mean suggestion.
fn discriminant_mismatch(err: &jsonschema::ValidationError) -> Option<Value> {
    use jsonschema::error::ValidationErrorKind as K;
    let ends_with_kind = err.instance_path().to_string().ends_with("/kind");
    if !ends_with_kind {
        return None;
    }
    match err.kind() {
        K::Constant { expected_value } => Some(Value::clone(expected_value)),
        K::Enum { options } => Some(Value::clone(options)),
        _ => None,
    }
}

/// Map a terminal (non-`oneOf`) `jsonschema` error to a [`SchemaViolation`].
fn terminal_violation(err: &jsonschema::ValidationError) -> SchemaViolation {
    use jsonschema::error::ValidationErrorKind as K;

    let instance_pointer = err.instance_path().to_string();
    let message = err.to_string();

    match err.kind() {
        K::Required { property } => {
            // `instance_path` points at the OBJECT missing the property; the
            // RFC-6901 pointer to the absent field appends the property name.
            let prop = value_to_string(property);
            let pointer = format!("{instance_pointer}/{prop}");
            SchemaViolation::new(ViolationCode::MissingField, pointer, message)
        }
        K::Type { .. } => {
            SchemaViolation::new(ViolationCode::TypeMismatch, instance_pointer, message)
        }
        K::Maximum { .. }
        | K::Minimum { .. }
        | K::ExclusiveMaximum { .. }
        | K::ExclusiveMinimum { .. }
        | K::MultipleOf { .. }
        | K::MaxLength { .. }
        | K::MinLength { .. }
        | K::MaxItems { .. }
        | K::MinItems { .. } => {
            SchemaViolation::new(ViolationCode::OutOfRange, instance_pointer, message)
        }
        K::Constant { expected_value } => {
            // A bare const failure NOT on a `/kind` path (those are handled as
            // discriminants in `flatten_branches`); treat as a wrong value.
            SchemaViolation::with_suggestion(
                ViolationCode::TypeMismatch,
                instance_pointer,
                message,
                format!("expected: {}", value_to_string(expected_value)),
            )
        }
        K::Enum { options } => SchemaViolation::with_suggestion(
            ViolationCode::TypeMismatch,
            instance_pointer,
            message,
            format!("allowed values: {}", value_to_string(options)),
        ),
        K::AdditionalProperties { .. } | K::UnevaluatedProperties { .. } => {
            // An unknown member of a command's nested type (refused by the wire contract).
            SchemaViolation::new(ViolationCode::AdditionalProperty, instance_pointer, message)
        }
        // Every other keyword (pattern, format, content*, etc.) is a value-shape
        // problem the model should treat as a type mismatch. `_` is required:
        // `ValidationErrorKind` is a large external enum (not exhaustively
        // matched here) and may gain keywords in any release.
        _ => SchemaViolation::new(ViolationCode::TypeMismatch, instance_pointer, message),
    }
}

/// Stringify a JSON value for a model-facing message: a string yields its
/// contents (no quotes), anything else its compact JSON form.
fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

// ---- Layer B: imperative invariants on the decoded command ------------------

/// The imperative invariants the schema cannot express. Operates on
/// the decoded [`AgentCommand`] so it is unit-testable without a JSON envelope
/// (notably the finiteness arm — see the module rustdoc).
pub(crate) fn layer_b_checks(command: &AgentCommand) -> Vec<SchemaViolation> {
    let mut out = Vec::new();
    match command {
        AgentCommand::AddAnnotation(cmd) => {
            check_add(cmd, &mut out);
        }
        AgentCommand::UpdateAnnotation(cmd) => {
            // Only `style` validity (opacity finiteness + color parseability);
            // geometry edits are SetAnchors, not the patch. The `id` was
            // already UUID-decoded.
            if let Some(style) = &cmd.patch.style {
                check_opacity_finite(style, "/patch/style/opacity", &mut out);
                check_color(style, "/patch/style/color", &mut out);
            }
        }
        AgentCommand::DeleteObject(_) => {
            // Nothing beyond the decoded `id`.
        }
        AgentCommand::SetAnchors(cmd) => {
            check_set_anchors(cmd, &mut out);
        }
        AgentCommand::AddIndicator(cmd) => {
            check_params_object(&cmd.params, "/params", &mut out);
        }
        AgentCommand::UpdateIndicator(cmd) => {
            check_params_object(&cmd.params, "/params", &mut out);
        }
        AgentCommand::RemoveIndicator(_) => {
            // Nothing beyond the decoded `id`.
        }
        AgentCommand::SetSymbol(cmd) => {
            // Symbol charset/length validity — the schema `pattern`/`length`
            // rejects this at Layer A for JSON callers; this is the
            // programmatic-caller defense (same parser as the App's nav
            // dispatch normalization — the color discipline).
            if let Some(v) = crate::agent_dto::symbol_violation_at(&cmd.symbol, "/symbol") {
                out.push(v);
            }
        }
        AgentCommand::SetTimeframe(_) => {
            // The timeframe enum is fully schema-validated at Layer A.
        }
        AgentCommand::SetVisibleRange(cmd) => {
            // The one cross-field invariant the schema cannot express:
            // ordered bounds. `start == end` is a legal one-bar window; the
            // data-extent check is the engine seam's (it owns the bars).
            if cmd.from > cmd.to {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    "/to",
                    "`from` must be at or before `to`".to_string(),
                ));
            }
        }
        AgentCommand::SetLayout(cmd) => {
            check_set_layout(cmd, &mut out);
        }
        AgentCommand::AddPane(cmd) => {
            let chart = (cmd.kind.as_ref()).is_none_or(|kind| *kind == AgentPaneKind::Chart);
            if cmd.provisional && chart {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    "/provisional",
                    "a chart is never provisional: add it docked".to_string(),
                ));
            }
            if cmd.lease.is_some() && !cmd.provisional {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    "/lease",
                    "only a provisional pane takes `lease`".to_string(),
                ));
            }
            if chart {
                if let Some(symbol) = &cmd.symbol
                    && let Some(v) = crate::agent_dto::symbol_violation_at(symbol, "/symbol")
                {
                    out.push(v);
                }
                if let Some(window) = &cmd.window {
                    if cmd.symbol.is_none() {
                        out.push(chart_needs("/symbol"));
                    }
                    if cmd.timeframe.is_none() {
                        out.push(chart_needs("/timeframe"));
                    }
                    check_window(window, "/window", &mut out);
                }
            } else {
                check_not_chart(
                    cmd.symbol.is_some(),
                    cmd.timeframe.is_some(),
                    cmd.window.is_some(),
                    "",
                    &mut out,
                );
            }
        }
        AgentCommand::SetKind(cmd) => {
            if cmd.kind == AgentPaneKind::Chart {
                if let Some(symbol) = &cmd.symbol
                    && let Some(v) = crate::agent_dto::symbol_violation_at(symbol, "/symbol")
                {
                    out.push(v);
                }
            } else {
                check_not_chart(
                    cmd.symbol.is_some(),
                    cmd.timeframe.is_some(),
                    false,
                    "",
                    &mut out,
                );
            }
        }
        AgentCommand::Popup(cmd) => {
            if cmd.kind == AgentPaneKind::Chart {
                if let Some(symbol) = &cmd.symbol
                    && let Some(v) = crate::agent_dto::symbol_violation_at(symbol, "/symbol")
                {
                    out.push(v);
                }
            } else {
                check_not_chart(
                    cmd.symbol.is_some(),
                    cmd.timeframe.is_some(),
                    false,
                    "",
                    &mut out,
                );
            }
        }
        AgentCommand::RemovePane(_)
        | AgentCommand::FocusPane(_)
        | AgentCommand::MovePane(_)
        | AgentCommand::Resize(_) => {
            // Pane-reference-only payloads — resolution (provenance,
            // active-pane, unknown-pane) is the App pane path's job.
        }
    }
    out
}

/// Layer B for `chart.set_layout`: slot indices in
/// the preset's bounds, no duplicate slots, per-slot symbol/window validity,
/// `active_slot` in bounds. The grow-or-rebind gate and the corpus-extent
/// window probes are the App pane path's job (they need live state).
fn check_set_layout(cmd: &crate::agent_command::SetLayoutCmd, out: &mut Vec<SchemaViolation>) {
    let pane_count = cmd.preset.pane_count() as u32;
    let mut seen: Vec<u32> = Vec::new();
    for (ix, slot) in cmd.panes.iter().enumerate() {
        let pointer = format!("/panes/{ix}/slot");
        if slot.slot >= pane_count {
            out.push(SchemaViolation::new(
                ViolationCode::OutOfRange,
                &pointer,
                format!(
                    "slot {} is out of bounds for `{:?}` ({} panes, slots 0..{})",
                    slot.slot,
                    cmd.preset,
                    pane_count,
                    pane_count - 1
                ),
            ));
        }
        if seen.contains(&slot.slot) {
            out.push(SchemaViolation::new(
                ViolationCode::CrossFieldInvariant,
                &pointer,
                format!("slot {} is assigned more than once", slot.slot),
            ));
        }
        seen.push(slot.slot);
        if let Some(symbol) = &slot.symbol
            && let Some(v) =
                crate::agent_dto::symbol_violation_at(symbol, &format!("/panes/{ix}/symbol"))
        {
            out.push(v);
        }
        if let Some(window) = &slot.window {
            check_window(window, &format!("/panes/{ix}/window"), out);
        }
        if slot
            .kind
            .as_ref()
            .is_some_and(|kind| *kind != AgentPaneKind::Chart)
        {
            check_not_chart(
                slot.symbol.is_some(),
                slot.timeframe.is_some(),
                slot.window.is_some(),
                &format!("/panes/{ix}"),
                out,
            );
        }
    }
    if let Some(active) = cmd.active_slot
        && active >= pane_count
    {
        out.push(SchemaViolation::new(
            ViolationCode::OutOfRange,
            "/active_slot",
            format!(
                "active_slot {} is out of bounds for `{:?}` ({} panes)",
                active, cmd.preset, pane_count
            ),
        ));
    }
}

fn chart_needs(pointer: &str) -> SchemaViolation {
    SchemaViolation::new(
        ViolationCode::MissingField,
        pointer,
        "a chart pane on a `window` needs `symbol` and `timeframe`".to_string(),
    )
}

/// Only a chart pane carries a symbol, timeframe or window.
fn check_not_chart(
    symbol: bool,
    timeframe: bool,
    window: bool,
    at: &str,
    out: &mut Vec<SchemaViolation>,
) {
    for (given, field) in [
        (symbol, "symbol"),
        (timeframe, "timeframe"),
        (window, "window"),
    ] {
        if given {
            out.push(SchemaViolation::new(
                ViolationCode::CrossFieldInvariant,
                format!("{at}/{field}"),
                format!("only a chart pane takes `{field}`"),
            ));
        }
    }
}

/// Layer B for a frozen historical window DTO: strictly-ordered bounds (an
/// empty/inverted window has no exhibit to show). The corpus-extent check is
/// the App pane path's (`range_unavailable` — it owns the metadata probes).
fn check_window(
    window: &crate::agent_dto::AgentWindow,
    pointer: &str,
    out: &mut Vec<SchemaViolation>,
) {
    if window.start_utc >= window.end_utc {
        out.push(SchemaViolation::new(
            ViolationCode::CrossFieldInvariant,
            format!("{pointer}/end_utc"),
            "`start_utc` must be before `end_utc` (a frozen window needs positive length)"
                .to_string(),
        ));
    }
}

/// Indicator `params` must be a JSON OBJECT (every catalog param schema is
/// object-rooted). The per-field validation is the host's job at apply
/// (the tool schema cannot encode per-indicator shapes); this
/// Layer-B shape check just turns a scalar/array `params` into an earlier,
/// clearer rejection than a host-side schema message.
fn check_params_object(params: &Value, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if !params.is_object() {
        out.push(SchemaViolation::with_suggestion(
            ViolationCode::TypeMismatch,
            pointer,
            "indicator params must be a JSON object".to_string(),
            "e.g. {\"period\": 20} — see the indicator's parameter schema".to_string(),
        ));
    }
}

fn check_add(cmd: &AddAnnotationCmd, out: &mut Vec<SchemaViolation>) {
    check_opacity_finite(&cmd.style, "/style/opacity", out);
    check_color(&cmd.style, "/style/color", out);
    // Geometry checks share one source of truth with `set_anchors` (the per-shape
    // helpers below), parameterized by the payload pointer prefix.
    match &cmd.primitive {
        AnnotationPrimitive::Horizontal(h) => {
            check_horizontal_anchor(&h.anchor, "/primitive/payload/anchor", out);
        }
        AnnotationPrimitive::Trendline(t) => {
            check_trendline_corners(&t.a, &t.b, "/primitive/payload", out);
        }
        AnnotationPrimitive::Rectangle(r) => {
            check_rectangle_corners(&r.a, &r.b, "/primitive/payload", out);
        }
        AnnotationPrimitive::Vertical(v) => {
            check_vertical_anchor(&v.anchor, "/primitive/payload/anchor", out);
        }
        AnnotationPrimitive::FibRetracement(f) => {
            check_fib_swing(&f.a, &f.b, "/primitive/payload", out);
            check_fib_levels(&f.levels, "/primitive/payload/levels", out);
        }
        AnnotationPrimitive::Text(t) => {
            check_time_price_corner(&t.anchor, "/primitive/payload/anchor", out);
            if cmd.label.as_deref().is_none_or(|l| l.trim().is_empty()) {
                out.push(SchemaViolation::with_suggestion(
                    ViolationCode::CrossFieldInvariant,
                    "/label",
                    "a text annotation's content is its `label`, which is missing or blank"
                        .to_string(),
                    "set `label` to the note's text".to_string(),
                ));
            }
        }
        AnnotationPrimitive::Position(p) => {
            let well_formed = check_position(
                &p.entry,
                &p.end,
                p.stop,
                p.target,
                "/primitive/payload",
                out,
            );
            if let Anchor::TimePrice { price, .. } = p.entry
                && well_formed
                && !p.side.orders(p.stop, price, p.target)
            {
                out.push(position_side_violation(p.side, "/primitive/payload"));
            }
        }
        AnnotationPrimitive::Drawing(d) => {
            let pointer = "/primitive/payload";
            check_drawing_points(&d.points, &format!("{pointer}/points"), out);
            if !d.tool.points().admits(d.points.len()) {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    format!("{pointer}/points"),
                    format!(
                        "a {} takes {} point(s), not {}",
                        d.tool.name(),
                        d.tool.points(),
                        d.points.len()
                    ),
                ));
            } else if d.points.len() > 1 && d.points[0] == d.points[1] {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    format!("{pointer}/points"),
                    "points 0 and 1 must differ".to_string(),
                ));
            }
            match d.tool.levels() {
                Levels::Ratios { max } => {
                    check_ratios(&d.levels, max, &format!("{pointer}/levels"), out);
                }
                Levels::None if !d.levels.is_empty() => out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    format!("{pointer}/levels"),
                    format!("a {} takes no levels", d.tool.name()),
                )),
                Levels::None => {}
            }
            if d.tool.needs_label() && cmd.label.as_deref().is_none_or(|l| l.trim().is_empty()) {
                out.push(SchemaViolation::with_suggestion(
                    ViolationCode::CrossFieldInvariant,
                    "/label",
                    format!(
                        "a {}'s content is its `label`, which is missing or blank",
                        d.tool.name()
                    ),
                    "set `label` to its text, or an icon's symbol".to_string(),
                ));
            }
        }
    }
}

/// Each point a `time_price` anchor; the count against the tool is the caller's.
fn check_drawing_points(points: &[Anchor], pointer: &str, out: &mut Vec<SchemaViolation>) {
    for (ix, point) in points.iter().enumerate() {
        check_time_price_corner(point, &format!("{pointer}/{ix}"), out);
    }
}

/// Layer B for `set_anchors`: the SAME per-shape geometry invariants as
/// `add`, on the absolute `AnnotationAnchors` payload (pointer prefix
/// `/anchors/payload`). No style/color checks — `set_anchors` is geometry-only.
/// The anchor-variant↔shape agreement against the *target's* primitive is the
/// dispatcher's runtime job (`AnchorShapeMismatch`) — it needs the live
/// object; here we validate the supplied anchors are internally well-formed for
/// the shape the agent named.
///
/// Exhaustive over [`AnnotationAnchors`] (no `_`): in-crate, a new variant must
/// force a decision here (`#[non_exhaustive]` binds only downstream crates).
fn check_set_anchors(cmd: &SetAnchorsCmd, out: &mut Vec<SchemaViolation>) {
    match &cmd.anchors {
        AnnotationAnchors::Horizontal { anchor } => {
            check_horizontal_anchor(anchor, "/anchors/payload/anchor", out);
        }
        AnnotationAnchors::Trendline { a, b } => {
            check_trendline_corners(a, b, "/anchors/payload", out);
        }
        AnnotationAnchors::Rectangle { a, b } => {
            check_rectangle_corners(a, b, "/anchors/payload", out);
        }
        AnnotationAnchors::Vertical { anchor } => {
            check_vertical_anchor(anchor, "/anchors/payload/anchor", out);
        }
        AnnotationAnchors::FibRetracement { a, b } => {
            check_fib_swing(a, b, "/anchors/payload", out);
        }
        AnnotationAnchors::Text { anchor } => {
            check_time_price_corner(anchor, "/anchors/payload/anchor", out);
        }
        // The side lives on the target object; apply checks the order against it.
        AnnotationAnchors::Position {
            entry,
            end,
            stop,
            target,
        } => {
            check_position(entry, end, *stop, *target, "/anchors/payload", out);
        }
        // The count against the target's tool is apply's (`AnchorShapeMismatch`).
        AnnotationAnchors::Drawing { points } => {
            check_drawing_points(points, "/anchors/payload/points", out);
        }
    }
}

/// A position's geometry, side aside: a `time_price` entry, a `time_only` end
/// after it, positive prices. True when well-formed, so the side's order can be
/// checked on real numbers.
fn check_position(
    entry: &Anchor,
    end: &Anchor,
    stop: f64,
    target: f64,
    payload_pointer: &str,
    out: &mut Vec<SchemaViolation>,
) -> bool {
    let before = out.len();
    check_time_price_corner(entry, &format!("{payload_pointer}/entry"), out);
    let end_pointer = format!("{payload_pointer}/end");
    match end {
        Anchor::TimeOnly { time } => check_finite(*time, &format!("{end_pointer}/time"), out),
        _ => out.push(SchemaViolation::with_suggestion(
            ViolationCode::CrossFieldInvariant,
            end_pointer.clone(),
            "a position's `end` is its right edge, a moment in time".to_string(),
            "use a `time_only` anchor".to_string(),
        )),
    }
    check_price(stop, &format!("{payload_pointer}/stop"), out);
    check_price(target, &format!("{payload_pointer}/target"), out);
    if let (Anchor::TimePrice { time: start, .. }, Anchor::TimeOnly { time: stop_at }) =
        (entry, end)
        && stop_at <= start
    {
        out.push(SchemaViolation::new(
            ViolationCode::CrossFieldInvariant,
            end_pointer,
            "a position's `end` must be later than its entry".to_string(),
        ));
    }
    out.len() == before
}

/// The stop and target sit on the wrong sides of the entry for `side`.
fn position_side_violation(side: PositionSide, payload_pointer: &str) -> SchemaViolation {
    let order = match side {
        PositionSide::Long => "a long needs stop < entry < target",
        PositionSide::Short => "a short needs target < entry < stop",
    };
    SchemaViolation::new(
        ViolationCode::CrossFieldInvariant,
        payload_pointer,
        order.to_string(),
    )
}

/// A fib's swing: two `time_price` anchors at different prices (equal prices
/// put every level on one line).
fn check_fib_swing(a: &Anchor, b: &Anchor, payload_pointer: &str, out: &mut Vec<SchemaViolation>) {
    check_time_price_corner(a, &format!("{payload_pointer}/a"), out);
    check_time_price_corner(b, &format!("{payload_pointer}/b"), out);
    if let (Anchor::TimePrice { price: ap, .. }, Anchor::TimePrice { price: bp, .. }) = (a, b)
        && ap == bp
    {
        out.push(SchemaViolation::new(
            ViolationCode::CrossFieldInvariant,
            payload_pointer,
            "a retracement's `a` and `b` must differ in price".to_string(),
        ));
    }
}

/// At least one level, each finite and in `[-5, 5]`.
fn check_fib_levels(levels: &[f64], pointer: &str, out: &mut Vec<SchemaViolation>) {
    check_ratios(levels, 5.0, pointer, out);
}

/// At least one ratio, each finite and in `[-max, max]`.
fn check_ratios(levels: &[f64], max: f64, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if levels.is_empty() {
        out.push(SchemaViolation::with_suggestion(
            ViolationCode::OutOfRange,
            pointer,
            "a levelled drawing needs at least one level".to_string(),
            "e.g. [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1]".to_string(),
        ));
    }
    for (ix, r) in levels.iter().enumerate() {
        let at = format!("{pointer}/{ix}");
        if !r.is_finite() {
            check_finite(*r, &at, out);
        } else if !(-max..=max).contains(r) {
            out.push(SchemaViolation::new(
                ViolationCode::OutOfRange,
                at,
                format!("a level is a ratio in [-{max}, {max}]"),
            ));
        }
    }
}

/// A vertical shape needs a time anchor; price, if present, is ignored.
fn check_vertical_anchor(anchor: &Anchor, anchor_pointer: &str, out: &mut Vec<SchemaViolation>) {
    match anchor {
        Anchor::TimeOnly { time } | Anchor::TimePrice { time, .. } => {
            check_finite(*time, &format!("{anchor_pointer}/time"), out);
        }
        Anchor::PriceOnly { .. } | Anchor::TimeRange { .. } => {
            out.push(SchemaViolation::with_suggestion(
                ViolationCode::CrossFieldInvariant,
                anchor_pointer,
                "a vertical line needs a time anchor".to_string(),
                "use a `time_only` anchor".to_string(),
            ))
        }
    }
}

/// A horizontal shape needs a price anchor; time, if present, is finiteness-
/// checked but otherwise ignored. `anchor_pointer` is the RFC-6901 pointer to
/// the anchor object.
fn check_horizontal_anchor(anchor: &Anchor, anchor_pointer: &str, out: &mut Vec<SchemaViolation>) {
    match anchor {
        Anchor::PriceOnly { price } | Anchor::TimePrice { price, .. } => {
            check_price(*price, &format!("{anchor_pointer}/price"), out);
            if let Anchor::TimePrice { time, .. } = anchor {
                check_finite(*time, &format!("{anchor_pointer}/time"), out);
            }
        }
        Anchor::TimeOnly { .. } | Anchor::TimeRange { .. } => {
            out.push(SchemaViolation::with_suggestion(
                ViolationCode::CrossFieldInvariant,
                anchor_pointer,
                "a horizontal line needs a price anchor".to_string(),
                "use a `price_only` (or `time_price`) anchor".to_string(),
            ))
        }
    }
}

/// Both trendline endpoints must be valid `time_price` corners and distinct.
/// `payload_pointer` is the pointer to the payload object (corners at
/// `{payload_pointer}/a` and `/b`).
fn check_trendline_corners(
    a: &Anchor,
    b: &Anchor,
    payload_pointer: &str,
    out: &mut Vec<SchemaViolation>,
) {
    check_time_price_corner(a, &format!("{payload_pointer}/a"), out);
    check_time_price_corner(b, &format!("{payload_pointer}/b"), out);
    // Distinct endpoints — a zero-length trendline is degenerate.
    if a == b {
        out.push(SchemaViolation::new(
            ViolationCode::CrossFieldInvariant,
            payload_pointer,
            "trendline endpoints `a` and `b` must differ".to_string(),
        ));
    }
}

/// Both rectangle corners must be valid `time_price` corners and the box must be
/// non-degenerate (corners differ on BOTH axes). The point-/edge-degenerate
/// cases emit a SINGLE combined violation at `{payload_pointer}` (so the
/// (pointer, code) dedup never collapses two into a misleading half).
fn check_rectangle_corners(
    a: &Anchor,
    b: &Anchor,
    payload_pointer: &str,
    out: &mut Vec<SchemaViolation>,
) {
    check_time_price_corner(a, &format!("{payload_pointer}/a"), out);
    check_time_price_corner(b, &format!("{payload_pointer}/b"), out);
    if let (
        Anchor::TimePrice {
            time: at,
            price: ap,
        },
        Anchor::TimePrice {
            time: bt,
            price: bp,
        },
    ) = (a, b)
    {
        let message = match (at == bt, ap == bp) {
            (true, true) => Some(
                "rectangle corners are identical (zero-area box) — \
                 time AND price must differ",
            ),
            (true, false) => Some("rectangle corners share a time (zero-width box)"),
            (false, true) => Some("rectangle corners share a price (zero-height box)"),
            (false, false) => None,
        };
        if let Some(message) = message {
            out.push(SchemaViolation::new(
                ViolationCode::CrossFieldInvariant,
                payload_pointer,
                message.to_string(),
            ));
        }
    }
}

/// A trendline / rectangle corner must be a `time_price` anchor (it needs both
/// axes). Also range/finiteness-checks the two axes when it is.
fn check_time_price_corner(anchor: &Anchor, pointer: &str, out: &mut Vec<SchemaViolation>) {
    match anchor {
        Anchor::TimePrice { time, price } => {
            check_finite(*time, &format!("{pointer}/time"), out);
            check_price(*price, &format!("{pointer}/price"), out);
        }
        Anchor::TimeRange { start, end } => {
            // Not a valid corner, but range-check it anyway so the model gets
            // every actionable error in one turn.
            check_finite(*start, &format!("{pointer}/start"), out);
            check_finite(*end, &format!("{pointer}/end"), out);
            // `>=` (not `!(start < end)`): on a NaN bound this is false, so we
            // don't double-report — `check_finite` above already flagged it.
            // Emit at `{pointer}/end` (a distinct key from the corner-type
            // violation below at `{pointer}`) so the (pointer, code) dedup keeps
            // BOTH — the model gets the bounds error AND the more-actionable
            // "use a time_price anchor" guidance.
            if start >= end {
                out.push(SchemaViolation::new(
                    ViolationCode::CrossFieldInvariant,
                    format!("{pointer}/end"),
                    "`start` must be earlier than `end`".to_string(),
                ));
            }
            push_needs_time_price(pointer, out);
        }
        Anchor::PriceOnly { .. } | Anchor::TimeOnly { .. } => push_needs_time_price(pointer, out),
    }
}

fn push_needs_time_price(pointer: &str, out: &mut Vec<SchemaViolation>) {
    out.push(SchemaViolation::with_suggestion(
        ViolationCode::CrossFieldInvariant,
        pointer,
        "this corner needs both a time and a price".to_string(),
        "use a `time_price` anchor".to_string(),
    ));
}

/// Finiteness + strict positivity for a price (the schema enforces only the
/// generous `[0, 1e12]` band; `> 0` is the documented Layer-B contract).
fn check_price(price: f64, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if !price.is_finite() {
        out.push(SchemaViolation::new(
            ViolationCode::NotFinite,
            pointer,
            "price must be a finite number".to_string(),
        ));
    } else if price <= 0.0 {
        out.push(SchemaViolation::new(
            ViolationCode::OutOfRange,
            pointer,
            "price must be strictly greater than 0".to_string(),
        ));
    }
}

fn check_finite(value: f64, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if !value.is_finite() {
        out.push(SchemaViolation::new(
            ViolationCode::NotFinite,
            pointer,
            "must be a finite number".to_string(),
        ));
    }
}

fn check_opacity_finite(style: &AgentStyle, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if !style.opacity.is_finite() {
        out.push(SchemaViolation::new(
            ViolationCode::NotFinite,
            pointer,
            "opacity must be a finite number".to_string(),
        ));
    }
}

/// Color-STRING validity — the one fallible field the schema
/// can't express (it is a free-form `type: string`). The gate validates the
/// string parses so a bad color is rejected in the SAME turn as geometry errors
/// (completing the collect-all-violations contract). This is *validation only*:
/// the actual color→packed-`u32` MAPPING stays in the dispatcher's DTO
/// `TryFrom`. Reuses [`crate::agent_dto::color_violation_at`] so the
/// gate and the dispatcher share one parser + one structured-error shape.
fn check_color(style: &AgentStyle, pointer: &str, out: &mut Vec<SchemaViolation>) {
    if let Some(violation) = crate::agent_dto::color_violation_at(&style.color, pointer) {
        out.push(violation);
    }
}

// ---- finalization -----------------------------------------------------------

/// Dedup by `(pointer, code)`, cap at [`MAX_VIOLATIONS`], and wrap into an
/// [`IngestRejection`] tagged with the command kind.
fn finalize(command_kind: Option<&str>, violations: Vec<SchemaViolation>) -> IngestRejection {
    let mut seen: Vec<(String, ViolationCode)> = Vec::new();
    let mut deduped: Vec<SchemaViolation> = Vec::new();
    for v in violations {
        let key = (v.pointer.clone(), v.code);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        deduped.push(v);
        if deduped.len() >= MAX_VIOLATIONS {
            break;
        }
    }
    IngestRejection {
        command_kind: command_kind.map(str::to_string),
        violations: deduped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dto::AgentLineWidth;
    use crate::annotation::LineStyle;
    use crate::annotation::{AnnotationPrimitive, HorizontalV1};
    use serde_json::json;

    fn valid_add() -> Value {
        json!({
            "pane_id": 1,
            "primitive": { "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": 123.45 } } },
            "style": { "color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "dashed" },
            "scope": { "kind": "desk" },
            "label": "support"
        })
    }

    fn valid_set_anchors_horizontal() -> Value {
        json!({
            "pane_id": 1,
            "id": an_id(),
            "anchors": { "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": 99.5 } } }
        })
    }

    fn an_id() -> String {
        taji_types::ids::mint("object").to_string()
    }

    fn but(mut raw: Value, edit: fn(&mut Value)) -> Value {
        edit(&mut raw);
        raw
    }

    fn at(time: f64, price: f64) -> Value {
        json!({ "kind": "time_price", "time": time, "price": price })
    }

    fn drawn(color: &str, width: &str, primitive: Value) -> Value {
        json!({
            "pane_id": 1,
            "primitive": primitive,
            "style": { "color": color, "opacity": 1.0, "width": width, "line_style": "solid" },
            "scope": { "kind": "desk" }
        })
    }

    fn trendline(color: &str, a: Value, b: Value, extend_right: bool) -> Value {
        drawn(
            color,
            "thin",
            json!({ "kind": "trendline", "payload": {
                "a": a, "b": b, "extend_left": false, "extend_right": extend_right } }),
        )
    }

    fn fib(b_price: f64, levels: Value) -> Value {
        drawn(
            "red",
            "thin",
            json!({ "kind": "fib_retracement", "payload": {
                "a": at(1000.0, 10.0), "b": at(2000.0, b_price),
                "levels": levels, "extend_right": true } }),
        )
    }

    fn refusal(case: &str, tool: &str, raw: &Value) -> IngestRejection {
        ingest_chart_command(tool, raw).expect_err(case)
    }

    fn only<'a>(case: &str, rej: &'a IngestRejection) -> &'a SchemaViolation {
        assert_eq!(
            rej.violations.len(),
            1,
            "{case}: expected one violation: {rej:?}"
        );
        &rej.violations[0]
    }

    fn has(rej: &IngestRejection, code: ViolationCode, pointer: &str) -> bool {
        rej.violations
            .iter()
            .any(|v| v.code == code && v.pointer == pointer)
    }

    // ---- well-formed calls ---------------------------------------------------

    type Decoded = fn(&AgentCommand) -> bool;

    #[test]
    fn a_well_formed_call_decodes_to_its_command() {
        let rows: &[(&str, &str, Value, Decoded)] = &[
            (
                "a delete",
                TOOL_DELETE_OBJECT,
                json!({ "pane_id": 1, "id": an_id() }),
                |c| matches!(c, AgentCommand::DeleteObject(_)),
            ),
            (
                "a horizontal's anchors",
                TOOL_SET_ANCHORS,
                valid_set_anchors_horizontal(),
                |c| matches!(c, AgentCommand::SetAnchors(_)),
            ),
            (
                "a rectangle's anchors",
                TOOL_SET_ANCHORS,
                json!({
                    "pane_id": 1, "id": an_id(),
                    "anchors": { "kind": "rectangle", "payload": {
                        "a": at(1000.0, 10.0), "b": at(2000.0, 20.0) } }
                }),
                |c| matches!(c, AgentCommand::SetAnchors(_)),
            ),
            (
                "an indicator's update",
                TOOL_UPDATE_INDICATOR,
                json!({ "pane_id": 2, "id": an_id(), "params": { "period": 50 } }),
                |c| matches!(c, AgentCommand::UpdateIndicator(_)),
            ),
            (
                "an indicator's removal",
                TOOL_REMOVE_INDICATOR,
                json!({ "pane_id": 3, "id": an_id() }),
                |c| matches!(c, AgentCommand::RemoveIndicator(_)),
            ),
            (
                "a symbol",
                TOOL_SET_SYMBOL,
                json!({ "pane_id": 1, "symbol": "equity:NVDA" }),
                |c| matches!(c, AgentCommand::SetSymbol(_)),
            ),
            (
                // The wire's closed body type refuses it before this gate.
                "a symbol beside an unknown root member",
                TOOL_SET_SYMBOL,
                json!({ "pane_id": 1, "symbol": "equity:AAPL", "zoom_to_fit": true }),
                |c| matches!(c, AgentCommand::SetSymbol(_)),
            ),
            (
                "a timeframe",
                TOOL_SET_TIMEFRAME,
                json!({ "pane_id": 1, "timeframe": "D" }),
                |c| matches!(c, AgentCommand::SetTimeframe(_)),
            ),
            (
                "a range of one bar",
                TOOL_SET_VISIBLE_RANGE,
                json!({ "pane_id": 1, "from": 1_700_000_000, "to": 1_700_000_000 }),
                |c| matches!(c, AgentCommand::SetVisibleRange(_)),
            ),
            (
                "a chart pane",
                TOOL_ADD_PANE,
                json!({
                    "anchor_pane_id": 3, "position": "below",
                    "symbol": "equity:BRK.B", "timeframe": "1h"
                }),
                |c| matches!(c, AgentCommand::AddPane(_)),
            ),
            (
                "a pane whose anchor and position default",
                TOOL_ADD_PANE,
                json!({ "kind": "ladder" }),
                |c| {
                    matches!(
                        c,
                        AgentCommand::AddPane(AddPaneCmd {
                            anchor_pane_id: None,
                            position: None,
                            ..
                        })
                    )
                },
            ),
            (
                "a pane's removal",
                TOOL_REMOVE_PANE,
                json!({ "pane_id": 7 }),
                |c| matches!(c, AgentCommand::RemovePane(_)),
            ),
            (
                "a pane's focus",
                TOOL_FOCUS_PANE,
                json!({ "pane_id": 7 }),
                |c| matches!(c, AgentCommand::FocusPane(_)),
            ),
            (
                "a pane's move",
                TOOL_MOVE_PANE,
                json!({ "pane_id": 7, "anchor_pane_id": 3, "position": "tab" }),
                |c| matches!(c, AgentCommand::MovePane(_)),
            ),
            (
                "a split's resize",
                TOOL_RESIZE,
                json!({ "split": 4, "at": 9 }),
                |c| matches!(c, AgentCommand::Resize(_)),
            ),
            ("a popup", TOOL_POPUP, json!({ "kind": "watchlist" }), |c| {
                matches!(c, AgentCommand::Popup(_))
            }),
        ];
        for (case, tool, raw, decoded) in rows {
            let cmd = ingest_chart_command(tool, raw).expect(case);
            assert!(decoded(&cmd), "{case}: {cmd:?}");
        }
    }

    #[test]
    fn a_decoded_command_holds_the_fields_it_was_sent() {
        let Ok(AgentCommand::AddAnnotation(add)) =
            ingest_chart_command(TOOL_ADD_ANNOTATION, &valid_add())
        else {
            panic!("a valid add_annotation ingests");
        };
        assert_eq!(add.label.as_deref(), Some("support"));
        assert_eq!(add.style.width, AgentLineWidth::Medium);

        let Ok(AgentCommand::AddIndicator(add)) =
            ingest_chart_command(TOOL_ADD_INDICATOR, &valid_add_indicator())
        else {
            panic!("a valid add_indicator ingests");
        };
        assert_eq!(add.definition, "macd@1");
        assert_eq!(add.params, json!({ "period": 20 }));

        // The window's settings dialog posts `preview` and `was`: off the
        // schema, they pass the gate and decode.
        let raw = json!({ "pane_id": 2, "id": an_id(), "params": { "period": 50 }, "preview": true, "was": { "period": 9 } });
        let Ok(AgentCommand::UpdateIndicator(cmd)) =
            ingest_chart_command(TOOL_UPDATE_INDICATOR, &raw)
        else {
            panic!("the window's update ingests");
        };
        assert!(cmd.preview);
        assert_eq!(cmd.was, Some(json!({ "period": 9 })));

        let raw = json!({
            "preset": "quad_grid",
            "panes": [
                { "slot": 0, "symbol": "equity:SPY", "timeframe": "5m" },
                { "slot": 1, "symbol": "equity:SPY", "timeframe": "5m",
                  "window": { "start_utc": 100, "end_utc": 200 } },
                { "slot": 2 }
            ],
            "active_slot": 0
        });
        let Ok(AgentCommand::SetLayout(cmd)) = ingest_chart_command(TOOL_SET_LAYOUT, &raw) else {
            panic!("a valid set_layout ingests");
        };
        assert_eq!(cmd.panes.len(), 3);
        assert_eq!(
            cmd.panes[1]
                .window
                .as_ref()
                .map(|w| (w.start_utc, w.end_utc)),
            Some((100, 200))
        );
        assert!(cmd.panes[2].symbol.is_none() && cmd.panes[2].window.is_none());
    }

    #[test]
    fn a_symbol_is_one_item_on_every_verb_that_takes_one() {
        for symbol in ["option:AAPL 261218C300", "index:$SPX.X", "continuous:@MNQ"] {
            ingest_chart_command(
                TOOL_ADD_PANE,
                &json!({
                    "anchor_pane_id": 1, "position": "right",
                    "symbol": symbol, "timeframe": "1m"
                }),
            )
            .unwrap_or_else(|rej| panic!("add_pane `{symbol}`: {rej:?}"));
            ingest_chart_command(
                TOOL_SET_LAYOUT,
                &json!({ "preset": "two_col", "panes": [{ "slot": 1, "symbol": symbol }] }),
            )
            .unwrap_or_else(|rej| panic!("set_layout `{symbol}`: {rej:?}"));
        }
        let cmd = ingest_chart_command(
            TOOL_SET_SYMBOL,
            &json!({ "pane_id": 1, "symbol": "option:AAPL 261218C300" }),
        )
        .expect("a TradeStation option contract ingests");
        assert!(matches!(cmd, AgentCommand::SetSymbol(_)));

        for bad in [
            "",
            "SP$Y",
            "AAPL",
            "equity:AAPL;",
            "equity:AAPL,equity:MSFT",
        ] {
            let rej = refusal(
                bad,
                TOOL_SET_SYMBOL,
                &json!({ "pane_id": 1, "symbol": bad }),
            );
            assert!(
                rej.violations.iter().all(|v| v.pointer == "/symbol"),
                "`{bad}`: {rej:?}"
            );
        }
    }

    #[test]
    fn set_timeframe_takes_seconds_and_refuses_counts_past_the_limits() {
        for word in [
            "30S", "1S", "0s", "60s", "05s", "1441", "25H", "7", "3H", "1D", "1Y",
        ] {
            let rej = ingest_chart_command(
                TOOL_SET_TIMEFRAME,
                &json!({ "pane_id": 1, "timeframe": word }),
            )
            .expect_err("no such interval");
            assert_eq!(rej.violations[0].pointer, "/timeframe", "{word}: {rej:?}");
        }
        for word in ["1s", "5s", "59s", "7m", "3h", "2D", "2W", "3M", "D"] {
            ingest_chart_command(
                TOOL_SET_TIMEFRAME,
                &json!({ "pane_id": 1, "timeframe": word }),
            )
            .unwrap_or_else(|rej| panic!("{word}: {rej:?}"));
        }
    }

    // ---- routing ------------------------------------------------------------

    #[test]
    fn unknown_tool_is_unsupported_command() {
        let rej = ingest_chart_command("chart.frobnicate", &json!({}))
            .expect_err("unknown tool rejected");
        let v = only("an unknown tool", &rej);
        assert_eq!(v.code, ViolationCode::UnsupportedCommand);
        assert_eq!(v.pointer, "");
        assert!(
            rej.command_kind.is_none(),
            "no command kind for unknown tool"
        );
        assert!(
            v.suggestion
                .as_deref()
                .unwrap()
                .contains("chart.add_annotation")
        );
    }

    // ---- Layer A: schema gate ----------------------------------------------

    #[test]
    fn an_unknown_style_member_is_refused() {
        let mut raw = valid_add();
        raw["style"]["future_field"] = json!("x");
        let rej = ingest_chart_command(TOOL_ADD_ANNOTATION, &raw).expect_err("refused");
        assert!(
            has(&rej, ViolationCode::AdditionalProperty, "/style"),
            "{rej:?}"
        );
    }

    #[test]
    fn the_schema_gate_refuses_a_bad_field_at_its_pointer() {
        for (case, tool, raw, code, pointer) in [
            (
                "no style",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r.as_object_mut().unwrap().remove("style");
                }),
                ViolationCode::MissingField,
                "/style",
            ),
            (
                "an add with no pane_id",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r.as_object_mut().unwrap().remove("pane_id");
                }),
                ViolationCode::MissingField,
                "/pane_id",
            ),
            (
                "a delete with no pane_id",
                TOOL_DELETE_OBJECT,
                json!({ "id": an_id() }),
                ViolationCode::MissingField,
                "/pane_id",
            ),
            (
                "a pane_id past u32",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| r["pane_id"] = json!(4_294_967_296u64)),
                ViolationCode::OutOfRange,
                "/pane_id",
            ),
            (
                "a scope's pane_id past u32",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r["scope"] = json!({ "kind": "pane", "pane_id": 4_294_967_296u64 });
                }),
                ViolationCode::OutOfRange,
                "/scope/pane_id",
            ),
            (
                "an opacity in words",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| r["style"]["opacity"] = json!("high")),
                ViolationCode::TypeMismatch,
                "/style/opacity",
            ),
            (
                "a negative price, under two `oneOf`s",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r["primitive"]["payload"]["anchor"]["price"] = json!(-5.0);
                }),
                ViolationCode::OutOfRange,
                "/primitive/payload/anchor/price",
            ),
            (
                "a negative price in set_anchors",
                TOOL_SET_ANCHORS,
                but(valid_set_anchors_horizontal(), |r| {
                    r["anchors"]["payload"]["anchor"]["price"] = json!(-5.0);
                }),
                ViolationCode::OutOfRange,
                "/anchors/payload/anchor/price",
            ),
            (
                "a range that starts before 1970",
                TOOL_SET_VISIBLE_RANGE,
                json!({ "pane_id": 1, "from": -5, "to": 100 }),
                ViolationCode::OutOfRange,
                "/from",
            ),
        ] {
            let rej = refusal(case, tool, &raw);
            assert!(has(&rej, code, pointer), "{case}: {rej:?}");
            assert_eq!(rej.command_kind.as_deref(), Some(tool), "{case}");
            assert!(
                !rej.violations.iter().any(|v| v.pointer.is_empty()),
                "{case}: must not degrade to an empty root pointer: {rej:?}"
            );
        }

        let case = "an opacity over 1";
        let raw = but(valid_add(), |r| r["style"]["opacity"] = json!(1.5));
        let rej = refusal(case, TOOL_ADD_ANNOTATION, &raw);
        let v = only(case, &rej);
        assert_eq!(v.code, ViolationCode::OutOfRange, "{case}");
        assert_eq!(v.pointer, "/style/opacity", "{case}");

        let case = "a range in fractions of a second";
        let raw = json!({ "pane_id": 1, "from": 1.5, "to": 100 });
        let rej = refusal(case, TOOL_SET_VISIBLE_RANGE, &raw);
        assert!(
            rej.violations.iter().any(|v| v.pointer == "/from"),
            "{case}: {rej:?}"
        );

        for (case, tool, raw) in [
            (
                "a move that names no position",
                TOOL_MOVE_PANE,
                json!({ "pane_id": 7 }),
            ),
            (
                "a split at a line off the canvas",
                TOOL_RESIZE,
                json!({ "split": 4, "at": 25 }),
            ),
            (
                "an unknown position",
                TOOL_ADD_PANE,
                json!({
                    "anchor_pane_id": 3, "position": "diagonal",
                    "symbol": "equity:SPY", "timeframe": "D"
                }),
            ),
        ] {
            refusal(case, tool, &raw);
        }
    }

    #[test]
    fn a_wrong_style_word_lists_every_accepted_one() {
        for (field, bad, accepted) in [
            ("width", "bold", ["thin", "medium", "thick"].as_slice()),
            ("width", "ginormous", ["thin", "medium", "thick"].as_slice()),
            (
                "line_style",
                "dash",
                ["solid", "dashed", "dotted"].as_slice(),
            ),
        ] {
            let mut raw = valid_add();
            raw["style"][field] = json!(bad);
            let rej = refusal(bad, TOOL_ADD_ANNOTATION, &raw);
            let v = only(bad, &rej);
            assert_eq!(v.code, ViolationCode::TypeMismatch, "{bad}");
            assert_eq!(v.pointer, format!("/style/{field}"));
            assert!(v.suggestion.is_some(), "{bad}: carries options: {v:?}");
            let text = format!("{} {}", v.message, v.suggestion.as_deref().unwrap_or(""));
            for word in accepted {
                assert!(text.contains(word), "{field}: {word} missing from {text}");
            }
        }
    }

    #[test]
    fn a_missing_or_unknown_kind_is_named_at_its_tag() {
        for (case, tool, raw, pointer, offered) in [
            (
                "an unknown primitive",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| r["primitive"]["kind"] = json!("circle")),
                "/primitive/kind",
                ["horizontal", "rectangle"].as_slice(),
            ),
            (
                "an unknown anchor",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r["primitive"]["payload"]["anchor"]["kind"] = json!("bogus");
                }),
                "/primitive/payload/anchor/kind",
                ["price_only"].as_slice(),
            ),
            (
                "unknown anchors",
                TOOL_SET_ANCHORS,
                but(valid_set_anchors_horizontal(), |r| {
                    r["anchors"]["kind"] = json!("polygon");
                }),
                "/anchors/kind",
                ["horizontal"].as_slice(),
            ),
        ] {
            let rej = refusal(case, tool, &raw);
            let v = only(case, &rej);
            assert_eq!(v.code, ViolationCode::UnknownKind, "{case}");
            assert_eq!(v.pointer, pointer, "{case}");
            let offer = v.suggestion.as_deref().unwrap();
            for kind in offered {
                assert!(offer.contains(kind), "{case}: {kind} not in {offer}");
            }
        }

        let case = "a primitive with no kind";
        let raw = but(valid_add(), |r| {
            r["primitive"].as_object_mut().unwrap().remove("kind");
        });
        let rej = refusal(case, TOOL_ADD_ANNOTATION, &raw);
        let v = only(case, &rej);
        assert_eq!(v.code, ViolationCode::MissingField, "{case}");
        assert_eq!(v.pointer, "/primitive/kind", "{case}");

        let case = "an anchor with no kind";
        let raw = but(valid_add(), |r| {
            r["primitive"]["payload"]["anchor"] = json!({ "price": 100.0 });
        });
        let rej = refusal(case, TOOL_ADD_ANNOTATION, &raw);
        assert!(
            has(
                &rej,
                ViolationCode::MissingField,
                "/primitive/payload/anchor/kind"
            ),
            "{case}: {rej:?}"
        );
        assert!(
            !rej.violations
                .iter()
                .any(|v| v.pointer == "/primitive/payload/anchor/time"),
            "{case}: a field of a variant the agent never chose: {rej:?}"
        );
    }

    /// The schema admits any string: the decode refuses it.
    #[test]
    fn an_id_that_is_no_uuid_is_a_type_mismatch_at_id() {
        for (tool, raw) in [
            (
                TOOL_DELETE_OBJECT,
                json!({ "pane_id": 1, "id": "not-a-uuid" }),
            ),
            (
                TOOL_SET_ANCHORS,
                but(valid_set_anchors_horizontal(), |r| {
                    r["id"] = json!("not-a-uuid");
                }),
            ),
            (
                TOOL_UPDATE_INDICATOR,
                json!({ "pane_id": 2, "id": "not-a-uuid", "params": {} }),
            ),
        ] {
            let rej = refusal(tool, tool, &raw);
            let v = only(tool, &rej);
            assert_eq!(v.code, ViolationCode::TypeMismatch, "{tool}");
            assert_eq!(v.pointer, "/id", "{tool}");
        }
    }

    #[test]
    fn every_violation_of_a_layer_is_collected_in_one_pass() {
        for (case, tool, raw, both) in [
            (
                "a trendline with two negative prices (the schema)",
                TOOL_ADD_ANNOTATION,
                trendline("red", at(1000.0, -5.0), at(2000.0, -9.0), false),
                [
                    (ViolationCode::OutOfRange, "/primitive/payload/a/price"),
                    (ViolationCode::OutOfRange, "/primitive/payload/b/price"),
                ],
            ),
            (
                "an indicator with no definition and no params (the schema)",
                TOOL_ADD_INDICATOR,
                json!({ "pane_id": 1 }),
                [
                    (ViolationCode::MissingField, "/definition"),
                    (ViolationCode::MissingField, "/params"),
                ],
            ),
            (
                "a fib with a flat swing and a wild level (Layer B)",
                TOOL_ADD_ANNOTATION,
                fib(10.0, json!([0.5, 6.0])),
                [
                    (ViolationCode::CrossFieldInvariant, "/primitive/payload"),
                    (ViolationCode::OutOfRange, "/primitive/payload/levels/1"),
                ],
            ),
            (
                "a slot assigned twice and one past the preset (Layer B)",
                TOOL_SET_LAYOUT,
                json!({
                    "preset": "two_col",
                    "panes": [{ "slot": 0 }, { "slot": 0 }, { "slot": 2 }]
                }),
                [
                    (ViolationCode::CrossFieldInvariant, "/panes/1/slot"),
                    (ViolationCode::OutOfRange, "/panes/2/slot"),
                ],
            ),
        ] {
            let rej = refusal(case, tool, &raw);
            for (code, pointer) in both {
                assert!(has(&rej, code, pointer), "{case}: {pointer}: {rej:?}");
            }
        }
    }

    // ---- Layer B: imperative invariants ------------------------------------

    #[test]
    fn a_drawing_is_held_to_the_geometry_of_its_shape() {
        let time = |time: f64| json!({ "kind": "time_only", "time": time });
        let price = |price: f64| json!({ "kind": "price_only", "price": price });
        let vertical = |anchor: Value| {
            drawn(
                "red",
                "thin",
                json!({ "kind": "vertical", "payload": { "anchor": anchor } }),
            )
        };
        let position = |side: &str, stop: f64, target: f64, end: f64| {
            drawn(
                "red",
                "thin",
                json!({ "kind": "position", "payload": {
                    "side": side, "entry": at(1000.0, 10.0), "end": time(end),
                    "stop": stop, "target": target } }),
            )
        };
        let text = |label: &str, anchor: Value| {
            let mut raw = drawn(
                "red",
                "thin",
                json!({ "kind": "text", "payload": { "anchor": anchor } }),
            );
            raw["label"] = json!(label);
            raw
        };

        for (case, raw) in [
            (
                "a trendline on every desk",
                but(
                    trendline("red", at(1000.0, 10.0), at(2000.0, 20.0), true),
                    |r| r["scope"] = json!({ "kind": "global" }),
                ),
            ),
            ("a vertical", vertical(time(1000.0))),
            ("a long", position("long", 9.0, 12.0, 2000.0)),
            ("a short", position("short", 11.0, 8.0, 2000.0)),
            (
                "a fib",
                fib(20.0, json!([0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0])),
            ),
            ("a text", text("Breakout?", at(1000.0, 10.0))),
        ] {
            ingest_chart_command(TOOL_ADD_ANNOTATION, &raw).expect(case);
        }

        for (case, tool, raw, code, pointer) in [
            (
                "a horizontal at 0, which the schema's `minimum: 0` admits",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r["primitive"]["payload"]["anchor"]["price"] = json!(0.0);
                }),
                ViolationCode::OutOfRange,
                "/primitive/payload/anchor/price",
            ),
            (
                "a horizontal on a time",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| {
                    r["primitive"]["payload"]["anchor"] =
                        json!({ "kind": "time_only", "time": 1000.0 });
                }),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload/anchor",
            ),
            (
                "a horizontal moved onto a time",
                TOOL_SET_ANCHORS,
                but(valid_set_anchors_horizontal(), |r| {
                    r["anchors"]["payload"]["anchor"] =
                        json!({ "kind": "time_only", "time": 1000.0 });
                }),
                ViolationCode::CrossFieldInvariant,
                "/anchors/payload/anchor",
            ),
            (
                "a trendline of no length",
                TOOL_ADD_ANNOTATION,
                trendline("blue", at(1000.0, 10.0), at(1000.0, 10.0), false),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload",
            ),
            (
                "a trendline moved to no length",
                TOOL_SET_ANCHORS,
                json!({
                    "pane_id": 1, "id": an_id(),
                    "anchors": { "kind": "trendline", "payload": {
                        "a": at(1000.0, 10.0), "b": at(1000.0, 10.0) } }
                }),
                ViolationCode::CrossFieldInvariant,
                "/anchors/payload",
            ),
            (
                "a trendline end with no time",
                TOOL_ADD_ANNOTATION,
                trendline("red", price(10.0), at(2000.0, 20.0), false),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload/a",
            ),
            (
                "a vertical on a price",
                TOOL_ADD_ANNOTATION,
                vertical(price(10.0)),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload/anchor",
            ),
            (
                "a long with its stop above its entry",
                TOOL_ADD_ANNOTATION,
                position("long", 11.0, 12.0, 2000.0),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload",
            ),
            (
                "a short that ends at its entry",
                TOOL_ADD_ANNOTATION,
                position("short", 11.0, 8.0, 1000.0),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload/end",
            ),
            (
                "a fib with no levels",
                TOOL_ADD_ANNOTATION,
                fib(20.0, json!([])),
                ViolationCode::OutOfRange,
                "/primitive/payload/levels",
            ),
            (
                "a blank text",
                TOOL_ADD_ANNOTATION,
                text("  ", at(1000.0, 10.0)),
                ViolationCode::CrossFieldInvariant,
                "/label",
            ),
            (
                "a text with no time",
                TOOL_ADD_ANNOTATION,
                text("Breakout?", price(10.0)),
                ViolationCode::CrossFieldInvariant,
                "/primitive/payload/anchor",
            ),
        ] {
            let rej = refusal(case, tool, &raw);
            let v = only(case, &rej);
            assert_eq!(v.code, code, "{case}");
            assert_eq!(v.pointer, pointer, "{case}");
        }

        for (case, b, says) in [
            ("a box of no width", at(1000.0, 20.0), "zero-width"),
            ("a box of no height", at(2000.0, 10.0), "price"),
            ("a box of neither", at(1000.0, 10.0), "zero-area"),
        ] {
            let raw = drawn(
                "green",
                "medium",
                json!({ "kind": "rectangle", "payload": { "a": at(1000.0, 10.0), "b": b } }),
            );
            let rej = refusal(case, TOOL_ADD_ANNOTATION, &raw);
            let v = only(case, &rej);
            assert_eq!(v.code, ViolationCode::CrossFieldInvariant, "{case}");
            assert_eq!(v.pointer, "/primitive/payload", "{case}");
            assert!(v.message.contains(says), "{case}: {v:?}");
        }
    }

    fn valid_add_indicator() -> Value {
        json!({ "pane_id": 1, "definition": "macd@1", "params": { "period": 20 } })
    }

    #[test]
    fn what_the_schema_cannot_say_is_refused_at_its_pointer() {
        for (case, tool, raw, code, pointer) in [
            (
                "params that are a number",
                TOOL_ADD_INDICATOR,
                but(valid_add_indicator(), |r| r["params"] = json!(20)),
                ViolationCode::TypeMismatch,
                "/params",
            ),
            (
                "params that are a list",
                TOOL_UPDATE_INDICATOR,
                json!({ "pane_id": 2, "id": an_id(), "params": [20] }),
                ViolationCode::TypeMismatch,
                "/params",
            ),
            (
                "a color that is no color",
                TOOL_ADD_ANNOTATION,
                but(valid_add(), |r| r["style"]["color"] = json!("not-a-color")),
                ViolationCode::TypeMismatch,
                "/style/color",
            ),
            (
                "a patch's color that is no color",
                TOOL_UPDATE_ANNOTATION,
                json!({
                    "pane_id": 1, "id": an_id(),
                    "patch": { "style": {
                        "color": "#zzzzzz", "opacity": 0.5, "width": "thick", "line_style": "dotted" } }
                }),
                ViolationCode::TypeMismatch,
                "/patch/style/color",
            ),
            (
                "a range that runs backwards",
                TOOL_SET_VISIBLE_RANGE,
                json!({ "pane_id": 1, "from": 200, "to": 100 }),
                ViolationCode::CrossFieldInvariant,
                "/to",
            ),
            (
                "a slot's window of no length",
                TOOL_SET_LAYOUT,
                json!({
                    "preset": "two_col",
                    "panes": [{ "slot": 0, "window": { "start_utc": 100, "end_utc": 100 } }]
                }),
                ViolationCode::CrossFieldInvariant,
                "/panes/0/window/end_utc",
            ),
            (
                "a pane's window that runs backwards",
                TOOL_ADD_PANE,
                json!({
                    "anchor_pane_id": 1, "position": "right", "symbol": "equity:SPY",
                    "timeframe": "D", "window": { "start_utc": 200, "end_utc": 100 }
                }),
                ViolationCode::CrossFieldInvariant,
                "/window/end_utc",
            ),
            (
                "an active slot past the preset",
                TOOL_SET_LAYOUT,
                json!({ "preset": "single", "active_slot": 1 }),
                ViolationCode::OutOfRange,
                "/active_slot",
            ),
        ] {
            let rej = refusal(case, tool, &raw);
            assert!(has(&rej, code, pointer), "{case}: {rej:?}");
        }
    }

    #[test]
    fn only_a_chart_pane_takes_a_symbol_and_timeframe() {
        let ok = |tool, body| ingest_chart_command(tool, &body).map(|_| ());
        ok(
            TOOL_ADD_PANE,
            json!({ "anchor_pane_id": 1, "position": "right", "kind": "ladder" }),
        )
        .expect("a ladder pane takes no symbol");
        ok(
            TOOL_ADD_PANE,
            json!({ "anchor_pane_id": 1, "position": "right" }),
        )
        .expect("a chart pane inherits the focused chart's");
        let rej = ok(
            TOOL_ADD_PANE,
            json!({ "position": "right", "window": { "start_utc": 1_704_153_600, "end_utc": 1_706_659_200 } }),
        )
        .expect_err("a frozen window needs a symbol and timeframe");
        assert!(has(&rej, ViolationCode::MissingField, "/symbol"), "{rej:?}");
        assert!(
            has(&rej, ViolationCode::MissingField, "/timeframe"),
            "{rej:?}"
        );
        let rej = ok(
            TOOL_ADD_PANE,
            json!({ "anchor_pane_id": 1, "position": "right", "kind": "book", "symbol": "equity:SPY" }),
        )
        .expect_err("a book pane takes no symbol");
        assert!(
            has(&rej, ViolationCode::CrossFieldInvariant, "/symbol"),
            "{rej:?}"
        );

        ok(TOOL_SET_KIND, json!({ "pane_id": 2, "kind": "chart" })).expect("inherits");
        ok(TOOL_SET_KIND, json!({ "pane_id": 2, "kind": "ladder" })).expect("ladder");
        let rej = ok(
            TOOL_SET_KIND,
            json!({ "pane_id": 2, "kind": "ladder", "timeframe": "D" }),
        )
        .expect_err("a ladder takes no timeframe");
        assert!(
            has(&rej, ViolationCode::CrossFieldInvariant, "/timeframe"),
            "{rej:?}"
        );

        let rej = ok(
            TOOL_SET_LAYOUT,
            json!({ "preset": "two_col", "panes": [{ "slot": 1, "kind": "watchlist", "symbol": "equity:SPY" }] }),
        )
        .expect_err("a watchlist slot takes no symbol");
        assert!(
            has(&rej, ViolationCode::CrossFieldInvariant, "/panes/0/symbol"),
            "{rej:?}"
        );

        let rej = ok(
            TOOL_POPUP,
            json!({ "kind": "watchlist", "symbol": "equity:SPY" }),
        )
        .expect_err("a watchlist popup takes no symbol");
        assert!(
            has(&rej, ViolationCode::CrossFieldInvariant, "/symbol"),
            "{rej:?}"
        );
    }

    /// NaN cannot arrive through a JSON `Value`: the finiteness arm is reached
    /// by a command built in code alone.
    #[test]
    fn layer_b_rejects_non_finite_anchor() {
        assert!(
            serde_json::Number::from_f64(f64::INFINITY).is_none(),
            "JSON holds no infinity"
        );
        let nan = Anchor::PriceOnly { price: f64::NAN };
        for (case, cmd, pointer) in [
            (
                "an add",
                AgentCommand::AddAnnotation(AddAnnotationCmd {
                    pane_id: 1,
                    primitive: AnnotationPrimitive::Horizontal(HorizontalV1 { anchor: nan }),
                    style: AgentStyle {
                        color: "#000000".to_string(),
                        opacity: 1.0,
                        width: AgentLineWidth::Medium,
                        line_style: LineStyle::Solid,
                        text: None,
                    },
                    scope: crate::annotation::AnnotationScope::Desk,
                    label: None,
                }),
                "/primitive/payload/anchor/price",
            ),
            (
                "a set_anchors",
                AgentCommand::SetAnchors(SetAnchorsCmd {
                    pane_id: 1,
                    id: crate::id::ObjectId::new(),
                    anchors: AnnotationAnchors::Horizontal { anchor: nan },
                }),
                "/anchors/payload/anchor/price",
            ),
        ] {
            let violations = layer_b_checks(&cmd);
            assert!(
                violations
                    .iter()
                    .any(|v| v.code == ViolationCode::NotFinite && v.pointer == pointer),
                "{case}: {violations:?}"
            );
        }
    }

    // ---- envelope caps ------------------------------------------------------

    #[test]
    fn an_envelope_past_its_size_or_depth_cap_is_refused() {
        let mut nested = json!(1);
        for _ in 0..(MAX_ENVELOPE_DEPTH + 2) {
            nested = json!({ "n": nested });
        }
        let large = but(valid_add(), |r| {
            r["label"] = json!("x".repeat(MAX_ENVELOPE_BYTES + 1));
        });
        for (case, raw, code) in [
            ("too large", large, ViolationCode::EnvelopeTooLarge),
            ("too deep", nested, ViolationCode::EnvelopeTooDeep),
        ] {
            let rej = refusal(case, TOOL_ADD_ANNOTATION, &raw);
            assert_eq!(only(case, &rej).code, code, "{case}");
        }

        for (raw, budget, within) in [
            (json!(1), 0, true), // a scalar is depth 0
            (json!({ "a": 1 }), 1, true),
            (json!({ "a": 1 }), 0, false),
            (json!({ "a": { "b": [1, 2] } }), 3, true),
            (json!({ "a": { "b": [1, 2] } }), 2, false),
        ] {
            assert_eq!(within_depth(&raw, budget), within, "{raw} in {budget}");
        }
    }

    // ---- finalize -----------------------------------------------------------

    #[test]
    fn finalize_dedups_by_pointer_and_code_and_caps_the_count() {
        let v = vec![
            SchemaViolation::new(ViolationCode::OutOfRange, "/p", "a"),
            SchemaViolation::new(ViolationCode::OutOfRange, "/p", "b (dup)"),
            SchemaViolation::new(ViolationCode::TypeMismatch, "/p", "c (diff code)"),
        ];
        let rej = finalize(Some("t"), v);
        assert_eq!(
            rej.violations.len(),
            2,
            "dup (pointer,code) collapsed: {rej:?}"
        );

        let v: Vec<_> = (0..(MAX_VIOLATIONS + 10))
            .map(|i| SchemaViolation::new(ViolationCode::OutOfRange, format!("/p{i}"), "x"))
            .collect();
        let rej = finalize(Some("t"), v);
        assert_eq!(rej.violations.len(), MAX_VIOLATIONS, "capped");
    }
}
