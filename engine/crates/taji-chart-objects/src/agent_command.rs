//! The agent-facing chart-mutation command surface.
//!
//! Three design points dominate:
//!
//! 1. **One object-rooted struct per tool** — [`AddAnnotationCmd`],
//!    [`UpdateAnnotationCmd`], [`DeleteObjectCmd`]. Each derives `JsonSchema`
//!    with a `{"type":"object"}` root (NOT a tagged enum, which emits a root
//!    `oneOf` the Messages API rejects with HTTP 400). The `kind` discriminant
//!    is carried by the **tool name** (`chart.add_annotation` / …), never a wire
//!    field. The internally-tagged [`AgentCommand`] enum survives ONLY as the
//!    engine's internal post-routing decode type; it is never an agent-facing
//!    schema.
//! 2. **Thin DTOs at the seam** — the `add`/`update` payloads carry
//!    [`AgentStyle`](crate::agent_dto::AgentStyle) /
//!    [`AgentAnnotationPatch`](crate::agent_dto::AgentAnnotationPatch), NOT the
//!    internal packed-`u32` / physical-px / undo-diff types. [`Anchor`],
//!    [`AnnotationScope`], [`ObjectId`] are reused verbatim (already wire-clean).
//! 3. **Engine mints ids + stamps provenance; the agent never does** —
//!    [`AddAnnotationCmd`] structurally omits `id` and `source`; there is no
//!    place on the wire for an agent to spoof an `id` or `owner = User`. On
//!    `update`/`delete`, the agent-supplied [`ObjectId`] is a *reference* that
//!    must resolve to an existing object (else `unknown_object`), never an
//!    insert key.
//!
//! # Strictness posture — load-bearing
//!
//! - **Unknown FIELD in a nested type → refused** (`deny_unknown_fields`):
//!   a member the kernel does not know is refused, never ignored (the wire
//!   contract).
//! - **Unknown FIELD at a command's root → ignored** here
//!   ([`forward_compat_unknown_field_is_ignored`]); the wire refuses it first,
//!   its body type being closed.
//! - **Unknown KIND / tool name → hard reject** as a structured
//!   `unsupported_command` / `unknown_kind`
//!   [`IngestRejection`](crate::agent_error::IngestRejection) (you cannot apply
//!   a mutation you cannot interpret). That rejection round-trips to the model.
//!
//! # Routing: the `pane_id` field
//!
//! The agent has **no cursor** — it cannot resolve a target pane from a click
//! the way the human editor does. So every command carries an explicit
//! `pane_id`: the numeric id of
//! the pane the agent learned from the chart read model. It is **unambiguous
//! under split panes / multiple panes on one symbol**, where a bare symbol
//! would not be. The desk is resolved separately (the wire path names it);
//! `pane_id` resolves the pane within that desk, and thereby the **seam**: the
//! pane's symbol selects the annotation set, the pane's engine holds the
//! indicator state. The dispatcher does that resolution and emits a structured
//! `unknown_pane` when the id does not resolve in the routed desk.
//!
//! `pane_id` is a routing **reference**, exactly like the `id` on
//! `update`/`delete` — the agent never mints it. It is a raw `u32` (mirroring
//! `taji_chart::pane::PaneId` and `AnnotationScope::Pane`) rather than an
//! imported type, to avoid the `taji-chart → taji-chart-objects` crate cycle;
//! the `range(max = u32::MAX)` schemars bound keeps the schema's admitted band
//! identical to what serde decodes (without it an
//! out-of-`u32` value slips past the schema to an unlocatable decode failure
//! instead of a clean `/pane_id` rejection).
//!
//! This module DEFINES the types + emits the per-tool schemas
//! ([`agent_tool_schemas`]); the validate-before-deserialize ingest gate that
//! consumes them is in `agent_ingest`. The surface is the annotation
//! track — `add` / `update` / `delete` + the absolute-geometry
//! `set_anchors` — plus the indicator track: catalog-bind
//! `add_indicator` / `update_indicator` / `remove_indicator` (a definition
//! from the bundled catalog; no compile path) — plus the **navigation
//! track** (view-state class):
//! `set_symbol` / `set_timeframe` / `set_visible_range`. Nav
//! commands share the gate + schemas but NEVER lower to a [`ChartCommand`] —
//! the App dispatches them on the view-state path (`apply_switch` / the
//! explicit-navigation seam), not the undo log. There is no propose/accept step:
//! commands auto-apply.

use schemars::{JsonSchema, Schema};
use serde::Deserialize;

use crate::agent_dto::{
    AgentAnnotationPatch, AgentLayoutPreset, AgentPanePosition, AgentStyle, AgentWindow,
    DtoConversionError,
};
use crate::annotation::{
    Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive, AnnotationScope,
    AnnotationStyle,
};
use crate::command::ChartCommand;
use crate::id::ObjectId;
use crate::source::ChartObjectSource;

/// The stable tool name for the add-annotation command. The `kind` discriminant
/// is the tool NAME, not a wire field.
pub const TOOL_ADD_ANNOTATION: &str = "chart.add_annotation";
/// The stable tool name for the update-annotation command.
pub const TOOL_UPDATE_ANNOTATION: &str = "chart.update_annotation";
/// The stable tool name for the delete-object command.
pub const TOOL_DELETE_OBJECT: &str = "chart.delete_object";
/// The stable tool name for the set-anchors (absolute-geometry) command.
pub const TOOL_SET_ANCHORS: &str = "chart.set_anchors";
/// The stable tool name for the add-indicator (catalog-bind) command.
pub const TOOL_ADD_INDICATOR: &str = "chart.add_indicator";
/// The stable tool name for the update-indicator (params-replace) command.
pub const TOOL_UPDATE_INDICATOR: &str = "chart.update_indicator";
/// The stable tool name for the remove-indicator command.
pub const TOOL_REMOVE_INDICATOR: &str = "chart.remove_indicator";
/// The stable tool name for the set-symbol navigation command.
pub const TOOL_SET_SYMBOL: &str = "chart.set_symbol";
/// The stable tool name for the set-timeframe navigation command.
pub const TOOL_SET_TIMEFRAME: &str = "chart.set_timeframe";
/// The stable tool name for the set-visible-range navigation command.
pub const TOOL_SET_VISIBLE_RANGE: &str = "chart.set_visible_range";
/// The stable tool name for the set-layout pane-structure command.
pub const TOOL_SET_LAYOUT: &str = "chart.set_layout";
/// The stable tool name for the add-pane pane-structure command.
pub const TOOL_ADD_PANE: &str = "chart.add_pane";
/// The stable tool name for the remove-pane pane-structure command.
pub const TOOL_REMOVE_PANE: &str = "chart.remove_pane";
/// The stable tool name for the focus-pane view-state command.
pub const TOOL_FOCUS_PANE: &str = "chart.focus_pane";
/// The stable tool name for the set-kind pane-structure command.
pub const TOOL_SET_KIND: &str = "chart.set_kind";
/// The stable tool name for the move-pane pane-structure command.
pub const TOOL_MOVE_PANE: &str = "chart.move_pane";
/// The stable tool name for the resize pane-structure command.
pub const TOOL_RESIZE: &str = "chart.resize";
/// The stable tool name for the popup pane-structure command.
pub const TOOL_POPUP: &str = "chart.popup";

/// Per-tool payload for `chart.add_annotation`. Object-rooted
/// (a struct, not a tagged enum) so its compiled schema root is
/// `{"type":"object"}` — registrable as an Anthropic tool `input_schema`.
///
/// Carries NO `id` and NO `source`: the engine mints the
/// [`ObjectId`](crate::id::ObjectId) and stamps `owner = Agent` + desk /
/// model / turn at the ingest boundary. The agent supplies only the
/// user-meaningful shape.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Draw a new annotation on the chart (a horizontal price line, a trendline, a rectangle, or any other drawing tool). The engine assigns the new object's id and records that the agent drew it; you do not supply an id. Answers `{\"node\":\"desk/<id>/chart/<pane>/objects/<id>\",\"seq\":N}`: the new id is the last segment of `node`; use it for follow-up edits. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct AddAnnotationCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane to draw on, as learned \
            from the chart read model. This selects which pane (and thus which \
            symbol's chart) the annotation is added to."
    )]
    pub pane_id: u32,

    /// Which shape to draw + its shape-specific geometry.
    #[schemars(description = "The shape to draw and its anchor geometry. Pick \
        `horizontal` (one price level), `trendline` (a segment between two \
        time/price points), or `rectangle` (a box between two corners).")]
    pub primitive: AnnotationPrimitive,

    /// Visual styling (thin DTO — color string + opacity + named width + dash).
    #[schemars(description = "How the annotation looks: color, opacity, line \
        thickness, and dash pattern.")]
    pub style: AgentStyle,

    /// Visibility / sharing scope.
    #[schemars(description = "How widely the annotation is shared — `desk` \
        (default; this desk's panes), `global`, or a single `pane`.")]
    pub scope: AnnotationScope,

    /// Optional caption rendered near the annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Optional short caption shown next to the \
        annotation (e.g. \"resistance\"). Trade-plan levels MUST be labeled \
        with which level they are — \"entry\", \"stop\", \"T1\", \"T2\" — and \
        colored semantically (stop red, entry amber/orange, targets green) so \
        the plan reads off the chart at a glance. Omit for no label.")]
    pub label: Option<String>,
}

/// Per-tool payload for `chart.update_annotation`. Object-rooted.
///
/// `id` references an object the agent learned from the chart read model
/// (a reference, not an insert key); it must resolve to a live object or
/// the command fails with structured `unknown_object`. Geometry edits route
/// through the absolute `SetAnchors` command, not here.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Change an existing annotation's style and/or label. Identify it by the `id` you learned from the chart read model. Only styling and the caption can be changed here; to move or resize an annotation use the geometry command. Answers `{\"node\":\"desk/<id>/chart/<pane>/objects/<id>\",\"seq\":N}`. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct UpdateAnnotationCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane the annotation lives \
            on, as learned from the chart read model. This selects which pane \
            (and thus which symbol's chart) the edit is resolved against."
    )]
    pub pane_id: u32,

    /// The existing object to patch.
    #[schemars(description = "The id of the annotation to change, as learned \
        from the chart read model. Must be a live object.")]
    pub id: ObjectId,

    /// The non-geometric fields to change (style + label only).
    #[schemars(description = "The fields to change: a new `style` and/or a \
        `label` edit. Omit a field to leave it unchanged.")]
    pub patch: AgentAnnotationPatch,
}

/// Per-tool payload for `chart.delete_object`. Object-rooted.
///
/// The agent may delete `User`-owned objects in v1 (full edit power); the safety
/// nets are HLC undo + engine-stamped provenance, not an owner-based write gate.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Remove an existing object, an annotation OR an indicator, by its id, as learned from the chart read model. This is undoable. Answers `{\"node\":\"desk/<id>/chart/<pane>/objects/<id>\",\"seq\":N}`` (`indicators` for an indicator). A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct DeleteObjectCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane the object lives on, as \
            learned from the chart read model. This selects which pane (and \
            thus which annotation set / indicator state) the deletion is \
            resolved against."
    )]
    pub pane_id: u32,

    /// The existing object to remove.
    #[schemars(description = "The id of the object to remove, as learned from \
        the chart read model. Must be a live object.")]
    pub id: ObjectId,
}

/// Per-tool payload for `chart.set_anchors`. Object-rooted.
///
/// The agent's **absolute-geometry** write: it sets the annotation's anchors
/// outright in chart `{time, price}` (the agent surface of the engine's
/// `SetAnchors` command, whose undo inverse is snapshot-based). `id` is a
/// reference that must resolve to a live annotation whose shape matches
/// `anchors.kind` (else `unknown_object` / `AnchorShapeMismatch`); `anchors`
/// carries only [`Anchor`] values (no DTO — already wire-clean).
/// Style / label / scope / extend-flags are untouched — use
/// `chart.update_annotation` for style + label.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Move or reshape an existing annotation by setting its anchor geometry directly, in chart {time, price} coordinates. Identify it by the `id` from the chart read model, and provide `anchors` whose `kind` matches the annotation's shape (horizontal/trendline/rectangle). This is the way to reposition or resize an annotation. Only the geometry changes; style, label, and a trendline's extend flags are left as-is. Undoable. Answers `{\"node\":\"desk/<id>/chart/<pane>/objects/<id>\",\"seq\":N}`. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct SetAnchorsCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane the annotation lives on, \
            as learned from the chart read model. This selects which pane (and \
            thus which symbol's chart) the edit is resolved against."
    )]
    pub pane_id: u32,

    /// The existing annotation to reposition.
    #[schemars(description = "The id of the annotation to move/reshape, as \
        learned from the chart read model. Must be a live annotation whose shape \
        matches `anchors`.")]
    pub id: ObjectId,

    /// The new absolute anchor geometry (variant must match the target's shape).
    #[schemars(description = "The new anchor geometry. Its `kind` MUST match the \
        target annotation's shape: `horizontal` (a price level), `trendline` \
        (two endpoints), or `rectangle` (two opposite corners).")]
    pub anchors: AnnotationAnchors,
}

/// Per-tool payload for `chart.add_indicator` (catalog-bind only). Object-rooted.
///
/// Carries NO `id` and NO `source`: the engine mints the
/// [`ObjectId`](crate::id::ObjectId) at lowering and stamps provenance at the
/// dispatch boundary. `definition` is a catalog *reference* (`name` or
/// `name@version`) — it must resolve to an indicator bundled in this engine
/// build (`GET /read/catalog?kind=indicator` lists each with its param schema); an unknown one is a structured
/// `unknown_indicator` rejection at apply. `params` are
/// validated host-side against the indicator's own param schema at apply
/// — the tool schema cannot encode per-indicator shapes.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Add a built-in catalog indicator (e.g. EMA, Bollinger Bands, RSI) to a chart pane. Identify the indicator by its catalog definition (`name` or `name@version`, e.g. `macd@1`); supply `params` matching that indicator's parameter schema (both are on `read/catalog?kind=indicator`, each row's `id`, `indicator.defaults` and `schema`). The engine assigns the new indicator's id; you do not supply one. Answers `{\"node\":\"desk/<id>/chart/<pane>/indicators/<id>\",\"seq\":N}`: the new id is the last segment of `node`; use it to update or remove the indicator. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct AddIndicatorCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane to add the indicator \
            to, as learned from the chart read model."
    )]
    pub pane_id: u32,

    /// Catalog identity of the indicator: `name` or `name@version`.
    #[schemars(description = "The indicator's catalog definition, `name` or \
        `name@version` (e.g. `macd`, `macd@1`). `name` binds the current version.")]
    pub definition: String,

    /// Indicator parameters (validated host-side against the indicator's own
    /// param schema at apply).
    #[schemars(description = "The indicator's parameters as a JSON object \
        (e.g. {\"period\": 20}). Must satisfy the indicator's parameter \
        schema; a violation is rejected with a structured `invalid_params` \
        error naming the offending field.")]
    // serde_json::Value (no schema `type`) is deliberate: per-indicator param
    // shapes can't be encoded in one static tool schema — the Layer-B ingest
    // gate enforces object-ness and the host validates the shape at apply.
    pub params: serde_json::Value,
}

/// Per-tool payload for `chart.update_indicator`. Object-rooted.
///
/// `id` references a live indicator the agent learned from the chart read
/// model (or minted by a same-turn `chart.add_indicator`). `params` REPLACES
/// the indicator's current parameter object wholesale — send the complete new
/// object, not a partial patch. Validated host-side at apply.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Change an existing indicator's parameters. Identify it by the `id` from the chart read model (or from the `node` of a prior add_indicator answer). `params` REPLACES the current parameter object wholesale: send the complete new object (e.g. {\"period\": 50}), not a partial patch. Answers `{\"node\":\"desk/<id>/chart/<pane>/indicators/<id>\",\"seq\":N}`. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct UpdateIndicatorCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane the indicator lives \
            on, as learned from the chart read model."
    )]
    pub pane_id: u32,

    /// The existing indicator to update.
    #[schemars(description = "The id of the indicator to change, as learned \
        from the chart read model. Must be a live indicator.")]
    pub id: ObjectId,

    /// The complete replacement parameter object.
    #[schemars(description = "The complete new parameter object (replaces the \
        current params; not a partial patch). Must satisfy the indicator's \
        parameter schema.")]
    // Untyped for the same reason as `AddIndicatorCmd::params` (see note there).
    pub params: serde_json::Value,

    /// The window's settings dialog previewing an edit: applied and framed,
    /// no undo step. Off the agent's tool schema (`schemars(skip)`): the
    /// wire takes it from the window and refuses it on an agent's turn
    /// ([`Self::window_fields`]).
    #[serde(default)]
    #[schemars(skip)]
    pub preview: bool,

    /// The params the recorded step returns to, in place of those the chart
    /// shows: the dialog's Ok over its previews, one undo step back to the
    /// params kept at open. Off the agent's tool schema, as `preview`.
    #[serde(default)]
    #[schemars(skip)]
    pub was: Option<serde_json::Value>,

    /// The params the window believes the binding holds: the apply is refused
    /// `changed` when they are not, so another client's edit is never
    /// overwritten by a preview, a Cancel or an Ok. Off the agent's tool schema.
    #[serde(default)]
    #[schemars(skip)]
    pub expect: Option<serde_json::Value>,

    /// The window's `/ws/live` connection (its `hello`'s `client`): a preview's
    /// lease is that connection's, and reverts when it closes. Off the agent's
    /// tool schema.
    #[serde(default)]
    #[schemars(skip)]
    pub client: Option<String>,
}

impl UpdateIndicatorCmd {
    /// The window's own fields this body sets, by name: an agent edit always
    /// records an undo step, so its turn may set none.
    #[must_use]
    pub fn window_fields(&self) -> Vec<&'static str> {
        [
            ("preview", self.preview),
            ("was", self.was.is_some()),
            ("expect", self.expect.is_some()),
            ("client", self.client.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect()
    }
}

/// Per-tool payload for `chart.remove_indicator`. Object-rooted.
///
/// Symmetric with [`DeleteObjectCmd`] (which also resolves indicator ids via
/// the dual-seam peek) — this is the intent-explicit verb; both
/// lower to `ChartCommand::RemoveIndicator` for an indicator target. Undoable
/// (snapshot-based inverse revives the binding).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Remove an existing indicator by its id, as learned from the chart read model. This is undoable. Answers `{\"node\":\"desk/<id>/chart/<pane>/indicators/<id>\",\"seq\":N}`. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct RemoveIndicatorCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane the indicator lives \
            on, as learned from the chart read model."
    )]
    pub pane_id: u32,

    /// The existing indicator to remove.
    #[schemars(description = "The id of the indicator to remove, as learned \
        from the chart read model. Must be a live indicator.")]
    pub id: ObjectId,
}

/// Per-tool payload for `chart.set_symbol` (navigation / view-state class). Object-rooted.
///
/// NOT a chart mutation: it never lowers to a [`ChartCommand`] and never
/// records undo — the App routes it onto the human ticker-switch path
/// (`apply_switch` → the atomic `set_binding`), so the no-stale-reveal /
/// no-viewport-snap invariants hold unmodified.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Switch a chart pane to a different ticker symbol (the timeframe stays as-is). This is navigation, not an edit: it is not undoable. Answers `{\"node\":\"desk/<id>/chart/<pane>/view\",\"seq\":N}` once the pane is rebound; its data may still be loading (a read of that node shows it). A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct SetSymbolCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane to switch, as learned \
            from the chart read model."
    )]
    pub pane_id: u32,

    /// The item to switch to, one `kind:symbol` (checked at the seam).
    #[schemars(
        length(min = 1, max = 160),
        description = "The item to show, `kind:symbol`: e.g. `equity:AAPL`, \
            `index:SPX`, `continuous:@MNQ`, `option:AAPL261218C00300000`, or a \
            spread of 2-4 legs, `spread:buy:1:<OCC>,sell:1:<OCC>`."
    )]
    pub symbol: String,
}

/// Per-tool payload for `chart.set_timeframe` (navigation / view-state class). Object-rooted. Same
/// non-mutation contract as [`SetSymbolCmd`] — rides `apply_switch` with the
/// pane's current symbol.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Switch a chart pane to a different timeframe (the symbol stays as-is). This is navigation, not an edit: it is not undoable. Answers `{\"node\":\"desk/<id>/chart/<pane>/view\",\"seq\":N}` once the pane is rebound; its data may still be loading (a read of that node shows it). A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct SetTimeframeCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane to switch, as learned \
            from the chart read model."
    )]
    pub pane_id: u32,

    #[schemars(schema_with = "crate::agent_dto::timeframe_schema")]
    pub timeframe: taji_types::Timeframe,
}

/// Per-tool payload for `chart.set_visible_range` (navigation / view-state class). Object-rooted.
///
/// The agent surface of the engine's explicit-navigation seam
/// (`ChartEngine::set_visible_time_window` in `taji-chart`): zoom-to-fit the
/// UTC window on the target pane. The seam VALIDATES against the loaded data
/// extent and rejects — never clamps — an out-of-extent window (the
/// rejection carries the available extent), so the model is never told
/// "applied" for a view it did not get.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Zoom/pan a chart pane so the given UTC-seconds time window fills it (zoom-to-fit; the price axis auto-fits to the window's bars). A window inside the loaded data answers `{\"node\":\"desk/<id>/chart/<pane>/view\",\"seq\":N}`; one before it answers 202 `{\"node\":\".../view\"}` while older history loads, and the view is unchanged until a later frame; one the data cannot cover is refused with the loaded extent in `reason`. It is never clamped. This is navigation, not an edit: it is not undoable. A refusal is `{\"error\",\"reason\"}` (400 `bad_ask` carries `violations` to fix and retry)."
)]
pub struct SetVisibleRangeCmd {
    /// The chart pane this command targets — the routing key (see the
    /// module-level "Routing: the `pane_id` field" note).
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the chart pane to navigate, as \
            learned from the chart read model."
    )]
    pub pane_id: u32,

    /// Window start, UTC seconds (inclusive).
    #[schemars(
        range(min = 0),
        description = "The window's start time in UTC seconds (inclusive). \
            Must be at or after the first loaded bar's time."
    )]
    pub from: i64,

    /// Window end, UTC seconds (inclusive). `from == to` is a legal one-bar
    /// window; `from > to` is rejected at the gate.
    #[schemars(
        range(min = 0),
        description = "The window's end time in UTC seconds (inclusive). \
            Must be at or after `from` and at or before the last loaded \
            bar's time. Equal to `from` shows a single bar."
    )]
    pub to: i64,

    /// The window moved by a pan, the one move that reads older history; a
    /// zoom, a frame and the agent's tool are not. Off the agent's tool schema
    /// (`schemars(skip)`).
    #[serde(default)]
    #[schemars(skip)]
    pub pan: bool,
}

// ── Pane-structure tools ───────────────────────

/// One slot assignment inside `chart.set_layout`.
/// Slots are the applied preset's stacks in reading order; omitted
/// fields inherit — an unlisted (or partially-specified) slot keeps its
/// current binding (pre-existing panes) or inherits the active pane's
/// binding (freshly-minted GROW panes).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(description = "One slot assignment: which of the preset's stacks to \
    bind, and what to show there. Omit `symbol`/`timeframe` to keep/inherit; \
    supply `window` to freeze the slot to a historical range.")]
#[serde(deny_unknown_fields)]
pub struct SetLayoutSlot {
    /// The preset's stack, 0-based in reading order.
    #[schemars(
        range(max = 15.0),
        description = "The preset's stack, 0-based in reading order \
            (e.g. quad_grid slots are 0..3: top-left, top-right, bottom-left, \
            bottom-right)."
    )]
    pub slot: u32,

    /// Symbol for this slot; omitted = keep/inherit.
    #[serde(default)]
    #[schemars(
        length(min = 1, max = 160),
        description = "The item for this slot, `kind:symbol`: e.g. `equity:AAPL`, \
            `index:SPX` or `continuous:@MNQ`. Omit to keep the \
            slot's current symbol (or inherit the active pane's for a \
            newly-created slot)."
    )]
    pub symbol: Option<String>,

    /// Timeframe for this slot; omitted = keep/inherit.
    #[serde(default)]
    #[schemars(description = "The timeframe for this slot, as `set_timeframe` \
        takes it (`5m`, `3h`, `D`). Omit to keep/inherit.")]
    #[schemars(schema_with = "crate::agent_dto::timeframe_schema")]
    pub timeframe: Option<taji_types::Timeframe>,

    /// Optional frozen historical window for this slot (evidence pane).
    #[serde(default)]
    #[schemars(description = "Optional frozen historical window — makes this \
        slot a static evidence exhibit of [start_utc, end_utc]. Omit for an \
        ordinary live pane.")]
    pub window: Option<AgentWindow>,

    /// What the slot shows; omitted = an existing pane keeps its kind, a new one is a chart.
    #[serde(default)]
    pub kind: Option<crate::agent_dto::AgentPaneKind>,
}

/// Per-tool payload for `chart.set_layout` (AUTO
/// tier, restore-gated). Object-rooted.
///
/// **Grow-or-rebind only**: a preset whose pane count is below the session's
/// current count would close panes and is rejected with the typed
/// `would_close_user_panes` runtime code — the agent never closes user
/// panes (its own panes close via `chart.remove_pane`). NOT undoable.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Split or reshape the Desk's layout, its charts and other \
    panes, to a named preset and bind its slots — e.g. a 2×2 of historical evidence panes around a \
    live chart. On a Desk with no panes, this creates the first \
    projection. GROW-OR-REBIND ONLY: a preset smaller than the current pane \
    count is rejected (`would_close_user_panes`) — this tool never closes \
    panes. Slots are the preset's stacks in reading order, 0-based, and the \
    layout's panes fill them in that order; unlisted slots keep/inherit their \
    binding; a slot with `window` becomes a frozen historical exhibit. \
    Answers `{\"node\",\"pane_ids\":[…],\"short\":[]}`, the layout's pane ids in slot \
    order (use them to target follow-up tools); the panes fill behind \
    skeletons, so a read of `desk/<id>/chart` shows the loaded state. A \
    refusal is `{\"error\",\"reason\"}`: 400 `bad_ask` with `violations` \
    for a body the schema refuses, 404 `unknown_pane`, 409 `no_room`, or \
    409 `declined`, its `reason` led by `range_unavailable` and the available \
    data extent for a bad window, or by `would_close_user_panes`. Comparison / \
    side-by-side asks (\"next to\", \"beside\", \"compare\") belong here — a \
    fitting preset (e.g. `two_col`) gives every pane an even share of the \
    canvas."
)]
pub struct SetLayoutCmd {
    /// The named preset to apply.
    pub preset: AgentLayoutPreset,

    /// Per-slot bindings (the preset's stacks in reading order).
    #[serde(default)]
    #[schemars(description = "Slot assignments. Each entry names a \
        slot and what to show there. Unlisted slots keep (existing panes) or \
        inherit (new panes) their binding.")]
    pub panes: Vec<SetLayoutSlot>,

    /// Slot to focus after the reshape; omitted = focus is left alone.
    #[serde(default)]
    #[schemars(
        range(max = 15.0),
        description = "Optional slot to focus after the reshape. \
            Omit to leave focus where it is."
    )]
    pub active_slot: Option<u32>,
}

/// Per-tool payload for `chart.add_pane` (AUTO tier,
/// restore-gated). Object-rooted.
///
/// Name the anchor: the focused pane, its default, races user clicks
/// mid-turn.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Add one pane to the layout against an anchor pane (name it: \
    the default is the focused pane, which the user may move mid-turn): \
    `left`, `right`, `above` or `below` halves the anchor's stack, the new \
    pane on that side, and `tab` adds it to the anchor's stack as its active \
    tab; `position` defaults to `right`. A split that leaves a half under its \
    panes' least size in the canvas's 24 lines (a chart 6x6 columns by rows) \
    is refused (`no_room`); with no anchor named, a pane \
    with no room beside the focused one lands in the largest stack with \
    room. In an empty layout the pane fills the canvas. Supply \
    `window` to freeze the new pane to a historical range (evidence \
    exhibit). \
    Answers `{\"node\",\"pane_ids\":[<new id>],\"short\":[…]}`: the pane EXISTS, though its \
    data may not have loaded (it fills behind a skeleton); `short` is each \
    part of a `taji.view` with no data to load, its `node_id`, its `status` \
    (`missing_data`, no linked provider serves it; `not_built`, nobody holds \
    its product or column) and why, `detail`. A refusal is \
    `{\"error\",\"reason\"}`: 400 `bad_ask` with `violations` for a body \
    the schema refuses, 404 `unknown_pane`, 409 `no_room`, or 409 \
    `declined`, its `reason` led by `range_unavailable` and the available \
    extent for a bad `window`. For a side-by-side COMPARISON, \
    `chart.set_layout` with a fitting preset gives every pane an even \
    share. Reserve this tool for purely additive intent \
    (\"also open X\"). `kind` defaults to `chart`, on `symbol` (an item, \
    `kind:text`) and `timeframe` where given, else the focused chart's (a \
    `window` needs both); any other kind takes neither."
)]
pub struct AddPaneCmd {
    /// The pane the new one is placed against; omitted = the focused pane.
    #[serde(default)]
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the EXISTING pane the new pane is \
            placed against, as the layout read gives it. Omit for the \
            focused pane."
    )]
    pub anchor_pane_id: Option<u32>,

    /// Placement against the anchor; omitted = `right`.
    #[serde(default)]
    pub position: Option<AgentPanePosition>,

    /// What the new pane shows; omitted = `chart`.
    #[serde(default)]
    pub kind: Option<crate::agent_dto::AgentPaneKind>,

    /// The new chart pane's item, `kind:text`; omitted, the focused chart's.
    #[serde(default)]
    #[schemars(
        length(min = 1, max = 160),
        description = "A chart pane's item, `kind:text`: e.g. `equity:AAPL`, \
            `index:SPX`, `continuous:@MNQ`, `option:AAPL261218C00300000`, or a \
            spread of 2-4 legs, `spread:buy:1:<OCC>,sell:1:<OCC>`; omitted, the \
            focused chart's (with none, the desk's last)."
    )]
    pub symbol: Option<String>,

    /// The new chart pane's timeframe; omitted, the focused chart's.
    #[serde(default)]
    #[schemars(description = "A chart pane's timeframe, as `set_timeframe` \
        takes it (`5m`, `3h`, `D`); omitted, the focused chart's (with none, the desk's last).")]
    #[schemars(schema_with = "crate::agent_dto::timeframe_schema")]
    pub timeframe: Option<taji_types::Timeframe>,

    /// Optional frozen historical window (evidence pane).
    #[serde(default)]
    #[schemars(description = "Optional frozen historical window — makes the \
        new pane a static evidence exhibit of [start_utc, end_utc]. Omit for \
        an ordinary live pane.")]
    pub window: Option<AgentWindow>,

    /// The pane's props, whole; `null` a pane not yet configured.
    #[serde(default)]
    #[schemars(description = "The pane's props, held to its kind's `props` \
        schema as `GET /read/plugins` lists it (400 `bad_props`); a kind with \
        none takes none (400 `no_props`). Omit for a pane not yet configured.")]
    pub props: serde_json::Value,

    /// An answer: in no layout until kept.
    #[serde(default)]
    #[schemars(description = "Open the pane as an answer: placed in no layout, \
        it floats over the desk, the one focused last shown, recallable from \
        the strip until `layout/keep` docks it; ended a day after it was last \
        focused, the least recently focused first past eight. Never a `chart`; \
        `anchor_pane_id` and `position` are unused. Answers its id in `pane_ids`.")]
    pub provisional: bool,

    /// A provisional pane's layers on one chart.
    #[serde(default)]
    pub lease: Option<crate::agent_dto::Lease>,
}

/// Per-tool payload for `chart.remove_pane` (AUTO
/// tier, restore-gated). Object-rooted.
///
/// AGENT-CREATED panes only (provenance-gated — a user pane is never closed
/// by agent machinery) and never the currently-active pane (closing the pane
/// the user is looking at mid-turn is a focus theft).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Remove a pane THIS AGENT created earlier (e.g. an evidence pane that no longer earns its space). Panes the user created, and the currently-active pane, are refused. Answers `{\"node\",\"pane_ids\":[],\"short\":[]}`. A refusal is `{\"error\",\"reason\"}`: 400 `bad_ask` with `violations`, 404 `unknown_pane`, 409 `no_room` or `declined`."
)]
pub struct RemovePaneCmd {
    /// The agent-created pane to remove.
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the pane to remove, as learned from \
            the chart read model. Must be a pane this agent created, and not \
            the currently-active pane."
    )]
    pub pane_id: u32,
}

/// Per-tool payload for `chart.focus_pane` (the
/// walkthrough camera verb). Object-rooted.
///
/// View-state class (journaled-not-undoable — the nav class): no
/// undo entry.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(
    description = "Move focus (the active-pane highlight + scroll) to a pane: the narration camera, focus each pane as you describe it. This is view state, not an edit: not undoable. Answers `{\"node\",\"pane_ids\":[],\"short\":[]}`. A refusal is `{\"error\",\"reason\"}`: 400 `bad_ask` with `violations`, 404 `unknown_pane`, 409 `no_room` or `declined`."
)]
pub struct FocusPaneCmd {
    /// The pane to focus.
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the pane to focus, as learned from \
            the chart read model."
    )]
    pub pane_id: u32,
}

/// Per-tool payload for `chart.set_kind`. Object-rooted.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(description = "Change what one pane shows, in place: same id, same \
    place. To `chart` it takes `symbol` (an item, `kind:text`) and `timeframe`, \
    else the focused chart's; off `chart` its indicators and drawings go. The layout's last \
    chart pane cannot change kind.")]
pub struct SetKindCmd {
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the pane, as the layout read gives it."
    )]
    pub pane_id: u32,

    pub kind: crate::agent_dto::AgentPaneKind,

    /// To `chart` only: the item, `kind:text`.
    #[serde(default)]
    #[schemars(
        length(min = 1, max = 160),
        description = "To `chart` only: the item, `kind:text`, as `equity:AAPL`. \
            Omit to take the focused chart's."
    )]
    pub symbol: Option<String>,

    #[serde(default)]
    #[schemars(description = "To `chart` only: the timeframe, as \
        `set_timeframe` takes it (`5m`, `3h`, `D`). Omit to take the focused chart's.")]
    #[schemars(schema_with = "crate::agent_dto::timeframe_schema")]
    pub timeframe: Option<taji_types::Timeframe>,
}

/// Per-tool payload for `chart.move_pane`. Object-rooted.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(description = "Move one pane, the popup included, to a place \
    against an anchor pane, as `add_pane` places a new one: it leaves its \
    stack (a stack left empty is removed and its sibling takes the space), \
    then lands. Onto its own stack as `tab`, or beside itself as its stack's \
    only tab, nothing changes. `no_room` when the anchor's stack cannot \
    split; nothing changes on a refusal.")]
pub struct MovePaneCmd {
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the pane to move, as the layout read gives it."
    )]
    pub pane_id: u32,

    /// The pane it lands against; omitted = the focused pane.
    #[serde(default)]
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The numeric id of the pane it lands against, as the \
            layout read gives it, of `layout`'s stacks when given. Omit for \
            the focused pane, or with `layout` for that layout's default place."
    )]
    pub anchor_pane_id: Option<u32>,

    pub position: AgentPanePosition,

    /// The layout it lands in; omitted = the one holding it.
    #[serde(default)]
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The id of the Desk's layout it lands in, as \
            `desk/<id>/layouts` lists it; the pane may be in any of the \
            Desk's layouts, and that layout becomes the active one. Omit to \
            move it within its own layout. With no `anchor_pane_id` it lands \
            where `add_pane` places a pane given none."
    )]
    pub layout: Option<u32>,
}

/// Per-tool payload for `chart.resize`. Object-rooted.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(description = "Move one split's boundary to a line of the \
    canvas's 24, clamped so every stack keeps its panes' least size; no \
    other boundary moves. Never refused for the line it names: with no line \
    that holds both sides, it stays.")]
pub struct ResizeCmd {
    #[schemars(
        range(max = 4_294_967_295.0),
        description = "The split's id, as the layout read gives it."
    )]
    pub split: u32,

    #[schemars(
        range(max = 24),
        description = "The canvas line, 0 to 24, along the split's direction: \
            from the left for a `row` split, from the top for a `col` one."
    )]
    pub at: u8,
}

/// Per-tool payload for `chart.popup`. Object-rooted.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(description = "Open a pane of `kind` as the popup, the one pane \
    outside the layout's stacks: the popup already of that kind is answered; \
    else a pane of that kind already in the stacks is focused and answered; \
    else a new pane of it becomes the popup. While a pane of another kind is \
    the popup it is refused (`popup_open`): close that one first with \
    `close_pane`. It never closes a pane. `pane_ids` is the pane answered, `short` as \
    `add_pane` answers it.")]
pub struct PopupCmd {
    pub kind: crate::agent_dto::AgentPaneKind,

    /// A new chart popup's item, `kind:text`.
    #[serde(default)]
    #[schemars(
        length(min = 1, max = 160),
        description = "To `chart` only: a new popup's item, `kind:text`, as \
            `equity:AAPL`. Omit to take the focused chart's."
    )]
    pub symbol: Option<String>,

    #[serde(default)]
    #[schemars(description = "To `chart` only: a new popup's timeframe, as \
        `set_timeframe` takes it (`5m`, `3h`, `D`). Omit to take the focused chart's.")]
    #[schemars(schema_with = "crate::agent_dto::timeframe_schema")]
    pub timeframe: Option<taji_types::Timeframe>,

    /// Where the layout's popup draws; kept for the layout.
    #[serde(default)]
    #[schemars(description = "The layout's popup rectangle, kept for this \
        layout across popups and launches and read back as the layout's \
        `popup_rect`. Omit to leave it.")]
    pub rect: Option<crate::agent_dto::PopupRect>,
}

/// The engine's internal post-routing decode type. The three
/// per-tool structs map into this AFTER the routing layer has matched the tool
/// name; this enum is NEVER an agent-facing schema (it would emit a root
/// `oneOf`, which the Messages API rejects). It exists so the dispatcher
/// can carry one value through the apply path.
///
/// `#[non_exhaustive]` per the crate convention for cross-boundary enums, which
/// evolve additively — new commands land as new variants without breaking older
/// `match` sites.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum AgentCommand {
    /// Add a new annotation (engine mints id + stamps provenance on apply).
    AddAnnotation(AddAnnotationCmd),
    /// Patch an existing annotation's style / label.
    UpdateAnnotation(UpdateAnnotationCmd),
    /// Delete an existing object by referenced id.
    DeleteObject(DeleteObjectCmd),
    /// Set an existing annotation's absolute anchor geometry (move/reshape).
    SetAnchors(SetAnchorsCmd),
    /// Add a catalog indicator by definition (engine mints id + stamps provenance).
    AddIndicator(AddIndicatorCmd),
    /// Replace an existing indicator's parameters wholesale.
    UpdateIndicator(UpdateIndicatorCmd),
    /// Remove an existing indicator by referenced id.
    RemoveIndicator(RemoveIndicatorCmd),
    /// Navigation: switch a pane's symbol (view state — never lowers).
    SetSymbol(SetSymbolCmd),
    /// Navigation: switch a pane's timeframe (view state).
    SetTimeframe(SetTimeframeCmd),
    /// Navigation: zoom-to-fit a UTC window on a pane (view state).
    SetVisibleRange(SetVisibleRangeCmd),
    /// Pane structure: reshape the layout to a preset + bind slots
    /// (never lowers; the App pane path applies).
    SetLayout(SetLayoutCmd),
    /// Pane structure: add one pane at an explicit anchor.
    AddPane(AddPaneCmd),
    /// Pane structure: remove an agent-created pane.
    RemovePane(RemovePaneCmd),
    /// View state: focus a pane — the walkthrough camera verb.
    FocusPane(FocusPaneCmd),
    /// Pane structure: change what one pane shows.
    SetKind(SetKindCmd),
    /// Pane structure: move one pane to a place against an anchor.
    MovePane(MovePaneCmd),
    /// Pane structure: move one split's boundary.
    Resize(ResizeCmd),
    /// Pane structure: open or answer the popup.
    Popup(PopupCmd),
}

impl AgentCommand {
    /// The target pane id — the routing key (see the module-level "Routing: the
    /// `pane_id` field" note). The dispatcher resolves it to the
    /// concrete pane within the target Desk.
    ///
    /// `None` for `chart.set_layout`, `chart.resize` and `chart.popup` (they
    /// target the layout, not one pane; the App pane path routes them before
    /// the object dispatcher, which structurally rejects a pane-less
    /// command). `chart.add_pane` reports its ANCHOR, when named.
    ///
    /// Exhaustive (no `_` arm): `AgentCommand` is `#[non_exhaustive]` only for
    /// *downstream* crates — within this crate a new variant must force a
    /// decision here at compile time.
    #[must_use]
    pub fn pane_id(&self) -> Option<u32> {
        match self {
            AgentCommand::AddAnnotation(c) => Some(c.pane_id),
            AgentCommand::UpdateAnnotation(c) => Some(c.pane_id),
            AgentCommand::DeleteObject(c) => Some(c.pane_id),
            AgentCommand::SetAnchors(c) => Some(c.pane_id),
            AgentCommand::AddIndicator(c) => Some(c.pane_id),
            AgentCommand::UpdateIndicator(c) => Some(c.pane_id),
            AgentCommand::RemoveIndicator(c) => Some(c.pane_id),
            AgentCommand::SetSymbol(c) => Some(c.pane_id),
            AgentCommand::SetTimeframe(c) => Some(c.pane_id),
            AgentCommand::SetVisibleRange(c) => Some(c.pane_id),
            AgentCommand::SetLayout(_) => None,
            AgentCommand::AddPane(c) => c.anchor_pane_id,
            AgentCommand::RemovePane(c) => Some(c.pane_id),
            AgentCommand::FocusPane(c) => Some(c.pane_id),
            AgentCommand::SetKind(c) => Some(c.pane_id),
            AgentCommand::MovePane(c) => Some(c.pane_id),
            AgentCommand::Resize(_) | AgentCommand::Popup(_) => None,
        }
    }

    /// Lower a validated agent command into the engine-internal
    /// [`ChartCommand`] the apply path consumes.
    ///
    /// This is the seam where the thin agent DTOs become the internal types:
    /// [`AddAnnotationCmd`]'s [`AgentStyle`] → [`AnnotationStyle`] and
    /// [`UpdateAnnotationCmd`]'s [`AgentAnnotationPatch`] → [`AnnotationPatch`].
    /// Those conversions are the one fallible step — the color STRING can fail
    /// to parse — so this returns a [`DtoConversionError`] (which carries a
    /// structured [`SchemaViolation`](crate::agent_error::SchemaViolation)) that
    /// the dispatcher folds straight into an
    /// [`IngestRejection`](crate::agent_error::IngestRejection); the model's
    /// signal is never a bare prose string. In the normal flow the ingest gate
    /// has *already* validated the color, so this `?` is defense-in-depth (one
    /// parser, used at both points — `color_violation_at` and this `TryFrom`).
    ///
    /// `source` is the engine-stamped provenance (the owner the caller's token
    /// makes it, never client-supplied). It is embedded into
    /// the new [`Annotation`] for `add`; for `update`/`delete` the internal
    /// command carries no source (the same `source` is recorded on the undo
    /// entry by the dispatcher), so the argument is unused in those arms.
    ///
    /// Routing (`pane_id` → seam) is the dispatcher's job, NOT this mapping's —
    /// `Delete` lowers to the seam-agnostic [`ChartCommand::Delete`], which the
    /// dispatcher applies to whichever object state (annotation set vs indicator
    /// state) the resolved pane selects.
    ///
    /// [`AnnotationStyle`]: crate::annotation::AnnotationStyle
    /// [`AnnotationPatch`]: crate::annotation::AnnotationPatch
    /// [`Annotation`]: crate::annotation::Annotation
    ///
    /// # Errors
    /// [`DtoConversionError`] when a style's color string fails to parse.
    pub fn into_chart_command(
        self,
        source: ChartObjectSource,
    ) -> Result<ChartCommand, DtoConversionError> {
        match self {
            AgentCommand::AddAnnotation(cmd) => {
                let style = AnnotationStyle::try_from(cmd.style)?;
                let annotation =
                    Annotation::from_primitive(cmd.primitive, cmd.label, style, cmd.scope, source);
                Ok(ChartCommand::AddAnnotation { annotation })
            }
            AgentCommand::UpdateAnnotation(cmd) => {
                let patch = AnnotationPatch::try_from(cmd.patch)?;
                Ok(ChartCommand::UpdateAnnotation { id: cmd.id, patch })
            }
            AgentCommand::DeleteObject(cmd) => Ok(ChartCommand::Delete { id: cmd.id }),
            AgentCommand::SetAnchors(cmd) => Ok(ChartCommand::SetAnchors {
                id: cmd.id,
                anchors: cmd.anchors,
            }),
            AgentCommand::AddIndicator(cmd) => {
                // Engine mints the id at lowering — the dispatcher
                // lifts it from the internal command for the wire's answer,
                // exactly like `Annotation::from_primitive` for adds.
                Ok(ChartCommand::AddIndicator {
                    id: ObjectId::new(),
                    definition: cmd.definition,
                    params: cmd.params,
                    source,
                })
            }
            AgentCommand::UpdateIndicator(cmd) => Ok(ChartCommand::UpdateIndicator {
                id: cmd.id,
                new_params: Some(cmd.params),
            }),
            AgentCommand::RemoveIndicator(cmd) => Ok(ChartCommand::RemoveIndicator { id: cmd.id }),
            // Navigation commands are VIEW STATE: they never
            // lower to a `ChartCommand` (the model-mutation channel) and never
            // record undo. The App dispatches them on the view-state path
            // (`apply_switch` / the explicit-navigation seam); reaching this
            // lowering is a routing bug — answered structurally, never a panic.
            AgentCommand::SetSymbol(_)
            | AgentCommand::SetTimeframe(_)
            | AgentCommand::SetVisibleRange(_) => {
                let kind = self.command_kind();
                Err(DtoConversionError(
                    crate::agent_error::SchemaViolation::new(
                        crate::agent_error::ViolationCode::UnsupportedCommand,
                        "",
                        format!(
                            "`{kind}` is a navigation command — it has no chart-mutation \
                             lowering"
                        ),
                    ),
                ))
            }
            // The pane-structure tools are LAYOUT
            // state, not chart-object mutations: they never lower to a
            // ChartCommand and never record undo — the App's pane path
            // (`plan_agent_pane` / `dispatch_agent_pane`) applies them on
            // the `Desks` verbs; pane provenance gates removal. Same structural-error posture as
            // nav for a routing bug.
            AgentCommand::SetLayout(_)
            | AgentCommand::AddPane(_)
            | AgentCommand::RemovePane(_)
            | AgentCommand::FocusPane(_)
            | AgentCommand::SetKind(_)
            | AgentCommand::MovePane(_)
            | AgentCommand::Resize(_)
            | AgentCommand::Popup(_) => {
                let kind = self.command_kind();
                Err(DtoConversionError(
                    crate::agent_error::SchemaViolation::new(
                        crate::agent_error::ViolationCode::UnsupportedCommand,
                        "",
                        format!(
                            "`{kind}` is a pane-structure command — it has no chart-mutation \
                             lowering"
                        ),
                    ),
                ))
            }
        }
    }

    /// The agent tool name this command came from (`chart.add_annotation`, …) —
    /// the stable [`IngestRejection`](crate::agent_error::IngestRejection)
    /// `command_kind` tag. The decoded `AgentCommand` has dropped the
    /// originating `tool_use.name` string the gate routed on, so the dispatcher
    /// recovers it here to attribute its own (routing / apply) rejections.
    ///
    /// Exhaustive (no `_` arm) — a new variant must force a tool-name decision.
    #[must_use]
    pub fn command_kind(&self) -> &'static str {
        match self {
            AgentCommand::AddAnnotation(_) => TOOL_ADD_ANNOTATION,
            AgentCommand::UpdateAnnotation(_) => TOOL_UPDATE_ANNOTATION,
            AgentCommand::DeleteObject(_) => TOOL_DELETE_OBJECT,
            AgentCommand::SetAnchors(_) => TOOL_SET_ANCHORS,
            AgentCommand::AddIndicator(_) => TOOL_ADD_INDICATOR,
            AgentCommand::UpdateIndicator(_) => TOOL_UPDATE_INDICATOR,
            AgentCommand::RemoveIndicator(_) => TOOL_REMOVE_INDICATOR,
            AgentCommand::SetSymbol(_) => TOOL_SET_SYMBOL,
            AgentCommand::SetTimeframe(_) => TOOL_SET_TIMEFRAME,
            AgentCommand::SetVisibleRange(_) => TOOL_SET_VISIBLE_RANGE,
            AgentCommand::SetLayout(_) => TOOL_SET_LAYOUT,
            AgentCommand::AddPane(_) => TOOL_ADD_PANE,
            AgentCommand::RemovePane(_) => TOOL_REMOVE_PANE,
            AgentCommand::FocusPane(_) => TOOL_FOCUS_PANE,
            AgentCommand::SetKind(_) => TOOL_SET_KIND,
            AgentCommand::MovePane(_) => TOOL_MOVE_PANE,
            AgentCommand::Resize(_) => TOOL_RESIZE,
            AgentCommand::Popup(_) => TOOL_POPUP,
        }
    }

    /// The existing-object id this command references, or `None` for `add`
    /// (which mints a fresh id). The dispatcher peeks this against the
    /// resolved annotation set BEFORE applying, so a stale / hallucinated id is
    /// a clean `unknown_object` rejection — not a no-op undo entry that the
    /// `taji` apply core would otherwise record-then-fail (the core records the
    /// undo entry before `apply`, which would pollute the stack).
    #[must_use]
    pub fn target_object_id(&self) -> Option<ObjectId> {
        match self {
            AgentCommand::UpdateAnnotation(c) => Some(c.id),
            AgentCommand::DeleteObject(c) => Some(c.id),
            AgentCommand::SetAnchors(c) => Some(c.id),
            AgentCommand::UpdateIndicator(c) => Some(c.id),
            AgentCommand::RemoveIndicator(c) => Some(c.id),
            // Adds mint; navigation commands reference no object at all; the
            // Pane-structure tools reference PANES, never objects.
            AgentCommand::AddAnnotation(_)
            | AgentCommand::AddIndicator(_)
            | AgentCommand::SetSymbol(_)
            | AgentCommand::SetTimeframe(_)
            | AgentCommand::SetVisibleRange(_)
            | AgentCommand::SetLayout(_)
            | AgentCommand::AddPane(_)
            | AgentCommand::RemovePane(_)
            | AgentCommand::FocusPane(_)
            | AgentCommand::SetKind(_)
            | AgentCommand::MovePane(_)
            | AgentCommand::Resize(_)
            | AgentCommand::Popup(_) => None,
        }
    }
}

impl From<AddAnnotationCmd> for AgentCommand {
    fn from(c: AddAnnotationCmd) -> Self {
        AgentCommand::AddAnnotation(c)
    }
}
impl From<UpdateAnnotationCmd> for AgentCommand {
    fn from(c: UpdateAnnotationCmd) -> Self {
        AgentCommand::UpdateAnnotation(c)
    }
}
impl From<DeleteObjectCmd> for AgentCommand {
    fn from(c: DeleteObjectCmd) -> Self {
        AgentCommand::DeleteObject(c)
    }
}
impl From<SetAnchorsCmd> for AgentCommand {
    fn from(c: SetAnchorsCmd) -> Self {
        AgentCommand::SetAnchors(c)
    }
}
impl From<AddIndicatorCmd> for AgentCommand {
    fn from(c: AddIndicatorCmd) -> Self {
        AgentCommand::AddIndicator(c)
    }
}
impl From<UpdateIndicatorCmd> for AgentCommand {
    fn from(c: UpdateIndicatorCmd) -> Self {
        AgentCommand::UpdateIndicator(c)
    }
}
impl From<RemoveIndicatorCmd> for AgentCommand {
    fn from(c: RemoveIndicatorCmd) -> Self {
        AgentCommand::RemoveIndicator(c)
    }
}
impl From<SetSymbolCmd> for AgentCommand {
    fn from(c: SetSymbolCmd) -> Self {
        AgentCommand::SetSymbol(c)
    }
}
impl From<SetTimeframeCmd> for AgentCommand {
    fn from(c: SetTimeframeCmd) -> Self {
        AgentCommand::SetTimeframe(c)
    }
}
impl From<SetVisibleRangeCmd> for AgentCommand {
    fn from(c: SetVisibleRangeCmd) -> Self {
        AgentCommand::SetVisibleRange(c)
    }
}
impl From<SetLayoutCmd> for AgentCommand {
    fn from(c: SetLayoutCmd) -> Self {
        AgentCommand::SetLayout(c)
    }
}
impl From<AddPaneCmd> for AgentCommand {
    fn from(c: AddPaneCmd) -> Self {
        AgentCommand::AddPane(c)
    }
}
impl From<RemovePaneCmd> for AgentCommand {
    fn from(c: RemovePaneCmd) -> Self {
        AgentCommand::RemovePane(c)
    }
}
impl From<FocusPaneCmd> for AgentCommand {
    fn from(c: FocusPaneCmd) -> Self {
        AgentCommand::FocusPane(c)
    }
}
impl From<SetKindCmd> for AgentCommand {
    fn from(c: SetKindCmd) -> Self {
        AgentCommand::SetKind(c)
    }
}
impl From<MovePaneCmd> for AgentCommand {
    fn from(c: MovePaneCmd) -> Self {
        AgentCommand::MovePane(c)
    }
}
impl From<ResizeCmd> for AgentCommand {
    fn from(c: ResizeCmd) -> Self {
        AgentCommand::Resize(c)
    }
}
impl From<PopupCmd> for AgentCommand {
    fn from(c: PopupCmd) -> Self {
        AgentCommand::Popup(c)
    }
}

/// The per-tool agent-facing JSON Schemas. Each entry
/// is `(tool_name, schema)`; each `schema` root is `{"type":"object"}` and is
/// registrable verbatim as an Anthropic tool `input_schema`. The route
/// catalog (`GET /read/routes`) serves each as its chart verb's `schema`.
///
/// The ingest gate selects the right schema by routing on the tool name
/// before validating + decoding the raw `tool_use` payload.
#[must_use]
pub fn agent_tool_schemas() -> [(&'static str, Schema); 18] {
    [
        (TOOL_ADD_ANNOTATION, schemars::schema_for!(AddAnnotationCmd)),
        (
            TOOL_UPDATE_ANNOTATION,
            schemars::schema_for!(UpdateAnnotationCmd),
        ),
        (TOOL_DELETE_OBJECT, schemars::schema_for!(DeleteObjectCmd)),
        (TOOL_SET_ANCHORS, schemars::schema_for!(SetAnchorsCmd)),
        (TOOL_ADD_INDICATOR, schemars::schema_for!(AddIndicatorCmd)),
        (
            TOOL_UPDATE_INDICATOR,
            schemars::schema_for!(UpdateIndicatorCmd),
        ),
        (
            TOOL_REMOVE_INDICATOR,
            schemars::schema_for!(RemoveIndicatorCmd),
        ),
        (TOOL_SET_SYMBOL, schemars::schema_for!(SetSymbolCmd)),
        (TOOL_SET_TIMEFRAME, schemars::schema_for!(SetTimeframeCmd)),
        (
            TOOL_SET_VISIBLE_RANGE,
            schemars::schema_for!(SetVisibleRangeCmd),
        ),
        (TOOL_SET_LAYOUT, schemars::schema_for!(SetLayoutCmd)),
        (TOOL_ADD_PANE, schemars::schema_for!(AddPaneCmd)),
        (TOOL_REMOVE_PANE, schemars::schema_for!(RemovePaneCmd)),
        (TOOL_FOCUS_PANE, schemars::schema_for!(FocusPaneCmd)),
        (TOOL_SET_KIND, schemars::schema_for!(SetKindCmd)),
        (TOOL_MOVE_PANE, schemars::schema_for!(MovePaneCmd)),
        (TOOL_RESIZE, schemars::schema_for!(ResizeCmd)),
        (TOOL_POPUP, schemars::schema_for!(PopupCmd)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dto::AgentLineWidth;
    use crate::agent_error::ViolationCode;
    use crate::annotation::LineStyle;
    use crate::annotation::{Anchor, HorizontalV1};
    use crate::source::{DeskId, ObjectOwner};
    use serde_json::json;

    /// An engine-stamped `Agent` provenance source for the mapping tests (the
    /// agent write path stamps `Agent`, never `User`).
    fn test_source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::Agent,
            desk_id: DeskId(taji_types::ids::mint("desk")),
            model: None,
            turn_id: None,
        }
    }

    /// A reusable valid agent style (`#3b82f6` blue, medium dashed).
    fn agent_style() -> AgentStyle {
        AgentStyle {
            color: "#3b82f6".to_string(),
            opacity: 0.8,
            width: AgentLineWidth::Medium,
            line_style: LineStyle::Dashed,
            text: None,
        }
    }

    /// A horizontal `add` command targeting `pane_id` at `price`.
    fn add_at(pane_id: u32, price: f64, label: Option<&str>) -> AgentCommand {
        AgentCommand::AddAnnotation(AddAnnotationCmd {
            pane_id,
            primitive: AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price },
            }),
            style: agent_style(),
            scope: AnnotationScope::Global,
            label: label.map(str::to_owned),
        })
    }

    /// The load-bearing re-harden assertion: each per-tool schema root is
    /// `{"type":"object"}` with NO top-level `oneOf` (the un-registerable shape
    /// the Messages API rejects with HTTP 400).
    #[test]
    fn each_tool_schema_root_is_object_not_oneof() {
        for (name, schema) in agent_tool_schemas() {
            let ty = schema
                .get("type")
                .unwrap_or_else(|| panic!("{name} schema must have a root `type`"));
            assert_eq!(ty, "object", "{name} root type must be `object`, got {ty}");
            assert!(
                schema.get("oneOf").is_none(),
                "{name} root must NOT carry `oneOf` (un-registerable as a tool): {schema:?}"
            );
            assert!(
                schema.get("anyOf").is_none(),
                "{name} root must NOT carry `anyOf`: {schema:?}"
            );
            assert!(
                schema.get("allOf").is_none(),
                "{name} root must NOT carry `allOf`: {schema:?}"
            );
        }
    }

    #[test]
    fn every_tool_has_a_stable_name() {
        let names: Vec<&str> = agent_tool_schemas().iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            vec![
                "chart.add_annotation",
                "chart.update_annotation",
                "chart.delete_object",
                "chart.set_anchors",
                "chart.add_indicator",
                "chart.update_indicator",
                "chart.remove_indicator",
                "chart.set_symbol",
                "chart.set_timeframe",
                "chart.set_visible_range",
                "chart.set_layout",
                "chart.add_pane",
                "chart.remove_pane",
                "chart.focus_pane",
                "chart.set_kind",
                "chart.move_pane",
                "chart.resize",
                "chart.popup"
            ]
        );
    }

    #[test]
    fn add_annotation_deserializes_with_agent_style_color_string() {
        // A valid `add_annotation` payload — NO id, NO source (engine stamps
        // those). `style.color` is a hex STRING (the DTO), the primitive
        // tag is snake_case, the scope is reused verbatim.
        let value = json!({
            "pane_id": 7,
            "primitive": {
                "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": 123.45 } }
            },
            "style": {
                "color": "#3b82f6",
                "opacity": 0.8,
                "width": "medium",
                "line_style": "dashed"
            },
            "scope": { "kind": "desk" },
            "label": "support"
        });
        let cmd: AddAnnotationCmd =
            serde_json::from_value(value).expect("valid add_annotation deserializes");
        assert_eq!(cmd.pane_id, 7);
        assert_eq!(cmd.label.as_deref(), Some("support"));
        assert_eq!(cmd.scope, AnnotationScope::Desk);
        assert_eq!(cmd.style.color, "#3b82f6");
        assert_eq!(cmd.style.width, AgentLineWidth::Medium);
        assert_eq!(cmd.style.line_style, LineStyle::Dashed);
        // It maps into the internal command type.
        let _internal: AgentCommand = cmd.into();
    }

    #[test]
    fn add_annotation_label_is_optional() {
        let value = json!({
            "pane_id": 0,
            "primitive": {
                "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": 10.0 } }
            },
            "style": {
                "color": "red",
                "opacity": 1.0,
                "width": "thin",
                "line_style": "solid"
            },
            "scope": { "kind": "global" }
        });
        let cmd: AddAnnotationCmd =
            serde_json::from_value(value).expect("add_annotation without label deserializes");
        assert!(cmd.label.is_none());
        assert_eq!(cmd.scope, AnnotationScope::Global);
    }

    /// An unknown member at a command's root is ignored here; the wire's
    /// closed body type refuses it first.
    #[test]
    fn forward_compat_unknown_field_is_ignored() {
        let value = json!({
            "pane_id": 3,
            "primitive": {
                "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": 10.0 } }
            },
            "style": {
                "color": "#000000",
                "opacity": 1.0,
                "width": "medium",
                "line_style": "solid"
            },
            "scope": { "kind": "desk" },
            // A field a NEWER agent added that this (older) engine doesn't know.
            "snap_to_bar": true,
            "future_only_param": { "nested": [1, 2, 3] }
        });
        let cmd: AddAnnotationCmd = serde_json::from_value(value)
            .expect("unknown fields must be tolerated-and-ignored (forward-compat)");
        assert_eq!(cmd.scope, AnnotationScope::Desk);
    }

    /// `preview`, `was`, `expect` and `client` are the window's: the wire decodes them, the
    /// agent's tool schema never names them, `window_fields` names those set,
    /// and an agent's body without them records as before.
    #[test]
    fn update_indicator_window_fields_are_off_the_agents_schema() {
        let id = ObjectId::new();
        let cmd: UpdateIndicatorCmd = serde_json::from_value(json!({
            "pane_id": 1, "id": id.0.to_string(), "params": { "period": 50 },
            "preview": true, "was": { "period": 9 }, "expect": { "period": 20 }, "client": "c1"
        }))
        .expect("the window's body decodes");
        assert!(cmd.preview);
        assert_eq!(cmd.window_fields(), ["preview", "was", "expect", "client"]);
        assert_eq!(cmd.was, Some(json!({ "period": 9 })));
        assert_eq!(cmd.expect, Some(json!({ "period": 20 })));
        assert_eq!(cmd.client.as_deref(), Some("c1"));
        let bare: UpdateIndicatorCmd = serde_json::from_value(json!({
            "pane_id": 1, "id": id.0.to_string(), "params": {}
        }))
        .expect("an agent's body decodes");
        assert!(bare.window_fields().is_empty());
        assert_eq!((bare.was, bare.expect, bare.client), (None, None, None));
        let schema = serde_json::to_value(schemars::schema_for!(UpdateIndicatorCmd)).unwrap();
        let properties = schema["properties"].as_object().expect("an object schema");
        for word in ["preview", "was", "expect", "client"] {
            assert!(!properties.contains_key(word), "{word}: {schema}");
        }
    }

    #[test]
    fn update_annotation_deserializes() {
        let id = ObjectId::new();
        let value = json!({
            "pane_id": 2,
            "id": id.0.to_string(),
            "patch": {
                "style": {
                    "color": "#ff0000",
                    "opacity": 0.5,
                    "width": "thick",
                    "line_style": "dotted"
                },
                "label": { "set": "resistance" }
            }
        });
        let cmd: UpdateAnnotationCmd =
            serde_json::from_value(value).expect("valid update_annotation deserializes");
        assert_eq!(cmd.pane_id, 2);
        assert_eq!(cmd.id, id);
        assert!(cmd.patch.style.is_some());
    }

    #[test]
    fn delete_object_deserializes_bare_uuid_id() {
        let id = ObjectId::new();
        let value = json!({ "pane_id": 5, "id": id.0.to_string() });
        let cmd: DeleteObjectCmd =
            serde_json::from_value(value).expect("valid delete_object deserializes");
        assert_eq!(cmd.pane_id, 5);
        assert_eq!(cmd.id, id);
    }

    /// The agent `add` schema must NOT expose `id` or `source` (the
    /// engine mints + stamps; structural absence is stronger than "overwrite").
    #[test]
    fn add_schema_omits_id_and_source() {
        let (_, schema) = &agent_tool_schemas()[0];
        let props = schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("add schema has properties");
        assert!(
            !props.contains_key("id"),
            "add must not expose `id`: {props:?}"
        );
        assert!(
            !props.contains_key("source"),
            "add must not expose `source`: {props:?}"
        );
        // It DOES expose the user-meaningful fields + the routing `pane_id`.
        for k in ["pane_id", "primitive", "style", "scope"] {
            assert!(props.contains_key(k), "add must expose `{k}`: {props:?}");
        }
    }

    /// No engine internals leak into the model-facing schema.
    /// Descriptions carry no `indicator_binding.rs` paths, `crate::…`, or
    /// `#[serde(tag=…)]`; assert none of those appear.
    #[test]
    fn schemas_do_not_leak_engine_internals() {
        let blob = agent_tool_schemas()
            .iter()
            .map(|(_, s)| serde_json::to_string(s).expect("schema serializes"))
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            "indicator_binding.rs",
            "crate::",
            "serde(tag",
            "0xAARRGGBB",
            "AnnotationStyle",
            "u32_to_rgba_f32",
        ] {
            assert!(
                !blob.contains(needle),
                "agent-facing schema leaks engine internal `{needle}`"
            );
        }
    }

    /// Opacity's `[0, 1]` range reaches the agent schema (it lives on
    /// the nested `AgentStyle`). Assert the bound is present somewhere in the
    /// add schema's serialized form.
    #[test]
    fn opacity_range_is_in_schema() {
        let (_, schema) = &agent_tool_schemas()[0];
        let blob = serde_json::to_string(schema).expect("schema serializes");
        assert!(
            blob.contains("\"maximum\":1.0"),
            "opacity max in schema: {blob}"
        );
    }

    // ---- contract: the routing `pane_id` ----------------------------------

    /// Every per-tool schema exposes a REQUIRED `pane_id` carrying the `u32` max
    /// bound — so an out-of-`u32` value is a clean `/pane_id` schema rejection,
    /// not an unlocatable decode failure (the same bound `AnnotationScope::Pane`
    /// carries).
    #[test]
    fn pane_id_is_required_routing_key_on_every_command() {
        for (name, schema) in agent_tool_schemas() {
            // `set_layout`, `resize` and `popup` target the layout (no pane
            // routing key); `add_pane`'s anchor defaults to the focused pane.
            // Every other tool requires `pane_id`.
            let key = match name {
                TOOL_SET_LAYOUT | TOOL_RESIZE | TOOL_POPUP | TOOL_ADD_PANE => continue,
                _ => "pane_id",
            };
            let props = schema
                .get("properties")
                .and_then(|p| p.as_object())
                .unwrap_or_else(|| panic!("{name} has properties"));
            assert!(
                props.contains_key(key),
                "{name} must expose {key}: {props:?}"
            );
            let required = schema
                .get("required")
                .and_then(|r| r.as_array())
                .unwrap_or_else(|| panic!("{name} has a required[] list"));
            assert!(
                required.iter().any(|v| v == key),
                "{name} must REQUIRE {key} (explicit routing key, not defaulted): {required:?}"
            );
            assert_eq!(
                props[key].get("maximum").and_then(|m| m.as_f64()),
                Some(4_294_967_295.0),
                "{name} {key} must carry the u32 max bound: {:?}",
                props[key]
            );
        }
    }

    /// The `pane_id()` accessor returns each variant's routing key.
    #[test]
    fn pane_id_accessor_returns_target() {
        assert_eq!(add_at(9, 1.0, None).pane_id(), Some(9));
        assert_eq!(
            AgentCommand::UpdateAnnotation(UpdateAnnotationCmd {
                pane_id: 4,
                id: ObjectId::new(),
                patch: AgentAnnotationPatch::default(),
            })
            .pane_id(),
            Some(4)
        );
        assert_eq!(
            AgentCommand::DeleteObject(DeleteObjectCmd {
                pane_id: 6,
                id: ObjectId::new(),
            })
            .pane_id(),
            Some(6)
        );
    }

    /// `command_kind()` recovers the originating tool name; `target_object_id()`
    /// yields the referenced id for update/delete and `None` for add.
    #[test]
    fn command_kind_and_target_object_id() {
        let id = ObjectId::new();
        let add = add_at(1, 1.0, None);
        assert_eq!(add.command_kind(), "chart.add_annotation");
        assert_eq!(add.target_object_id(), None);

        let upd = AgentCommand::UpdateAnnotation(UpdateAnnotationCmd {
            pane_id: 1,
            id,
            patch: AgentAnnotationPatch::default(),
        });
        assert_eq!(upd.command_kind(), "chart.update_annotation");
        assert_eq!(upd.target_object_id(), Some(id));

        let del = AgentCommand::DeleteObject(DeleteObjectCmd { pane_id: 1, id });
        assert_eq!(del.command_kind(), "chart.delete_object");
        assert_eq!(del.target_object_id(), Some(id));
    }

    // ---- mapping: into_chart_command --------------------------------------

    /// `add` lowers to `ChartCommand::AddAnnotation` with the engine-stamped
    /// `source` embedded verbatim, the label carried, and the `AgentStyle`
    /// color string parsed to the packed-`u32` internal color.
    #[test]
    fn into_chart_command_add_builds_annotation_with_source_and_label() {
        let src = test_source();
        let internal = add_at(1, 42.0, Some("resistance"))
            .into_chart_command(src.clone())
            .expect("valid add lowers");
        match internal {
            ChartCommand::AddAnnotation { annotation } => {
                assert_eq!(annotation.label.as_deref(), Some("resistance"));
                assert_eq!(annotation.scope, AnnotationScope::Global);
                assert_eq!(
                    annotation.source, src,
                    "engine-stamped source embedded verbatim (provenance)"
                );
                // `#3b82f6` (the DTO) → 0xFF3B82F6 (packed, AA=full).
                assert_eq!(annotation.style.color, 0xFF_3B_82_F6);
                assert!(matches!(
                    annotation.primitive,
                    AnnotationPrimitive::Horizontal(_)
                ));
            }
            other => panic!("expected AddAnnotation, got {other:?}"),
        }
    }

    /// `update` lowers to `ChartCommand::UpdateAnnotation` preserving the id; the
    /// patch maps style+label only (the undo-diff fields stay `None` — the agent
    /// surface cannot touch them).
    #[test]
    fn into_chart_command_update_maps_patch_preserving_id() {
        let id = ObjectId::new();
        let cmd = AgentCommand::UpdateAnnotation(UpdateAnnotationCmd {
            pane_id: 2,
            id,
            patch: AgentAnnotationPatch {
                style: Some(agent_style()),
                label: None,
                group: None,
                z_index: None,
            },
        });
        match cmd
            .into_chart_command(test_source())
            .expect("valid update lowers")
        {
            ChartCommand::UpdateAnnotation { id: got, patch } => {
                assert_eq!(got, id);
                assert!(patch.style.is_some());
                assert!(
                    patch.visible.is_none() && patch.locked.is_none() && patch.z_index.is_none(),
                    "agent patch never touches undo-diff fields"
                );
            }
            other => panic!("expected UpdateAnnotation, got {other:?}"),
        }
    }

    /// `delete` lowers to the seam-agnostic `ChartCommand::Delete` (the
    /// dispatcher picks which object state to apply it to from `pane_id`).
    #[test]
    fn into_chart_command_delete_maps_to_seam_agnostic_delete() {
        let id = ObjectId::new();
        let cmd = AgentCommand::DeleteObject(DeleteObjectCmd { pane_id: 0, id });
        match cmd
            .into_chart_command(test_source())
            .expect("delete lowers")
        {
            ChartCommand::Delete { id: got } => assert_eq!(got, id),
            other => panic!("expected Delete, got {other:?}"),
        }
    }

    // ---- set_anchors agent surface ----------------------------------------

    /// `set_anchors` deserializes with a shape-matched `anchors` payload (the
    /// nested tagged enum rides under `anchors`, NOT at the schema root).
    #[test]
    fn set_anchors_deserializes_with_nested_anchors() {
        let id = ObjectId::new();
        let value = json!({
            "pane_id": 3,
            "id": id.0.to_string(),
            "anchors": {
                "kind": "trendline",
                "payload": {
                    "a": { "kind": "time_price", "time": 1000.0, "price": 10.0 },
                    "b": { "kind": "time_price", "time": 2000.0, "price": 20.0 }
                }
            }
        });
        let cmd: SetAnchorsCmd =
            serde_json::from_value(value).expect("valid set_anchors deserializes");
        assert_eq!(cmd.pane_id, 3);
        assert_eq!(cmd.id, id);
        assert!(matches!(cmd.anchors, AnnotationAnchors::Trendline { .. }));
        let _internal: AgentCommand = cmd.into();
    }

    /// `set_anchors` lowers to `ChartCommand::SetAnchors` preserving the id +
    /// anchors verbatim (no DTO conversion — anchors are wire-clean).
    #[test]
    fn into_chart_command_set_anchors_preserves_id_and_anchors() {
        let id = ObjectId::new();
        let anchors = AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 42.0 },
        };
        let cmd = AgentCommand::SetAnchors(SetAnchorsCmd {
            pane_id: 1,
            id,
            anchors: anchors.clone(),
        });
        match cmd
            .into_chart_command(test_source())
            .expect("set_anchors lowers")
        {
            ChartCommand::SetAnchors {
                id: got,
                anchors: got_anchors,
            } => {
                assert_eq!(got, id);
                assert_eq!(got_anchors, anchors, "anchors carried verbatim");
            }
            other => panic!("expected SetAnchors, got {other:?}"),
        }
    }

    /// `command_kind()` + `target_object_id()` for the geometry command.
    #[test]
    fn set_anchors_kind_and_target_id() {
        let id = ObjectId::new();
        let cmd = AgentCommand::SetAnchors(SetAnchorsCmd {
            pane_id: 2,
            id,
            anchors: AnnotationAnchors::Horizontal {
                anchor: Anchor::PriceOnly { price: 1.0 },
            },
        });
        assert_eq!(cmd.command_kind(), "chart.set_anchors");
        assert_eq!(cmd.target_object_id(), Some(id));
        assert_eq!(cmd.pane_id(), Some(2));
    }

    /// The set_anchors schema exposes the routing `pane_id`, the reference `id`,
    /// and the `anchors` payload — but NO `source` (geometry edits never
    /// touch provenance).
    #[test]
    fn set_anchors_schema_shape() {
        let (_, schema) = &agent_tool_schemas()[3];
        let props = schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("set_anchors schema has properties");
        for k in ["pane_id", "id", "anchors"] {
            assert!(
                props.contains_key(k),
                "set_anchors must expose `{k}`: {props:?}"
            );
        }
        assert!(
            !props.contains_key("source"),
            "set_anchors must not expose `source`: {props:?}"
        );
    }

    // ---- Indicator track ---------------------------------------------

    #[test]
    fn add_indicator_deserializes_and_lowers_with_minted_id_and_source() {
        let value = json!({
            "pane_id": 3,
            "definition": "macd@1",
            "params": { "period": 20 }
        });
        let cmd: AddIndicatorCmd =
            serde_json::from_value(value).expect("valid add_indicator deserializes");
        assert_eq!(cmd.pane_id, 3);
        let agent_cmd: AgentCommand = cmd.into();
        assert_eq!(agent_cmd.command_kind(), "chart.add_indicator");
        assert_eq!(agent_cmd.target_object_id(), None, "add mints, never refs");

        let src = test_source();
        match agent_cmd
            .into_chart_command(src.clone())
            .expect("valid add_indicator lowers")
        {
            ChartCommand::AddIndicator {
                id,
                definition,
                params,
                source,
            } => {
                assert_ne!(id, ObjectId(uuid::Uuid::nil()), "engine minted a fresh id");
                assert_eq!(definition, "macd@1");
                assert_eq!(params, json!({ "period": 20 }));
                assert_eq!(source, src, "engine-stamped source embedded verbatim");
            }
            other => panic!("expected AddIndicator, got {other:?}"),
        }
    }

    #[test]
    fn update_and_remove_indicator_lower_preserving_id() {
        let id = ObjectId::new();
        match AgentCommand::UpdateIndicator(UpdateIndicatorCmd {
            pane_id: 2,
            id,
            params: json!({ "period": 50 }),
            preview: false,
            was: None,
            expect: None,
            client: None,
        })
        .into_chart_command(test_source())
        .expect("update_indicator lowers")
        {
            ChartCommand::UpdateIndicator {
                id: got,
                new_params,
            } => {
                assert_eq!(got, id);
                assert_eq!(
                    new_params,
                    Some(json!({ "period": 50 })),
                    "params replace wholesale"
                );
            }
            other => panic!("expected UpdateIndicator, got {other:?}"),
        }
        match AgentCommand::RemoveIndicator(RemoveIndicatorCmd { pane_id: 2, id })
            .into_chart_command(test_source())
            .expect("remove_indicator lowers")
        {
            ChartCommand::RemoveIndicator { id: got } => assert_eq!(got, id),
            other => panic!("expected RemoveIndicator, got {other:?}"),
        }
    }

    /// The indicator commands carry the routing/reference accessors the
    /// dispatcher peeks (`pane_id` / `command_kind` / `target_object_id`).
    #[test]
    fn indicator_command_accessors() {
        let id = ObjectId::new();
        let upd = AgentCommand::UpdateIndicator(UpdateIndicatorCmd {
            pane_id: 4,
            id,
            params: json!({}),
            preview: false,
            was: None,
            expect: None,
            client: None,
        });
        assert_eq!(upd.pane_id(), Some(4));
        assert_eq!(upd.command_kind(), "chart.update_indicator");
        assert_eq!(upd.target_object_id(), Some(id));

        let rem = AgentCommand::RemoveIndicator(RemoveIndicatorCmd { pane_id: 5, id });
        assert_eq!(rem.pane_id(), Some(5));
        assert_eq!(rem.command_kind(), "chart.remove_indicator");
        assert_eq!(rem.target_object_id(), Some(id));
    }

    /// The agent `add_indicator` schema must NOT expose `id` or `source`
    /// and must carry `definition`.
    #[test]
    fn add_indicator_schema_shape() {
        let (name, schema) = &agent_tool_schemas()[4];
        assert_eq!(*name, "chart.add_indicator");
        let props = schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("add_indicator schema has properties");
        assert!(!props.contains_key("id"), "must not expose `id`: {props:?}");
        assert!(
            !props.contains_key("source"),
            "must not expose `source`: {props:?}"
        );
        for k in ["pane_id", "definition", "params"] {
            assert!(props.contains_key(k), "must expose `{k}`: {props:?}");
        }
    }

    // ---- Navigation track ---------------------------------------------

    #[test]
    fn nav_commands_deserialize_with_accessors() {
        let sym: SetSymbolCmd = serde_json::from_value(json!({ "pane_id": 2, "symbol": "nvda" }))
            .expect("set_symbol deserializes");
        assert_eq!(sym.symbol, "nvda", "normalization is the seam's job");
        let cmd = AgentCommand::from(sym);
        assert_eq!(cmd.command_kind(), "chart.set_symbol");
        assert_eq!(cmd.pane_id(), Some(2));
        assert_eq!(cmd.target_object_id(), None, "nav references no object");

        let tf: SetTimeframeCmd =
            serde_json::from_value(json!({ "pane_id": 3, "timeframe": "5m" }))
                .expect("set_timeframe deserializes");
        assert_eq!(tf.timeframe, taji_types::Timeframe::FiveMinute);
        let cmd = AgentCommand::from(tf);
        assert_eq!(cmd.command_kind(), "chart.set_timeframe");
        assert_eq!(cmd.target_object_id(), None);

        let range: SetVisibleRangeCmd = serde_json::from_value(
            json!({ "pane_id": 1, "from": 1_700_000_000, "to": 1_700_086_400 }),
        )
        .expect("set_visible_range deserializes");
        assert_eq!((range.from, range.to), (1_700_000_000, 1_700_086_400));
        assert!(!range.pan);
        let schema = serde_json::to_value(schemars::schema_for!(SetVisibleRangeCmd)).unwrap();
        assert!(
            !schema["properties"]
                .as_object()
                .unwrap()
                .contains_key("pan")
        );
        let cmd = AgentCommand::from(range);
        assert_eq!(cmd.command_kind(), "chart.set_visible_range");
        assert_eq!(cmd.target_object_id(), None);
    }

    /// Nav commands are view state: they must NEVER lower to a
    /// `ChartCommand`. The lowering answers structurally — a routing bug
    /// surfaces as an `unsupported_command` violation, not a mutation.
    #[test]
    fn nav_commands_never_lower_to_chart_commands() {
        let nav: [AgentCommand; 3] = [
            SetSymbolCmd {
                pane_id: 1,
                symbol: "AAPL".to_string(),
            }
            .into(),
            SetTimeframeCmd {
                pane_id: 1,
                timeframe: taji_types::Timeframe::Daily,
            }
            .into(),
            SetVisibleRangeCmd {
                pane_id: 1,
                from: 0,
                to: 1,
                pan: false,
            }
            .into(),
        ];
        for cmd in nav {
            let kind = cmd.command_kind();
            let err = cmd
                .into_chart_command(test_source())
                .expect_err("nav never lowers");
            assert_eq!(err.0.code, ViolationCode::UnsupportedCommand, "{kind}");
        }
    }

    /// The nav schema shapes: routing `pane_id` everywhere (the shared test
    /// covers required-ness); set_symbol carries length bounds and no pattern
    /// (the seam's parse names the item bare text meant); set_timeframe's is the interval pattern; the range
    /// fields are non-negative int64s.
    #[test]
    fn nav_schema_shapes() {
        let schemas = agent_tool_schemas();
        let (name, symbol_schema) = &schemas[7];
        assert_eq!(*name, "chart.set_symbol");
        let props = symbol_schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("set_symbol has properties");
        assert_eq!(props["symbol"].get("pattern"), None);
        assert_eq!(
            props["symbol"].get("maxLength").and_then(|m| m.as_u64()),
            Some(160)
        );

        let (name, tf_schema) = &schemas[8];
        assert_eq!(*name, "chart.set_timeframe");
        let pattern = tf_schema.as_value()["properties"]["timeframe"]["pattern"]
            .as_str()
            .expect("the timeframe is a patterned string");
        assert_eq!(
            pattern,
            "^(1[smh]|([2-9]|[1-5][0-9])s|([2-9]|[1-9][0-9]{1,3})[mhDWM]|[DWMY])$"
        );

        let (name, range_schema) = &schemas[9];
        assert_eq!(*name, "chart.set_visible_range");
        let props = range_schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("set_visible_range has properties");
        for k in ["from", "to"] {
            assert_eq!(
                props[k].get("minimum").and_then(|m| m.as_i64()),
                Some(0),
                "{k} carries the non-negative bound"
            );
        }
    }

    /// A bad color string surfaces a structured [`DtoConversionError`] (folded to
    /// an `IngestRejection` by the dispatcher), never a panic. Defense-in-depth:
    /// the gate already validates color, so this `?` only fires for a
    /// programmatically-built command that skipped the gate.
    #[test]
    fn into_chart_command_add_bad_color_is_dto_error() {
        let cmd = AgentCommand::AddAnnotation(AddAnnotationCmd {
            pane_id: 1,
            primitive: AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price: 1.0 },
            }),
            style: AgentStyle {
                color: "not-a-color".to_string(),
                opacity: 1.0,
                width: AgentLineWidth::Medium,
                line_style: LineStyle::Solid,
                text: None,
            },
            scope: AnnotationScope::Desk,
            label: None,
        });
        let err = cmd
            .into_chart_command(test_source())
            .expect_err("bad color → DtoConversionError");
        assert_eq!(err.0.code, ViolationCode::TypeMismatch);
        assert_eq!(err.0.pointer, "/style/color");
    }

    /// The tool text is what `describe` serves: it names no answer, cap,
    /// refusal or restore the wire lacks, and the timeframe carries the words
    /// the parser reads.
    #[test]
    fn tool_text_claims_only_what_the_wire_does() {
        for (tool, schema) in agent_tool_schemas() {
            let text = serde_json::to_string(&schema).unwrap();
            for claim in [
                "\"status\"",
                "unconfirmed",
                "object_id",
                "took_focus",
                "structural pane mutations",
                "checkpoint",
                "TurnRecord",
            ] {
                assert!(!text.contains(claim), "{tool} promises {claim}");
            }
            if tool == TOOL_SET_TIMEFRAME {
                assert!(text.contains(taji_types::INTERVAL_WORDS), "{tool}: {text}");
            }
            // The wire's layout verb answers a plan's or apply's own word as
            // 409 `declined`, never as `bad_ask` violations.
            if tool == TOOL_SET_LAYOUT || tool == TOOL_ADD_PANE {
                let about = schema.get("description").unwrap().as_str().unwrap();
                assert!(
                    about.contains("409 `declined`, its `reason` led by `range_unavailable`"),
                    "{tool}: {about}"
                );
            }
        }
    }
}
