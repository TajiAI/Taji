//! Thin agent-facing DTOs that decouple the GPU/undo-internal representations
//! from the wire.
//!
//! The internal annotation types are wrong for a remote LLM in two specific
//! places, so each gets a thin DTO whose `TryFrom` is the published-language
//! translator (DDD) co-located with the type:
//!
//! - [`AgentStyle`] replaces [`AnnotationStyle`](crate::annotation::AnnotationStyle).
//!   The internal style packs color as a `0xAARRGGBB u32`, sizes strokes in
//!   physical pixels, and carries a dual-alpha model (the color's `AA` byte AND
//!   a separate `opacity` master multiplier). None of that is sensible for a
//!   model emitting JSON. The DTO speaks `#RRGGBB`/named color strings, a
//!   small named width enum (logical, DPI-independent), and ONE `opacity`
//!   `[0, 1]` field.
//! - [`AgentAnnotationPatch`] replaces [`AnnotationPatch`](crate::annotation::AnnotationPatch).
//!   The human-editor patch carries `z_index` / `locked` / `visible` — undo-diff
//!   fields the agent has no business setting via the mutation surface. The DTO
//!   exposes only `style` + `label`.
//!
//! Types that are ALREADY wire-clean for an LLM — [`Anchor`], [`AnnotationScope`],
//! [`ObjectId`] — are reused VERBATIM (no parallel layer for
//! the ~80% that is already clean, satisfying YAGNI).
//!
//! Mapping is fallible (`TryFrom`, not `From`) only because the color STRING can
//! fail to parse; everything else is total. A parse failure becomes a structured
//! [`SchemaViolation`](crate::agent_error::SchemaViolation) so the model gets a
//! branchable error, not an opaque panic.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::agent_error::{SchemaViolation, ViolationCode};
use crate::annotation::LineStyle;
use crate::annotation::{AnnotationPatch, AnnotationStyle, ClearableLabel, TEXT_SIZES, TextStyle};

/// Error converting an agent DTO into its internal representation. Carries a
/// structured [`SchemaViolation`] so the ingest gate can fold it straight into
/// an [`IngestRejection`](crate::agent_error::IngestRejection) — the model's
/// signal is never a bare prose string.
#[derive(Debug, Clone, Error)]
#[error("agent DTO conversion failed: {} ({})", .0.message, .0.pointer)]
pub struct DtoConversionError(pub SchemaViolation);

/// A named stroke width on the agent wire — logical, DPI-independent.
/// The internal [`AnnotationStyle::width`] is physical pixels, which
/// is the wrong unit for a model; the DTO offers three task-language choices
/// that map to concrete logical pixel widths at the seam.
///
/// `#[non_exhaustive]` per the crate convention: additive-only evolution (a
/// future `Hairline` / `ExtraThick` lands without breaking older
/// engines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
#[schemars(description = "How thick the line/border is drawn. `thin` is a \
    1px hairline, `medium` (the usual default) is 2px, `thick` is 3px. Choose \
    by emphasis; there is no free-form pixel value.")]
pub enum AgentLineWidth {
    /// 1px logical stroke.
    Thin,
    /// 2px logical stroke (the common default).
    Medium,
    /// 3px logical stroke.
    Thick,
}

impl AgentLineWidth {
    /// The concrete logical-pixel stroke width this named width maps to. Stored
    /// directly into [`AnnotationStyle::width`]; the renderer treats small
    /// stroke widths (1–3px) consistently across logical/physical at typical
    /// scale factors, matching the user-drawn annotation defaults.
    #[must_use]
    pub fn to_pixels(self) -> f32 {
        match self {
            AgentLineWidth::Thin => 1.0,
            AgentLineWidth::Medium => 2.0,
            AgentLineWidth::Thick => 3.0,
        }
    }
}

/// Agent-facing styling DTO. The thin, LLM-shaped replacement
/// for [`AnnotationStyle`]: a color STRING, a named width, one opacity. Maps to
/// the internal packed-`u32` / physical-px / dual-alpha style via
/// [`TryFrom`].
///
/// (The `///` above is for engine maintainers; the `#[schemars(description)]`
/// below is the model-facing text — the maintainer rustdoc names
/// `AnnotationStyle` + `u32`, internals a remote LLM should never see.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(description = "The visual style of an annotation: its color, how \
    opaque it is, how thick its line is, and its dash pattern.")]
#[serde(deny_unknown_fields)]
pub struct AgentStyle {
    /// Color as a string (see field description).
    #[schemars(description = "The stroke/fill color as a CSS-style hex string \
        `#RRGGBB` (e.g. `#3b82f6` for blue) or a basic color name (`red`, \
        `green`, `blue`, `orange`, `yellow`, `purple`, `cyan`, `magenta`, \
        `white`, `black`, `gray`). The leading `#` is optional for hex. Alpha is \
        NOT part of the color — use the separate `opacity` field to fade the \
        whole annotation.")]
    pub color: String,

    /// Whole-object opacity in `[0, 1]`.
    #[schemars(
        range(min = 0.0, max = 1.0),
        description = "How opaque the whole annotation is, from 0.0 \
            (invisible) to 1.0 (fully solid). Use a reduced value (e.g. 0.5) to \
            de-emphasize a drawing. This fades the entire annotation uniformly; \
            it is independent of the `color`."
    )]
    pub opacity: f32,

    /// Named stroke width (logical px).
    #[schemars(description = "Line/border thickness — `thin`, `medium`, or \
        `thick`. See the width type for the pixel mapping.")]
    pub width: AgentLineWidth,

    /// Dash pattern (reuses the canonical [`LineStyle`]).
    #[schemars(description = "Stroke dash pattern: `solid` (unbroken), \
        `dashed` (long dashes), or `dotted` (short dots).")]
    pub line_style: LineStyle,

    /// A note's or callout's text settings (reused verbatim: already wire-clean).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "A `note`'s or `callout`'s text settings: font, \
        colors, border, wrap, name and the intervals it shows on. Omit for the \
        tool's defaults.")]
    pub text: Option<TextStyle>,
}

impl TryFrom<AgentStyle> for AnnotationStyle {
    type Error = DtoConversionError;

    fn try_from(dto: AgentStyle) -> Result<Self, Self::Error> {
        // Parse the color string → 0x00RRGGBB, then stamp a fully-opaque base
        // alpha (AA = 0xFF) so the internal dual-alpha model stays intact: the
        // color's per-color alpha is "full", and the DTO's `opacity` drives the
        // master multiplier. We deliberately do NOT fold `opacity` into the AA
        // byte — that would discard the master-multiplier semantics the
        // de-emphasis / agent-proposed render path relies on
        // (see AnnotationStyle::opacity rustdoc).
        let rgb = parse_color(&dto.color)
            .map_err(|message| DtoConversionError(color_violation(&dto.color, message)))?;
        let color = 0xFF00_0000 | rgb;
        if let Some(text) = &dto.text {
            text_violation(text).map_err(|message| {
                DtoConversionError(SchemaViolation::with_suggestion(
                    ViolationCode::TypeMismatch,
                    "/style/text",
                    message.clone(),
                    message,
                ))
            })?;
        }
        Ok(AnnotationStyle {
            color,
            width: dto.width.to_pixels(),
            line_style: dto.line_style,
            opacity: dto.opacity,
            text: dto.text,
        })
    }
}

/// Why a [`TextStyle`] is off the supported text rows, else `Ok`.
fn text_violation(text: &TextStyle) -> Result<(), String> {
    let colors = [
        Some(&text.color),
        text.background.as_ref(),
        text.border.as_ref(),
    ];
    for c in colors.into_iter().flatten() {
        parse_rgba(c)?;
    }
    if !TEXT_SIZES.contains(&text.size) {
        return Err(format!(
            "text size {} is not one of {TEXT_SIZES:?}",
            text.size
        ));
    }
    if !(1..=4).contains(&text.border_width) {
        return Err(format!("border_width {} is not 1 to 4", text.border_width));
    }
    for (unit, span, most) in text.visibility.iter().flat_map(|v| v.spans()) {
        if let Some([from, to]) = span
            && !(1 <= from && from <= to && to <= most)
        {
            return Err(format!(
                "visibility {unit} [{from}, {to}] is not within 1 to {most}, from <= to"
            ));
        }
    }
    Ok(())
}

/// A `#RRGGBB` or `#RRGGBBAA` hex colour.
fn parse_rgba(s: &str) -> Result<u32, String> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 && hex.len() != 8 {
        return Err(format!("expected `#RRGGBB` or `#RRGGBBAA`, got `{s}`"));
    }
    u32::from_str_radix(hex, 16).map_err(|_| format!("`{s}` is not valid hexadecimal"))
}

/// Agent-facing patch DTO: `style`, `label`, `group` and
/// `z_index`; `locked` / `visible` on the internal [`AnnotationPatch`] are the
/// window's own and absent from the agent surface.
///
/// (`///` for maintainers; `#[schemars(description)]` is the
/// model-facing text — the rustdoc names internal undo-diff fields.)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(description = "The changes to apply to an existing annotation. Set \
    `style` to restyle it and/or `label` to edit its caption; omit a field to \
    leave it unchanged.")]
#[serde(deny_unknown_fields)]
pub struct AgentAnnotationPatch {
    /// New full style, or omit to leave the existing style unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Replace the annotation's full visual style \
        (color, opacity, width, dash); a style without `text` keeps the \
        annotation's text rows. Omit to leave styling unchanged.")]
    pub style: Option<AgentStyle>,

    /// Label edit, or omit to leave the label untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Edit the annotation's caption. Send a string to \
        set it, or the value `\"clear\"`-shaped object to remove it. Omit to \
        leave the label untouched.")]
    pub label: Option<ClearableLabel>,

    /// Group edit, or omit to leave the group untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Put the drawing in a named group (`{\"set\": \"<name>\"}`), \
        or take it out (`\"clear\"`). Omit to leave its group unchanged."
    )]
    pub group: Option<ClearableLabel>,

    /// Paint order among the chart's drawings, or omit to leave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "The drawing's paint order among the chart's \
        drawings: a higher `z_index` draws over a lower one (the chart's \
        Visual order). Omit to leave it unchanged.")]
    pub z_index: Option<i16>,
}

impl TryFrom<AgentAnnotationPatch> for AnnotationPatch {
    type Error = DtoConversionError;

    fn try_from(dto: AgentAnnotationPatch) -> Result<Self, Self::Error> {
        let style = match dto.style {
            Some(s) => Some(AnnotationStyle::try_from(s)?),
            None => None,
        };
        Ok(AnnotationPatch {
            style,
            label: dto.label,
            group: dto.group,
            z_index: dto.z_index,
            // The agent surface cannot touch these via the mutation contract;
            // they stay `None` ("unchanged") on every agent-issued patch.
            visible: None,
            locked: None,
        })
    }
}

/// The JSON schema of a chart timeframe field ([`taji_types::Timeframe`]): the
/// words `Timeframe::from_word` reads, which the chart node's `view.timeframe`
/// writes back — one vocabulary.
pub fn timeframe_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "pattern": "^(1[smh]|([2-9]|[1-5][0-9])s|([2-9]|[1-9][0-9]{1,3})[mhDWM]|[DWMY])$",
        "description": format!(
            "The chart timeframe, one bar's duration, in the words the chart node writes back: \
             {}. `5s`, `7m`, `3h`, `2D`, `D`.",
            taji_types::INTERVAL_WORDS
        ),
    })
}

/// Validate a symbol STRING at a caller-supplied RFC-6901 `pointer`, returning
/// a structured [`SchemaViolation`] unless it is one item
/// ([`taji_brokerage::parse_item`]), else `None`. The Layer-B mirror of
/// [`color_violation_at`] for the nav `set_symbol` surface (the schema's
/// `pattern` rejects most malformed symbols at Layer A; this covers
/// programmatically-built commands that skip the gate).
pub(crate) fn symbol_violation_at(symbol: &str, pointer: &str) -> Option<SchemaViolation> {
    taji_brokerage::parse_item(symbol).err().map(|message| {
        SchemaViolation::with_suggestion(
            ViolationCode::TypeMismatch,
            pointer,
            message,
            "supply one item, `kind:symbol`, like `equity:AAPL`, `index:SPX` or \
             `continuous:@MNQ`"
                .to_string(),
        )
    })
}

/// Build the structured color-parse violation (pointer is relative to the style
/// object; callers re-root it under the full payload pointer at the gate).
fn color_violation(input: &str, message: String) -> SchemaViolation {
    SchemaViolation::with_suggestion(
        ViolationCode::TypeMismatch,
        "/style/color",
        message,
        format!("`{input}` is not a valid `#RRGGBB` hex or known color name"),
    )
}

/// Validate a color STRING at a caller-supplied RFC-6901 `pointer`, returning a
/// structured [`SchemaViolation`] if it does not parse, else `None`. Used by the
/// ingest gate's Layer B to reject a bad color in the same pass as the
/// geometry checks (`/style/color` for add, `/patch/style/color` for update),
/// reusing the SAME [`parse_color`] the dispatcher's DTO `TryFrom` will use — so
/// gate and dispatcher never diverge on what colors are valid.
pub(crate) fn color_violation_at(color: &str, pointer: &str) -> Option<SchemaViolation> {
    parse_color(color).err().map(|message| {
        SchemaViolation::with_suggestion(
            ViolationCode::TypeMismatch,
            pointer,
            message,
            format!("`{color}` is not a valid `#RRGGBB` hex or known color name"),
        )
    })
}

/// Parse a `#RRGGBB` hex string (leading `#` optional) or a basic named color
/// into a packed `0x00RRGGBB` `u32` (alpha-free). Returns a human message on
/// failure.
fn parse_color(s: &str) -> Result<u32, String> {
    let t = s.trim();
    if let Some(named) = named_color(t) {
        return Ok(named);
    }
    let hex = t.strip_prefix('#').unwrap_or(t);
    if hex.len() != 6 {
        return Err(format!(
            "expected a 6-digit `#RRGGBB` hex color or a known name, got `{s}`"
        ));
    }
    u32::from_str_radix(hex, 16)
        .map(|v| v & 0x00FF_FFFF)
        .map_err(|_| format!("`{s}` is not valid hexadecimal"))
}

// ── Pane-tool DTOs ─────────────────────────────

/// Agent-facing layout-preset vocabulary (`chart.set_layout`
/// — a thin DTO). Mirrors `taji_pane_layout::Preset`, which maps from
/// it (`taji-pane-layout` depends on THIS crate); [`Self::pane_count`]
/// mirrors `Preset::slots` for the gate's slot-bounds Layer B (pinned by a
/// test engine-side where both types are nameable).
///
/// `#[non_exhaustive]` per the crate convention: additive-only evolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
#[schemars(description = "The layout's shape: `single` (1 pane), `two_col` (2 \
    side-by-side), `two_row` (2 stacked), `three_col` (3 side-by-side), \
    `left_major_right_stacked` (1 large left + 2 stacked right), `quad_grid` \
    (2×2). Slots are its stacks in reading order from 0.")]
pub enum AgentLayoutPreset {
    Single,
    TwoCol,
    TwoRow,
    ThreeCol,
    LeftMajorRightStacked,
    QuadGrid,
}

impl AgentLayoutPreset {
    /// Pane count for this preset — MUST mirror
    /// `taji_pane_layout::Preset::slots` (pinned by the App-side
    /// `agent_preset_pane_count_mirrors_layout_preset` test).
    #[must_use]
    pub fn pane_count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::TwoCol | Self::TwoRow => 2,
            Self::ThreeCol | Self::LeftMajorRightStacked => 3,
            Self::QuadGrid => 4,
        }
    }
}

/// Agent-facing frozen historical window (a
/// thin DTO over [`taji_types::HistoricalWindow`], which carries no
/// `JsonSchema`). UTC seconds, inclusive both ends; Layer B enforces
/// `start_utc < end_utc` (CrossFieldInvariant).
/// (Non-`Copy`: the optional badge `label` is a `String`.)
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(description = "A frozen historical time window in UTC seconds \
    (inclusive). The pane shows this range as a static exhibit: bars come \
    from the historical corpus, nothing streams, the view is anchored to \
    [start, end + one window-length of forward outcome], and a date-range \
    badge marks it. The window must lie inside the symbol's available \
    history — an out-of-range window is REJECTED with the available extent \
    (`range_unavailable`), never clamped.")]
#[serde(deny_unknown_fields)]
pub struct AgentWindow {
    /// Window start, UTC seconds (inclusive).
    #[schemars(
        range(min = 0),
        description = "Window start in UTC seconds (inclusive)."
    )]
    pub start_utc: i64,
    /// Window end, UTC seconds (inclusive). Must be after `start_utc`.
    #[schemars(
        range(min = 0),
        description = "Window end in UTC seconds (inclusive). Must be after \
            `start_utc`."
    )]
    pub end_utc: i64,

    /// Outcome caption for the pane badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        length(max = 48),
        description = "Short outcome caption rendered on the pane's badge \
            after the date range (≤48 chars). ALWAYS label evidence windows \
            with what happened next, computed from the match's forward stats \
            — e.g. \"+1.3% in 80 bars\" or \"the bear case: −3.9%\" — so each \
            exhibit is self-describing at a glance. Omit for no caption."
    )]
    pub label: Option<String>,
}

impl From<AgentWindow> for taji_types::HistoricalWindow {
    fn from(w: AgentWindow) -> Self {
        // The badge `label` deliberately does NOT ride `HistoricalWindow`
        // (which stays `Copy + Eq + Hash` data identity) — decode sites
        // carry it separately to `ChartBinding.window_label`.
        taji_types::HistoricalWindow::new(w.start_utc, w.end_utc)
    }
}

/// Where `add_pane` and `move_pane` land a pane against its anchor: a side
/// halves the anchor's stack, `tab` joins it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(description = "Where the pane lands against the anchor: `left`, \
    `right`, `above` or `below` halves the anchor's stack, the pane on that \
    side (a half under a pane's least size cannot split: `no_room`; in the \
    canvas's 24 lines, columns by rows, a chart takes 6x6, a ladder 5x7, a \
    book 7x4, a chain 9x7, any other kind 3x3); `tab` adds it to \
    the anchor's stack as its active tab.")]
pub enum AgentPanePosition {
    Left,
    Right,
    Above,
    Below,
    Tab,
}

/// Where a layout's popup draws over the canvas, in the window's px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(description = "The popup's rectangle over the canvas in px: its \
    left `x` and top `y` from the canvas's corner, its width `w` and height `h`. \
    The window holds it inside the canvas when it draws it.")]
#[serde(deny_unknown_fields)]
pub struct PopupRect {
    /// From the canvas's left edge.
    pub x: u32,
    /// From the canvas's top edge.
    pub y: u32,
    /// The width.
    pub w: u32,
    /// The height.
    pub h: u32,
}

/// The layers an answer draws on one chart while it is shown; Keep binds
/// them there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(description = "Layers a provisional pane draws on one chart while \
    it is the shown answer; `layout/keep` binds each there as `add_indicator` \
    would, or drops it where that chart is not in the active layout.")]
#[serde(deny_unknown_fields)]
pub struct Lease {
    /// The chart pane's id.
    #[schemars(range(max = 4_294_967_295.0))]
    pub chart: u32,
    /// The item its layers read, `kind:key`, prefixed to each read as
    /// `symbols=`; omitted, the chart's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub layers: Vec<LeaseLayer>,
}

/// One leased layer: a `GET /read/plugins` row's `layers[]` definition and
/// its params, as `add_indicator` takes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeaseLayer {
    /// The layer's id, `<plugin>.<word>`.
    pub definition: String,
    /// Its product words and `style`, each held to the layer's.
    #[serde(default)]
    pub params: serde_json::Value,
}

/// What a pane shows. Only `chart` carries a symbol, timeframe and window;
/// the others follow the Desk's focused chart pane (`book` the top bar's
/// stage).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(description = "What the pane shows: `chart`, `ladder` (the focused \
    chart's price ladder), `book` \
    (the account's equity, positions and orders), `watchlist`, `details` (the \
    watchlist's picked row), `alerts`, `notes`, `chain` (the \
    option chain), `ticket` (the order ticket), `table` (the focused chart's bars and \
    indicators as a table), `news` (headlines for a symbol), `financials` (statements, \
    ratios and executives), `filings` (SEC filings, holdings, stakes and insiders), \
    `calendar`, `screener`, `agent` (the conversation), or an enabled \
    plugin's pane kind, `<plugin>.<word>`. Only a \
    `chart` pane takes `symbol`, `timeframe` and `window`.")]
pub enum AgentPaneKind {
    Chart,
    Ladder,
    Book,
    Watchlist,
    /// Details and news on the watchlist's picked row.
    Details,
    Alerts,
    Notes,
    /// The option chain.
    Chain,
    /// The order ticket.
    Ticket,
    /// The data table.
    Table,
    /// Headlines for a symbol.
    News,
    /// Statements, ratios and executives.
    Financials,
    /// SEC filings, holdings, stakes and insiders.
    Filings,
    Calendar,
    Screener,
    /// The Agent's conversation.
    Agent,
    #[serde(untagged)]
    Plugin(String),
}

/// Map a small set of basic color names to `0x00RRGGBB`. Case-insensitive.
/// Intentionally minimal — the model is steered toward hex in the field
/// description; names are a convenience, not the full CSS palette.
fn named_color(name: &str) -> Option<u32> {
    let n = name.to_ascii_lowercase();
    let rgb = match n.as_str() {
        "red" => 0xFF_0000,
        "green" => 0x00_8000,
        "blue" => 0x00_00FF,
        "orange" => 0xFF_A500,
        "yellow" => 0xFF_FF00,
        "purple" => 0x80_0080,
        "cyan" => 0x00_FFFF,
        "magenta" => 0xFF_00FF,
        "white" => 0xFF_FFFF,
        "black" => 0x00_0000,
        "gray" | "grey" => 0x80_8080,
        _ => return None,
    };
    Some(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_style_hex_maps_to_packed_argb() {
        // `#3b82f6` → 0x3B82F6 (blue-500), AA stamped to 0xFF, opacity verbatim.
        let dto = AgentStyle {
            color: "#3b82f6".to_string(),
            opacity: 0.8,
            width: AgentLineWidth::Medium,
            line_style: LineStyle::Dashed,
            text: None,
        };
        let style = AnnotationStyle::try_from(dto).expect("valid color parses");
        assert_eq!(style.color, 0xFF_3B_82_F6, "AA=full, RGB from hex");
        assert_eq!(style.width, 2.0, "medium → 2px");
        assert_eq!(style.line_style, LineStyle::Dashed);
        assert!((style.opacity - 0.8).abs() < 1e-6, "opacity verbatim");
    }

    #[test]
    fn agent_style_hex_without_hash_parses() {
        let dto = AgentStyle {
            color: "E08A3C".to_string(),
            opacity: 1.0,
            width: AgentLineWidth::Thin,
            line_style: LineStyle::Solid,
            text: None,
        };
        let style = AnnotationStyle::try_from(dto).expect("hex without # parses");
        assert_eq!(style.color, 0xFF_E0_8A_3C);
        assert_eq!(style.width, 1.0);
    }

    #[test]
    fn agent_style_named_color_parses() {
        let dto = AgentStyle {
            color: "Blue".to_string(),
            opacity: 0.5,
            width: AgentLineWidth::Thick,
            line_style: LineStyle::Dotted,
            text: None,
        };
        let style = AnnotationStyle::try_from(dto).expect("named color parses");
        assert_eq!(style.color, 0xFF_00_00_FF);
        assert_eq!(style.width, 3.0);
    }

    #[test]
    fn agent_style_bad_color_is_structured_error() {
        let dto = AgentStyle {
            color: "not-a-color".to_string(),
            opacity: 1.0,
            width: AgentLineWidth::Medium,
            line_style: LineStyle::Solid,
            text: None,
        };
        let err = AnnotationStyle::try_from(dto).expect_err("bad color rejected");
        assert_eq!(err.0.code, ViolationCode::TypeMismatch);
        assert_eq!(err.0.pointer, "/style/color");
        assert!(err.0.suggestion.is_some(), "did-you-mean populated");
    }

    #[test]
    fn agent_style_short_hex_is_rejected() {
        let dto = AgentStyle {
            color: "#abc".to_string(), // 3-digit shorthand unsupported in v1
            opacity: 1.0,
            width: AgentLineWidth::Medium,
            line_style: LineStyle::Solid,
            text: None,
        };
        let err = AnnotationStyle::try_from(dto).expect_err("3-digit hex rejected");
        assert_eq!(err.0.code, ViolationCode::TypeMismatch);
    }

    #[test]
    fn agent_style_text_rows_round_trip_and_bound() {
        let wire = serde_json::json!({
            "color": "#0097a7", "opacity": 1.0, "width": "medium", "line_style": "solid",
            "text": {"color": "#ffffff", "size": 20, "bold": true, "background": "#0097a7b3",
                     "border": "#0097a7", "border_width": 3, "wrap": true, "title": "Entry",
                     "visibility": {"ticks": true, "seconds": [1, 59], "minutes": [5, 15], "hours": null,
                                    "days": [1, 366], "weeks": [1, 52], "months": [1, 12], "ranges": true}}
        });
        let dto: AgentStyle = serde_json::from_value(wire).expect("text rows parse");
        let style = AnnotationStyle::try_from(dto.clone()).expect("in bounds");
        let back: AnnotationStyle =
            serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
        assert_eq!(back.text, dto.text);
        assert_eq!(
            back.text
                .as_ref()
                .unwrap()
                .visibility
                .as_ref()
                .unwrap()
                .minutes,
            Some([5, 15])
        );

        let off = |edit: fn(&mut TextStyle)| {
            let mut bad = dto.clone();
            edit(bad.text.as_mut().unwrap());
            AnnotationStyle::try_from(bad)
                .expect_err("off the supported text rows")
                .0
                .pointer
        };
        assert_eq!(off(|t| t.size = 15), "/style/text");
        assert_eq!(off(|t| t.border_width = 5), "/style/text");
        assert_eq!(off(|t| t.background = Some("#12".into())), "/style/text");
        assert_eq!(
            off(|t| t.visibility.as_mut().unwrap().hours = Some([3, 25])),
            "/style/text"
        );
    }

    #[test]
    fn a_style_without_text_reads_as_before() {
        let old = r#"{"color":4294967295,"width":2.0,"line_style":"solid","opacity":1.0}"#;
        let style: AnnotationStyle = serde_json::from_str(old).expect("pre-text style loads");
        assert_eq!(style.text, None);
        assert!(!serde_json::to_string(&style).unwrap().contains("text"));
    }

    #[test]
    fn agent_patch_maps_only_style_and_label() {
        let dto = AgentAnnotationPatch {
            style: Some(AgentStyle {
                color: "#ff0000".to_string(),
                opacity: 1.0,
                width: AgentLineWidth::Medium,
                line_style: LineStyle::Solid,
                text: None,
            }),
            label: Some(ClearableLabel::Set("resistance".to_string())),
            group: None,
            z_index: None,
        };
        let patch = AnnotationPatch::try_from(dto).expect("patch converts");
        assert!(patch.style.is_some());
        assert_eq!(
            patch.label,
            Some(ClearableLabel::Set("resistance".to_string()))
        );
        // The undo-diff fields are NEVER set via the agent surface.
        assert!(patch.visible.is_none());
        assert!(patch.locked.is_none());
        assert!(patch.z_index.is_none());
    }

    #[test]
    fn agent_patch_empty_is_all_none() {
        let patch = AnnotationPatch::try_from(AgentAnnotationPatch::default())
            .expect("empty patch converts");
        assert!(patch.style.is_none());
        assert!(patch.label.is_none());
        assert!(patch.visible.is_none());
        assert!(patch.locked.is_none());
        assert!(patch.z_index.is_none());
    }

    // ---- Nav DTOs ----------------------------------------------------

    #[test]
    fn a_symbol_is_one_item() {
        assert!(symbol_violation_at("equity:AAPL", "/symbol").is_none());
        assert!(
            symbol_violation_at(
                "spread:buy:1:AAPL251017C00190000,sell:1:AAPL251017C00195000",
                "/symbol"
            )
            .is_none()
        );
        let bare = symbol_violation_at("AAPL", "/symbol").expect("a bare symbol refused");
        assert!(bare.message.contains("equity:AAPL"), "{bare:?}");
        assert!(
            symbol_violation_at("equity:AAPL,equity:MSFT", "/symbol").is_some(),
            "two items refused"
        );
        assert!(
            symbol_violation_at("SP$Y", "/symbol").is_some_and(|v| v.pointer == "/symbol"
                && v.code == ViolationCode::TypeMismatch
                && v.suggestion.is_some()),
            "violation carries pointer + suggestion"
        );
    }

    #[test]
    fn agent_patch_bad_style_color_propagates_error() {
        let dto = AgentAnnotationPatch {
            style: Some(AgentStyle {
                color: "bogus".to_string(),
                opacity: 1.0,
                width: AgentLineWidth::Medium,
                line_style: LineStyle::Solid,
                text: None,
            }),
            label: None,
            group: None,
            z_index: None,
        };
        let err = AnnotationPatch::try_from(dto).expect_err("bad nested color rejected");
        assert_eq!(err.0.code, ViolationCode::TypeMismatch);
    }
}
