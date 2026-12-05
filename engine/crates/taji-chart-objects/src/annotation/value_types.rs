//! Annotation value types — `Anchor`, `AnnotationScope`, `AnnotationStyle`,
//! `LineStyle`, `UtcSeconds`.
//!
//! These are the leaf value types consumed by every later annotation task:
//! the `Annotation` struct + 3 primitives, `AnnotationPatch`,
//! `AnnotationSet`, and the item-partitioned storage + dump.
//! They carry no behavior beyond serde — manipulation lives on the
//! `Annotation` `ChartObject` impl.
//!
//! The `Anchor` field accessors at the bottom (`time_price` / `price_of` /
//! `hash_anchor`) are pure reads/hashes over [`Anchor`]; they are
//! `pub(super)`-scoped so the [`primitive`](super::primitive) constructors, the
//! [`math`](super::math) helpers, and the [`chart_object`](super::chart_object)
//! `ChartObject` impl share one decoding of an anchor's free axes.

/// UTC seconds — the canonical bar-time unit across the engine. Every bar
/// timestamp in this workspace is UTC seconds; nothing stores local time.
///
/// `f64` matches [`ChartPoint::time_secs`](crate::geometry::ChartPoint) and
/// the `UtcSeconds` spelling. A type alias (not a newtype) so it composes
/// transparently with the existing `f64` chart-space math in `geometry.rs`.
pub type UtcSeconds = f64;

/// Where an annotation is anchored in chart space.
///
/// All four variants are **struct variants** so serde's internally-tagged
/// representation (`#[serde(tag = "kind")]`) works — internal tagging cannot
/// wrap a newtype-over-primitive. Round-trips through JSON as e.g.
/// `{"kind":"time_price","time":1000.0,"price":2.0}`.
///
/// Cannot derive `Eq`/`Hash` — the variants hold `f64` (no total order /
/// no `Hash` for floats). Only `PartialEq` is derived, matching the f64-bearing
/// enums/structs in [`crate::geometry`] ([`ChartPoint`](crate::geometry::ChartPoint)
/// etc., which are `PartialEq`-only for the same reason).
///
/// `#[non_exhaustive]` per the crate-wide convention for cross-boundary enums.
///
/// **Agent-wire type:** `Anchor` is reused VERBATIM on the
/// agent contract — it is already wire-clean for an LLM (snake_case, simple
/// fields). The `#[schemars(range(...))]` bounds + `#[schemars(description)]`
/// text below are the model-facing contract. The `time` band and `price` band
/// are deliberately GENEROUS finite windows: they exist to prevent an
/// out-of-range value from overflowing `f64` chart-space / R-tree math, NOT to
/// reject legitimate or projected draws. The exact bounds are documented on
/// each field; tighter / cross-axis checks (e.g. `price > 0` strictly,
/// `TimeRange.start < end`) are Layer-B imperative validation in the
/// ingest gate, not schema keywords.
#[derive(
    Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
#[schemars(description = "A point or interval the annotation is pinned to in \
    chart space. Choose the variant by `kind`: `time_price` (a point at a time \
    AND a price), `price_only` (a price level, any time), `time_only` (a moment \
    in time, any price), or `time_range` (a time interval). `time` values are \
    UTC seconds; `price` values are in the symbol's quote currency.")]
pub enum Anchor {
    /// Anchored to both a time and a price (e.g. a trendline endpoint).
    TimePrice {
        /// UTC seconds (see field range note).
        #[schemars(
            range(min = -2_208_988_800.0, max = 7_258_118_400.0),
            description = "Time component, in UTC seconds since the Unix epoch. \
                Bounded to roughly the years 1900..2200 — a finite window that \
                blocks `f64` overflow, not a data-availability claim."
        )]
        time: UtcSeconds,
        /// Price in the symbol's quote currency (see field range note).
        #[schemars(
            range(min = 0.0, max = 1e12),
            description = "Price component, in the symbol's quote currency. \
                Bounded to [0, 1e12]; strictly-positive enforcement is applied \
                by the ingest gate."
        )]
        price: f64,
    },
    /// Anchored to a time only (e.g. a vertical line at a bar).
    TimeOnly {
        /// UTC seconds (see field range note).
        #[schemars(
            range(min = -2_208_988_800.0, max = 7_258_118_400.0),
            description = "Time, in UTC seconds since the Unix epoch (years \
                ~1900..2200)."
        )]
        time: UtcSeconds,
    },
    /// Anchored to a price only (e.g. a horizontal price line spanning the
    /// full visible time range).
    PriceOnly {
        /// Price in the symbol's quote currency (see field range note).
        #[schemars(
            range(min = 0.0, max = 1e12),
            description = "Price, in the symbol's quote currency. Bounded to \
                [0, 1e12]; strictly-positive enforcement is applied by the \
                ingest gate."
        )]
        price: f64,
    },
    /// Anchored to a time interval (e.g. a rectangle's horizontal extent, or a
    /// session-range highlight).
    TimeRange {
        /// Interval start, UTC seconds (see field range note).
        #[schemars(
            range(min = -2_208_988_800.0, max = 7_258_118_400.0),
            description = "Interval start, in UTC seconds (years ~1900..2200). \
                Must be earlier than `end` (checked by the ingest gate)."
        )]
        start: UtcSeconds,
        /// Interval end, UTC seconds (see field range note).
        #[schemars(
            range(min = -2_208_988_800.0, max = 7_258_118_400.0),
            description = "Interval end, in UTC seconds (years ~1900..2200). \
                Must be later than `start`."
        )]
        end: UtcSeconds,
    },
}

/// Visibility / sharing scope for an annotation.
///
/// `Pane`'s `pane_id` mirrors `taji_chart::pane::PaneId` (= `u32`); the type is
/// duplicated structurally as a raw `u32` rather than imported to avoid a crate
/// cycle (`taji-chart` depends on `taji-chart-objects`, never the reverse).
///
/// `Pane` is a **struct variant** (`{ pane_id: u32 }`), NOT a newtype
/// (`Pane(u32)`): serde's internally-tagged representation cannot serialize a
/// newtype wrapping a primitive (the `u32` serializes as a JSON number, which
/// has no slot for the `"kind"` tag). The struct variant serializes as a JSON
/// object, which does.
///
/// `#[non_exhaustive]` per the crate-wide convention for cross-boundary enums.
#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Debug,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
#[schemars(description = "How widely the annotation is shared. `desk` (the \
    common choice) shows it on every chart pane in the current desk. `global` \
    shows it across all desks. `pane` pins it to a single pane (supply that \
    pane's numeric id). When unsure, use `desk`.")]
pub enum AnnotationScope {
    /// Visible only on a single pane. `pane_id` mirrors
    /// `taji_chart::pane::PaneId` (= u32); duplicated structurally to avoid a
    /// crate cycle.
    #[schemars(description = "Pin to one chart pane only. `pane_id` is that \
        pane's numeric identifier, learned from the chart read model.")]
    Pane {
        /// The pane's numeric id. The explicit `max` keeps the schema's admitted
        /// range identical to the Rust `u32` serde admits — without it the schema
        /// (`minimum: 0`, no max) would accept `> u32::MAX`, which then fails the
        /// typed decode with an unlocatable error instead of a clean schema-layer
        /// `/scope/pane_id` rejection.
        #[schemars(range(max = 4_294_967_295.0))]
        pane_id: u32,
    },
    /// Visible across every pane in the owning desk.
    #[schemars(description = "Show on every chart pane in the current desk \
        (the default choice for most annotations).")]
    Desk,
    /// Visible globally (across desks).
    #[schemars(description = "Show across all desks, everywhere this symbol \
        is charted.")]
    Global,
}

/// Dash pattern of a line or border: one enum, persisted and on the agent wire.
//
// `#[schemars(description)]` overrides the `///` rustdoc above for the
// MODEL-facing schema: this enum is reused on the agent wire
// (it is `AgentStyle.line_style`), and the engine maintainer rustdoc above
// leaks `crate::` paths + render-lowering jargon a remote LLM should never see.
// The `///` stays for maintainers; schemars prefers the explicit attr.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
#[schemars(rename = "AnnotationLineStyle")]
#[schemars(description = "How a line or border is stroked: `solid` (a \
    continuous unbroken line), `dashed` (a long-dash pattern), or `dotted` (a \
    short-dot pattern).")]
pub enum LineStyle {
    /// Continuous unbroken stroke.
    #[schemars(description = "A continuous, unbroken line.")]
    Solid,
    /// Long-dash pattern (renderer-defined dash + gap lengths).
    #[schemars(description = "A dashed line (alternating long marks and gaps).")]
    Dashed,
    /// Short-dot pattern (renderer-defined dot + gap lengths).
    #[schemars(description = "A dotted line (a series of short dots).")]
    Dotted,
}

/// Visual styling for a drawn annotation.
///
/// `PartialEq` only (no `Eq`/`Hash`) — `width`/`opacity` are `f32`.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct AnnotationStyle {
    /// Packed color, **0xAARRGGBB, sRGB**: `a = bits 24-31`, `r = 16-23`,
    /// `g = 8-15`, `b = 0-7`, the byte order indicator output styles use too.
    ///
    /// The `AA` byte is the **base** per-color alpha; the final rendered alpha
    /// multiplies it by [`opacity`](Self::opacity) (see that field for the rule).
    pub color: u32,
    /// Stroke width in physical pixels.
    pub width: f32,
    /// Solid / dashed / dotted dash pattern.
    pub line_style: LineStyle,
    /// Whole-object alpha **master multiplier** in `[0.0, 1.0]` — the single
    /// precedence rule that disambiguates it from [`color`](Self::color)'s `AA`
    /// alpha byte (a "layer opacity" model): `color` defines the base
    /// color *and* its per-color alpha; `opacity` then fades the **entire**
    /// annotation uniformly. The two are NOT redundant — `color`'s alpha is
    /// absolute, `opacity` is a multiplier on top of it.
    ///
    /// Effective rendered alpha (computed by the renderer, NOT here):
    /// stroke `= (color >> 24) as f32 / 255.0 * opacity`; a rectangle's derived
    /// fill alpha is likewise scaled by `opacity`. `opacity == 1.0` uses
    /// `color`'s alpha verbatim. Primary use: de-emphasized or agent-proposed
    /// drawings rendered at reduced opacity without rewriting per-color alpha.
    pub opacity: f32,
    /// A note's or callout's settings rows; `None` draws the tool's defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextStyle>,
}

/// The font sizes the Text tab offers.
pub const TEXT_SIZES: [u8; 13] = [8, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 40];

/// The Note and Callout settings rows, kept on the drawing as the
/// window and the agent write them. Colours are `#RRGGBB` or `#RRGGBBAA`.
#[derive(
    Clone, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(description = "A note's or callout's text settings, as the \
    Note and Callout dialogs set them. Colors are `#RRGGBB` or `#RRGGBBAA` hex.")]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    #[schemars(description = "The words' color.")]
    pub color: String,
    #[schemars(
        description = "Font size in px: 8, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32 or 40."
    )]
    pub size: u8,
    /// Bold words; false when absent.
    #[serde(default)]
    pub bold: bool,
    /// Italic words; false when absent.
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    #[schemars(description = "The label's background color, or null for none.")]
    pub background: Option<String>,
    #[serde(default)]
    #[schemars(description = "The label's border color, or null for none.")]
    pub border: Option<String>,
    #[serde(default = "TextStyle::default_border_width")]
    #[schemars(description = "The border's thickness, 1 to 4.")]
    pub border_width: u8,
    #[serde(default)]
    #[schemars(description = "Wrap the words (a callout's Text wrap).")]
    pub wrap: bool,
    #[serde(default)]
    #[schemars(description = "The drawing's own name, or null for the tool's.")]
    pub title: Option<String>,
    #[serde(default)]
    #[schemars(description = "The intervals it shows on, or null for all.")]
    pub visibility: Option<Visibility>,
}

impl TextStyle {
    /// The second of four thicknesses: 2px.
    fn default_border_width() -> u8 {
        2
    }
}

/// The Visibility tab: each interval unit's span, `None` unticked.
#[derive(
    Clone, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(description = "The intervals a drawing shows on: per unit an \
    inclusive `[from, to]` count, or null to hide it on that unit.")]
#[serde(deny_unknown_fields)]
pub struct Visibility {
    /// Whether it shows on tick intervals; Taji has none.
    pub ticks: bool,
    #[schemars(description = "Seconds, 1 to 59.")]
    pub seconds: Option<[u16; 2]>,
    #[schemars(description = "Minutes, 1 to 59.")]
    pub minutes: Option<[u16; 2]>,
    #[schemars(description = "Hours, 1 to 24.")]
    pub hours: Option<[u16; 2]>,
    #[schemars(description = "Days, 1 to 366.")]
    pub days: Option<[u16; 2]>,
    #[schemars(description = "Weeks, 1 to 52.")]
    pub weeks: Option<[u16; 2]>,
    #[schemars(description = "Months, 1 to 12.")]
    pub months: Option<[u16; 2]>,
    /// Whether it shows on range intervals; Taji has none.
    pub ranges: bool,
}

impl Visibility {
    /// Each unit's span with its bounds.
    #[must_use]
    pub fn spans(&self) -> [(&'static str, Option<[u16; 2]>, u16); 6] {
        [
            ("seconds", self.seconds, 59),
            ("minutes", self.minutes, 59),
            ("hours", self.hours, 24),
            ("days", self.days, 366),
            ("weeks", self.weeks, 52),
            ("months", self.months, 12),
        ]
    }
}

// ---- Anchor field accessors (crate-internal helpers; not public API) ------

/// Extract `(time, price)` from a `TimePrice` anchor, defaulting either missing
/// axis to `0.0`. Trendline / rectangle anchors are always `TimePrice` by
/// construction; the defensive fallback keeps a malformed anchor from panicking.
pub(super) fn time_price(a: &Anchor) -> (f64, f64) {
    // Exhaustive within this crate (no `_`): `Anchor` is `#[non_exhaustive]` for
    // DOWNSTREAM crates, but here the compiler knows every variant and an added
    // variant SHOULD force a geometry decision at this site rather than silently
    // defaulting to the origin.
    match a {
        Anchor::TimePrice { time, price } => (*time, *price),
        Anchor::TimeOnly { time } => (*time, 0.0),
        Anchor::PriceOnly { price } => (0.0, *price),
        Anchor::TimeRange { start, .. } => (*start, 0.0),
    }
}

/// Extract the price from an anchor, defaulting to `0.0` when absent.
pub(super) fn price_of(a: &Anchor) -> f64 {
    match a {
        Anchor::PriceOnly { price } | Anchor::TimePrice { price, .. } => *price,
        Anchor::TimeOnly { .. } | Anchor::TimeRange { .. } => 0.0,
    }
}

/// Feed an [`Anchor`]'s variant discriminant + every `f64` field (via
/// `to_bits()` — `f64` has no `Hash`) into `h`. Used by
/// `Annotation::content_hash` so a geometry edit (moving an endpoint) changes
/// the content hash even when the AABB happens to be unchanged. Exhaustive (no
/// `_`) so a future `Anchor` variant forces a hashing decision here.
pub(super) fn hash_anchor(a: &Anchor, h: &mut impl core::hash::Hasher) {
    use core::hash::Hash;
    match a {
        Anchor::TimePrice { time, price } => {
            0u8.hash(h);
            time.to_bits().hash(h);
            price.to_bits().hash(h);
        }
        Anchor::TimeOnly { time } => {
            1u8.hash(h);
            time.to_bits().hash(h);
        }
        Anchor::PriceOnly { price } => {
            2u8.hash(h);
            price.to_bits().hash(h);
        }
        Anchor::TimeRange { start, end } => {
            3u8.hash(h);
            start.to_bits().hash(h);
            end.to_bits().hash(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_serde_tag_roundtrip() {
        for a in [
            Anchor::PriceOnly { price: 1.0 },
            Anchor::TimePrice {
                time: 1000.0,
                price: 2.0,
            },
            Anchor::TimeOnly { time: 1000.0 },
            Anchor::TimeRange {
                start: 1000.0,
                end: 1060.0,
            },
        ] {
            let j = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<Anchor>(&j).unwrap(), a);
        }
    }

    #[test]
    fn anchor_uses_internal_kind_tag() {
        let j = serde_json::to_string(&Anchor::TimePrice {
            time: 1000.0,
            price: 2.0,
        })
        .unwrap();
        // Internally-tagged snake_case discriminant — regression guard so a
        // future refactor doesn't silently flip to externally-tagged JSON.
        assert!(j.contains("\"kind\":\"time_price\""), "json: {j}");
    }

    #[test]
    fn annotation_scope_serde_roundtrip() {
        for s in [
            AnnotationScope::Pane { pane_id: 7 },
            AnnotationScope::Desk,
            AnnotationScope::Global,
        ] {
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<AnnotationScope>(&j).unwrap(), s);
        }
    }

    #[test]
    fn annotation_scope_pane_is_object_not_number() {
        // The struct-variant fix: `Pane` must serialize as a tagged object so
        // internal tagging works. A newtype `Pane(u32)` would emit a bare
        // number and fail to round-trip through `#[serde(tag = "kind")]`.
        let j = serde_json::to_string(&AnnotationScope::Pane { pane_id: 7 }).unwrap();
        assert!(j.contains("\"kind\":\"pane\""), "json: {j}");
        assert!(j.contains("\"pane_id\":7"), "json: {j}");
    }

    #[test]
    fn annotation_style_serde_roundtrip() {
        let style = AnnotationStyle {
            color: 0xFF_E0_8A_3C,
            width: 1.5,
            line_style: LineStyle::Dashed,
            opacity: 0.8,
            text: None,
        };
        let j = serde_json::to_string(&style).unwrap();
        assert_eq!(serde_json::from_str::<AnnotationStyle>(&j).unwrap(), style);
        // LineStyle serializes snake_case (the crate-wide convention).
        assert!(j.contains("\"line_style\":\"dashed\""), "json: {j}");
    }
}
