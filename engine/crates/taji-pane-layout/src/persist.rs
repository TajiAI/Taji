//! `persist` — the local-first persistence DTO family + pure capture.
//!
//! Serde-only persistence vocabulary. This module owns the *shape* a Desk's
//! directory holds: [`capture`] reads a live [`Desk`] and emits a
//! [`DeskMeta`] (→ `desk.json`) + a [`LayoutRecord`] (→ `layout.json`); the
//! notes are `notes.jsonl` beside them. Restore is [`Desk::from_record`].
//!
//! **Why hand-written mirrors and not derives on the runtime types?**
//! [`ChartBinding`](taji_chart::ChartBinding) deliberately does NOT derive
//! serde, so persistence re-derives the vocabulary as ITS OWN owned types and a
//! runtime-shape change is a conscious mirror edit (and a
//! `LAYOUT_SCHEMA_VERSION` bump), not a silent wire-format break. The split
//! [`Tree`] is the one layout type persisted as it is. Already-serde leaf types
//! pass through unchanged:
//! [`Annotation`](taji_chart_objects::Annotation),
//! [`Timeframe`](taji_types::Timeframe),
//! [`HistoricalWindow`](taji_types::HistoricalWindow),
//! [`IndicatorBindingSnapshot`](taji_chart_objects::IndicatorBindingSnapshot)
//! (REUSED — `taji-chart-objects/src/snapshot.rs:108`, not re-minted), and the id newtypes.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use taji_chart::{ChartEngine, ChartPane};
use taji_chart_objects::{
    AnnotationStore, ChartObjectSnapshotPayload, IndicatorBindingSnapshot, ObjectId,
    PaneViewSnapshot, TurnId, VisibleRangeSnapshot,
};
use taji_types::{HistoricalWindow, Timeframe};
use thiserror::Error;

use crate::desk::{Desk, DeskLayout, SeriesRecord, Watch};
use crate::tree::Tree;

/// Payload-shape version for `layout.json`, which carries it as `schemaVersion`.
///
/// **Bump this on ANY shape change to [`LayoutRecord`]** (or any type it
/// transitively owns). The golden-fixture test asserts the current wire bytes
/// exactly; a shape change that breaks it is the signal to bump here AND
/// re-pin the fixture. [`decode`] refuses a newer version and reads any other
/// as the current shape: Taji migrates no older record.
///
/// The shape: `layout` is a [`DeskLayoutRecord`] (`Empty`, or the split
/// [`Tree`]), beside `popup`, `panes`, `annotations`, `agentPaneProvenance`,
/// `chartPaneId`, `sync`, `paneViews`, `popupRect`, `layouts`, the desk's
/// named layouts with every inactive one shelved, and `answers`. Notes are
/// `notes.jsonl`, not here.
pub const LAYOUT_SCHEMA_VERSION: i64 = 16;

// ─── DTO family ───────────────────────────────────────────────────

/// One desk's `layout.json`: layout topology, pane bindings, per-symbol
/// annotations, indicator snapshots, agent-pane provenance, and the two
/// per-desk render flags.
///
/// Maps deterministically (BTreeMap key order is total + stable) so the golden
/// fixtures are byte-reproducible. Desk IDENTITY (id / name / timestamps)
/// lives in [`DeskMeta`] → `desk.json`, NOT here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRecord {
    /// The desk's layout state — `Empty` or the split tree.
    pub layout: DeskLayoutRecord,
    /// A pane of `panes` in no stack.
    #[serde(default)]
    pub popup: Option<u32>,
    /// One record per captured pane (chart panes only; non-chart panes carry
    /// no binding/viewport and are skipped at capture — matching
    /// [`capture_pane_view_snapshots`]).
    pub panes: Vec<PaneRecord>,
    /// Annotations keyed by item (`equity:AAPL`); restore parses each key,
    /// skipping one that is no item. `BTreeMap` for a deterministic JSON
    /// object-key order (golden fixtures).
    #[serde(default)]
    pub annotations: BTreeMap<String, Vec<taji_chart_objects::Annotation>>,
    /// `pane_id → the TurnId whose tool call minted it`. Gates the
    /// restore-learned agent-pane-close tier across boots. `BTreeMap<u32, _>`
    /// for a deterministic order; absence = user-created.
    #[serde(default)]
    pub agent_pane_provenance: BTreeMap<u32, TurnId>,
    /// The desk's designated primary chart-pane id (`Desk::primary_chart_pane_id`;
    /// this DTO field keeps the on-disk name `chart_pane_id`), if a chart pane
    /// has been installed. `u32` mirror of `PaneId`.
    pub chart_pane_id: Option<u32>,
    /// `Desk::sync`; absent loads the default.
    #[serde(default)]
    pub sync: crate::desk::Sync,
    /// `Desk::pane_views`; empty is skipped, so a record without one is
    /// byte-identical to one written before it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pane_views: BTreeMap<u32, crate::desk::PaneView>,
    /// `Desk::popup_rect`; absent while unplaced, so a record without one is
    /// byte-identical to one written before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup_rect: Option<taji_chart_objects::PopupRect>,
    /// `Desk::layouts`; empty restores one layout, `Layout 1`.
    #[serde(default)]
    pub layouts: Vec<LayoutSlot>,
    /// `Desk::answers`, in no layout and so in no [`ShelvedLayout`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<crate::answers::Answer>,
}

/// One of a desk's named layouts. Exactly one per desk is active
/// (`shelved: None`): its state is the desk's own `layout` and pane-scoped
/// maps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutSlot {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shelved: Option<ShelvedLayout>,
}

impl LayoutSlot {
    /// What a desk holds before any layout verb, and what a record with no
    /// layouts restores to.
    #[must_use]
    pub fn first() -> Vec<Self> {
        vec![Self {
            id: 1,
            name: "Layout 1".to_string(),
            shelved: None,
        }]
    }
}

/// An inactive layout: the pane-scoped state and sync a pick puts away and
/// restores. Annotations, series, watches and the watchlist are the desk's and
/// stay across a pick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelvedLayout {
    pub layout: DeskLayoutRecord,
    #[serde(default)]
    pub popup: Option<u32>,
    pub panes: Vec<PaneRecord>,
    #[serde(default)]
    pub agent_pane_provenance: BTreeMap<u32, TurnId>,
    pub chart_pane_id: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pane_views: BTreeMap<u32, crate::desk::PaneView>,
    /// Absent loads the default.
    #[serde(default)]
    pub sync: crate::desk::Sync,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup_rect: Option<taji_chart_objects::PopupRect>,
}

impl ShelvedLayout {
    /// Every pane id the shelved layout holds, the popup's included.
    #[must_use]
    pub fn pane_ids(&self) -> Vec<u32> {
        let mut ids = match &self.layout {
            DeskLayoutRecord::Tree(tree) => tree.panes(),
            DeskLayoutRecord::Empty => Vec::new(),
        };
        ids.extend(self.popup);
        ids
    }

    /// Every id the shelved layout holds from the desks' counter: its panes'
    /// and its splits'.
    #[must_use]
    pub fn ids(&self) -> Vec<u32> {
        let mut ids = self.pane_ids();
        if let DeskLayoutRecord::Tree(tree) = &self.layout {
            ids.extend(tree.splits());
        }
        ids
    }

    /// This layout as a new one: every pane id, then every split id, through
    /// `mint`, every indicator under a new id, no agent provenance (the user
    /// made the copy).
    #[must_use]
    pub fn copied(&self, mut mint: impl FnMut() -> u32) -> Self {
        let panes: BTreeMap<u32, u32> =
            self.pane_ids().into_iter().map(|id| (id, mint())).collect();
        let pane = |id: u32| panes.get(&id).copied().unwrap_or(id);
        let mut objects = BTreeMap::new();
        let mut copy = self.clone();
        if let DeskLayoutRecord::Tree(tree) = &mut copy.layout {
            renumber(&mut tree.root, &pane, &mut mint);
            tree.focused = pane(tree.focused);
        }
        copy.popup = copy.popup.map(pane);
        for record in &mut copy.panes {
            record.pane_id = pane(record.pane_id);
            for indicator in &mut record.indicators {
                let fresh = ObjectId::new();
                objects.insert(indicator.id.0.to_string(), fresh.0.to_string());
                indicator.id = fresh;
            }
        }
        copy.chart_pane_id = copy.chart_pane_id.map(pane);
        copy.agent_pane_provenance.clear();
        copy.pane_views = std::mem::take(&mut copy.pane_views)
            .into_iter()
            .map(|(id, mut view)| {
                for stack in &mut view.panes {
                    for indicator in &mut stack.indicators {
                        if let Some(fresh) = objects.get(indicator) {
                            indicator.clone_from(fresh);
                        }
                    }
                }
                (pane(id), view)
            })
            .collect();
        copy
    }
}

/// Each tree pane id through `pane`, each split under a new id from `mint`.
fn renumber(
    node: &mut crate::tree::Node,
    pane: &impl Fn(u32) -> u32,
    mint: &mut impl FnMut() -> u32,
) {
    match node {
        crate::tree::Node::Split { id, a, b, .. } => {
            *id = mint();
            renumber(a, pane, mint);
            renumber(b, pane, mint);
        }
        crate::tree::Node::Stack { panes, active } => {
            for id in panes.iter_mut() {
                *id = pane(*id);
            }
            *active = pane(*active);
        }
    }
}

/// The canvas a layout record names: no tree (an empty canvas, which may
/// still hold a popup), or the split tree. Adjacently tagged on
/// `kind`/`value` so a variant is self-describing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DeskLayoutRecord {
    /// No tree: an empty canvas, which may still hold a popup.
    Empty,
    /// The split tree.
    Tree(Tree),
}

/// One persisted pane. A non-chart pane is its id, kind and props. **Chart** panes carry a binding (symbol / timeframe /
/// frozen window + label), the visible range (frozen evidence panes only), and
/// the per-pane indicators — field vocabulary mirrors
/// [`PaneViewSnapshot`](taji_chart_objects::PaneViewSnapshot) (the designated
/// persistence vocabulary, boundary.rs:23) plus the indicator list.
///
/// [`PaneKindRecord`] has no `#[non_exhaustive]`: any word that is not a
/// first-party kind parses as a plugin's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaneRecord {
    /// `u32` mirror of `PaneId`.
    pub pane_id: u32,
    pub kind: PaneKindRecord,
    /// The pane's props, as its kind defines them; absent for a kind with none.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub props: serde_json::Value,
    /// Bound item (`ChartBinding::symbol`). Capture always writes `Some`; a
    /// record without one is corrupt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub symbol: Option<taji_brokerage::Subject>,
    /// Bound timeframe (`ChartBinding::timeframe`); `Some` whenever `symbol`
    /// is. Already-serde pass-through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub timeframe: Option<Timeframe>,
    /// `Some` = a FROZEN historical-window pane (`ChartBinding::window`). Part
    /// of the binding identity — restore must re-freeze faithfully, never
    /// silently un-freeze. Already-serde pass-through.
    pub window: Option<HistoricalWindow>,
    /// Frozen-window badge caption (`ChartBinding::window_label`); `Some`
    /// only when `window` is.
    pub window_label: Option<String>,
    /// The visible time range, UTC seconds — captured ONLY for frozen evidence
    /// panes (static data, no liveness gate). Live panes re-anchor via the
    /// reveal matrix on restore, so persisting their viewport
    /// is wasted bytes AND viewport-dependent fixture flake — `None` for them.
    pub visible_range: Option<VisibleRangeRecord>,
    /// Per-pane indicator bindings (`ChartEngine.chart_objects`), each as the
    /// persistence-safe `IndicatorBindingSnapshot` + the live object's z/visible/
    /// locked. Sorted by `definition` then `z_index` for a deterministic order.
    pub indicators: Vec<IndicatorRecord>,
}

/// What a grid cell shows. Only `Chart` carries engine state; the window
/// draws the others' bodies off the chart they follow (their link group's,
/// else the desk's focused chart) and the stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaneKindRecord {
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
    /// A plugin's pane kind, `<plugin id>.<word>`: any word not above. Kept
    /// as written whether or not its plugin is enabled.
    #[serde(untagged)]
    Plugin(String),
}

impl PaneKindRecord {
    /// The fewest `(columns, rows)` of the canvas's 24 a pane of this kind
    /// spans; any kind not named, [`crate::tree::MIN`] each way.
    #[must_use]
    pub fn least(&self) -> crate::tree::Least {
        match self {
            Self::Chart => (6, 6),
            Self::Ladder => (5, 7),
            Self::Book => (7, 4),
            Self::Chain => (9, 7),
            _ => (crate::tree::MIN, crate::tree::MIN),
        }
    }
}

/// One indicator on a chart: its id, which stays the same across restarts,
/// its definition and parameters, and whether it is visible and locked.
// The live object's identity (`ObjectId`) + the data-only
// `IndicatorBindingSnapshot` (definition + params — REUSED, not re-minted)
// plus the live object's render gates. Re-bound at restore via the
// caller-supplied rebind closure
// (`IndicatorRegistry::get_or_build(definition, params, id, source)`), which
// receives this whole record so the rebuilt object preserves `id`.
//
// Why `id` is persisted: annotation ids are already persisted (id stability
// across boots is a contract — an agent resuming a restored conversation can
// reference an annotation by id); indicator object ids must match that
// contract for the same reason. The id is the chart-object identity
// (`ChartObject::id()`), distinct from the binding's `definition` (which
// identifies the indicator *kind*, not this instance). Restore hands `id` to
// the rebind closure so the rebuilt `IndicatorHandle` carries the SAME id it
// had pre-boot.
//
// `PartialEq` is hand-written, not derived — the reused
// `IndicatorBindingSnapshot` does NOT derive `PartialEq` (it's a foreign,
// data-only type carrying a `serde_json::Value`). The brief reuses the
// snapshot rather than re-minting a `PartialEq` mirror, so equality is
// implemented here over `id` + its two fields (`definition: String` + `params:
// serde_json::Value`, both `PartialEq`) plus the local render gates.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorRecord {
    /// The chart-object identity (`ChartObject::id()`) — persisted so restore
    /// rebuilds the indicator under the SAME id and
    /// agent references survive a boot.
    #[schemars(with = "String")]
    pub id: ObjectId,
    /// definition + params (the reused leaf snapshot).
    pub snapshot: IndicatorBindingSnapshot,
    /// Render z-order within the chart-objects layer.
    pub z_index: i16,
    /// Legend eye-toggle state.
    pub visible: bool,
    /// Manipulation guard.
    pub locked: bool,
}

impl PartialEq for IndicatorRecord {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.snapshot.definition == other.snapshot.definition
            && self.snapshot.params == other.snapshot.params
            && self.z_index == other.z_index
            && self.visible == other.visible
            && self.locked == other.locked
    }
}

/// The time range a chart shows, `startUtc` to `endUtc`, both UTC seconds.
// Mirror of `taji_chart_objects::VisibleRangeSnapshot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisibleRangeRecord {
    /// Window start, UTC seconds.
    pub start_utc: i64,
    /// Window end, UTC seconds.
    pub end_utc: i64,
}

/// Desk IDENTITY — `desk.json` verbatim. Separate from [`LayoutRecord`]: the
/// list reads and ranks these without touching a layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeskMeta {
    /// `DeskId` (UUID v7).
    pub id: taji_types::DeskId,
    /// User-editable name; `None` until one is given.
    pub name: Option<String>,
    /// When the Desk was minted, UTC seconds.
    pub created_at: i64,
    /// Last genuine activity — the desk list's sort key. UTC seconds on disk;
    /// restored verbatim ("restore mints nothing and stamps nothing").
    #[serde(with = "chrono::serde::ts_seconds")]
    pub last_active: DateTime<Utc>,
    #[serde(default)]
    pub capital_allocation: f64,
    /// The registered columns drawn on this Desk's panes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<SeriesRecord>,
    /// The price levels this Desk is watching, fired ones included — a fired
    /// watch reads back after a relaunch and is removed by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Watch>,
    /// The active watchlist's rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watchlist: Vec<crate::Listed>,
    #[serde(default, skip_serializing_if = "crate::Watchlists::is_default")]
    pub watchlists: crate::Watchlists,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbol_notes: Vec<crate::SymbolNote>,
}

// ─── Capture (Desk → DTOs; pure, read-only) ────────────────────────────────

/// Capture a live [`Desk`] into its persisted form: `desk.json`
/// ([`DeskMeta`]) + `layout.json` ([`LayoutRecord`]). The notes are the
/// Desk's own list.
///
/// **Pure + read-only** — takes `&Desk`, mutates nothing, mints/stamps
/// nothing (restore-symmetry; capture must not bump `last_active_at`
/// or any epoch). Unit-testable + golden-fixture-round-trippable by
/// construction.
///
/// Capture is TOTAL over the "Yes" rows and persists NOTHING from the
/// "No" rows (undo stacks / turn journal / in-flight drags /
/// crosshair / skeleton state are all absent). Non-chart panes are skipped (no
/// binding/viewport to restore — the surface taxonomy owns their state),
/// matching
/// [`capture_pane_view_snapshots`].
#[must_use]
pub fn capture(desk: &Desk) -> (DeskMeta, LayoutRecord) {
    let meta = DeskMeta {
        id: desk.id,
        name: desk.name.clone(),
        created_at: desk.created_at,
        last_active: desk.last_active_at,
        capital_allocation: desk.capital_allocation,
        series: desk.series.clone(),
        watches: desk.watches.clone(),
        watchlist: desk.watchlist.clone(),
        watchlists: desk.watchlists.clone(),
        symbol_notes: desk.symbol_notes.clone(),
    };

    let (layout, popup) = capture_layout(desk);
    let record = LayoutRecord {
        layout,
        popup,
        panes: capture_panes(desk),
        annotations: capture_annotations(desk),
        agent_pane_provenance: desk
            .agent_pane_provenance
            .iter()
            .map(|(pane_id, turn_id)| (*pane_id, *turn_id))
            .collect(),
        // DTO field keeps the on-disk name `chart_pane_id` (renaming it would
        // invalidate every golden fixture and reset users' saved layouts for a
        // naming change); the in-memory field is `Desk::primary_chart_pane_id`.
        // This line is the capture-side seam between the two.
        chart_pane_id: desk.primary_chart_pane_id,
        sync: desk.sync,
        pane_views: desk.pane_views.clone(),
        popup_rect: desk.popup_rect,
        layouts: desk.layouts.clone(),
        answers: desk.answers.clone(),
    };

    (meta, record)
}

/// The active layout's pane-scoped state, as a pick shelves it.
#[must_use]
pub fn capture_shelf(desk: &Desk) -> ShelvedLayout {
    let (layout, popup) = capture_layout(desk);
    ShelvedLayout {
        layout,
        popup,
        panes: capture_panes(desk),
        agent_pane_provenance: desk
            .agent_pane_provenance
            .iter()
            .map(|(pane_id, turn_id)| (*pane_id, *turn_id))
            .collect(),
        chart_pane_id: desk.primary_chart_pane_id,
        pane_views: desk.pane_views.clone(),
        sync: desk.sync,
        popup_rect: desk.popup_rect,
    }
}

fn capture_layout(desk: &Desk) -> (DeskLayoutRecord, Option<u32>) {
    let Some(grid) = desk.layout.as_grid() else {
        return (DeskLayoutRecord::Empty, None);
    };
    let layout = grid.tree().map_or(DeskLayoutRecord::Empty, |tree| {
        DeskLayoutRecord::Tree(tree.clone())
    });
    (layout, grid.popup())
}

/// Capture every pane into a [`PaneRecord`]: a `ChartPane` → binding +
/// (frozen-only) visible range + indicators; a [`KindPane`] → its kind and props.
/// Any other pane has no persistable state and is skipped. Output is
/// `pane_id`-sorted for determinism (golden fixtures).
#[must_use]
pub fn capture_panes(desk: &Desk) -> Vec<PaneRecord> {
    let Some(grid) = desk.layout.as_grid() else {
        return Vec::new();
    };
    let mut panes: Vec<PaneRecord> = grid
        .panes_iter()
        .filter_map(|(pane_id, pane)| {
            let pane = pane.as_any();
            if let Some(cp) = pane.downcast_ref::<ChartPane>() {
                return Some(capture_pane(pane_id, cp));
            }
            pane.downcast_ref::<KindPane>().map(|k| PaneRecord {
                props: k.props.clone(),
                ..PaneRecord::of_kind(pane_id, k.kind.clone())
            })
        })
        .collect();
    panes.sort_by_key(|p| p.pane_id);
    panes
}

impl PaneRecord {
    /// A non-chart pane's record: its id and kind, no props, nothing bound.
    #[must_use]
    pub fn of_kind(pane_id: u32, kind: PaneKindRecord) -> Self {
        Self {
            pane_id,
            kind,
            props: serde_json::Value::Null,
            symbol: None,
            timeframe: None,
            window: None,
            window_label: None,
            visible_range: None,
            indicators: Vec::new(),
        }
    }
}

fn capture_pane(pane_id: u32, cp: &ChartPane) -> PaneRecord {
    let binding = cp.binding();
    // The visible range is restored ONLY for frozen evidence panes;
    // live panes re-anchor via the reveal matrix on restore. So capture it only
    // when this pane is frozen (`window.is_some()`) — persisting a live pane's
    // viewport is both wasted (never restored) and a source of golden-fixture
    // flake (the captured range depends on the viewport size at capture time).
    let visible_range = if binding.window.is_some() {
        capture_visible_range(cp)
    } else {
        None
    };

    PaneRecord {
        pane_id,
        kind: PaneKindRecord::Chart,
        props: serde_json::Value::Null,
        symbol: Some(binding.symbol.clone()),
        timeframe: Some(binding.timeframe),
        window: binding.window,
        window_label: binding.window_label.clone(),
        visible_range,
        indicators: capture_indicators(cp),
    }
}

/// The pane's visible time window as a [`VisibleRangeRecord`], or `None` when the
/// pane has no authoritative viewport yet (no bars / off-data viewport — the
/// same degenerate conditions
/// [`PaneViewSnapshot::visible_range`](taji_chart_objects::PaneViewSnapshot) is
/// `None` under), as [`visible_window_utc`] reads it.
fn capture_visible_range(cp: &ChartPane) -> Option<VisibleRangeRecord> {
    visible_window_utc(&cp.engine_ref()).map(|r| VisibleRangeRecord {
        start_utc: r.start_utc,
        end_utc: r.end_utc,
    })
}

/// Capture a pane's indicator bindings. Iterates the pane's
/// `ChartEngine.chart_objects`, takes each object's `snapshot()`, and keeps the
/// `Indicator` payloads — `id` is the chart-object identity (`snapshot.id`,
/// persisted so agent references survive a boot, see [`IndicatorRecord`]),
/// `z_index`/`visible`/`locked` come from the snapshot's top-level fields
/// (live-object state), the data from its `IndicatorBindingSnapshot`.
/// Sorted by the TOTAL key
/// `(definition, z_index, params-as-JSON-string, id)` for a deterministic order
/// (golden fixtures) — the params tiebreak matters because two bindings of the
/// same indicator at the same z (e.g. SMA(20) + SMA(50)) share
/// `(definition, z_index)` and would otherwise inherit nondeterministic `HashMap`
/// iteration order; `id` is the final tiebreak so the order is total even if two
/// bindings ever shared identical `(definition, z_index, params)` (a duplicate
/// binding) — `ObjectId` (UUID v7) is `Ord`.
fn capture_indicators(cp: &ChartPane) -> Vec<IndicatorRecord> {
    let engine = cp.engine_ref();
    let mut indicators: Vec<IndicatorRecord> = engine
        .chart_objects()
        .objects
        .values()
        .filter_map(|obj| {
            let snap = obj.snapshot();
            match snap.kind_payload {
                ChartObjectSnapshotPayload::Indicator(binding) => Some(IndicatorRecord {
                    id: snap.id,
                    snapshot: binding,
                    z_index: snap.z_index,
                    visible: snap.visible,
                    locked: snap.locked,
                }),
                // Annotations live in `Desk.annotations`, not here; any future
                // non-indicator chart object is not an indicator binding.
                _ => None,
            }
        })
        .collect();
    indicators.sort_by(|a, b| {
        a.snapshot
            .definition
            .cmp(&b.snapshot.definition)
            .then(a.z_index.cmp(&b.z_index))
            // Total-order tiebreak: same indicator bound twice at the same z
            // (SMA(20) + SMA(50)) differs only in params. `serde_json::Value`
            // is not `Ord`; its canonical JSON string is a stable proxy.
            .then_with(|| {
                a.snapshot
                    .params
                    .to_string()
                    .cmp(&b.snapshot.params.to_string())
            })
            // Final tiebreak on the persisted id — guarantees a total order even
            // for two bindings identical in (definition, z_index, params).
            .then(a.id.0.cmp(&b.id.0))
    });
    indicators
}

/// Capture per-symbol annotations into a deterministic `BTreeMap<String,
/// Vec<Annotation>>`, keyed by item;
/// each set's full `Annotation`s come from `AnnotationStore::annotations()` and
/// are sorted by id (`ObjectId` is UUID v7 → time-ordered) for golden-fixture
/// determinism. Empty sets are persisted as empty `Vec`s (round-trips cleanly).
fn capture_annotations(desk: &Desk) -> BTreeMap<String, Vec<taji_chart_objects::Annotation>> {
    desk.annotations
        .iter()
        .map(|(symbol, set)| {
            let mut anns: Vec<taji_chart_objects::Annotation> = AnnotationStore::new(set)
                .annotations()
                .into_iter()
                .cloned()
                .collect();
            anns.sort_by_key(|a| a.id.0);
            (symbol.to_string(), anns)
        })
        .collect()
}

// ─── Encode / decode (failure matrix) ───────────────────────────────

/// Errors from [`decode`]. A caller skips the offending desk (keeping its row
/// untouched) and restores the rest.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PersistDecodeError {
    /// The row's `schema_version` is newer than this binary knows
    /// ([`LAYOUT_SCHEMA_VERSION`]). The desk fails soft — the caller
    /// skips it and leaves its row untouched so a future binary can read it.
    #[error(
        "desk payload schema_version {found} is newer than the known {known}; skipping the desk"
    )]
    NewerSchema {
        /// The version stored on the row.
        found: i64,
        /// The newest version this binary understands.
        known: i64,
    },
    /// The JSON payload failed to deserialize (corrupt / truncated / shape
    /// mismatch). The caller skips the desk.
    #[error("malformed desk payload: {0}")]
    Malformed(#[from] serde_json::Error),
}

/// Serialize a [`LayoutRecord`] to its JSON `data` column form.
///
/// Deterministic: every map in the record is a `BTreeMap` (stable key order)
/// and `serde_json` preserves struct-field declaration order, so the same
/// record always encodes to the same bytes — the property the golden fixture
/// relies on.
///
/// Returns `String` (not `Result`): a `LayoutRecord` is a closed family of
/// always-serializable types (no maps with non-string keys after the BTreeMap
/// mirror, no `f32::NAN` in practice — layout fracs are smart-constructed
/// finite), so `to_string` cannot fail. The single theoretical failure mode
/// (`serde_json` map-key serialization) does not apply; we surface a clear
/// `expect` invariant rather than thread a `Result` no caller can act on.
#[must_use]
pub fn encode(record: &LayoutRecord) -> String {
    serde_json::to_string(record)
        .expect("invariant: LayoutRecord is a closed family of always-serializable serde types")
}

/// Deserialize a JSON `data` payload at the row's `schema_version`.
///
/// - `schema_version > LAYOUT_SCHEMA_VERSION` → [`PersistDecodeError::NewerSchema`]
///   (fail soft; the caller keeps the file).
/// - Otherwise the payload reads as the current shape; one that does not fits
///   → [`PersistDecodeError::Malformed`] (never panics).
pub fn decode(schema_version: i64, json: &str) -> Result<LayoutRecord, PersistDecodeError> {
    if schema_version > LAYOUT_SCHEMA_VERSION {
        return Err(PersistDecodeError::NewerSchema {
            found: schema_version,
            known: LAYOUT_SCHEMA_VERSION,
        });
    }
    Ok(serde_json::from_str(json)?)
}

// ─── Restore (DTOs → Desk / Desks; the `from_record` family) ─────
//
// Inverse of capture. The cardinal rule: **restore mints nothing and
// stamps nothing** — every id, desk, and timestamp is restored verbatim from
// the persisted record. No wall-clock read, no `*::new()` on any id type, runs on
// this path. The runtime spawn/install helpers (`add_below_active` /
// `install_chart_pane_in_active_desk`) are deliberately NOT reused: they mint
// a fresh `DeskId` and stamp `last_active_at = now()` (scrambling the desk list's recency sort, the
// persistence-critical ordering field). `Desk::from_record` builds the struct
// directly instead.

use std::collections::HashMap;

use taji_brokerage::Subject;
use taji_chart::{DirtyReasons, Pane, PaneId};
use taji_chart_objects::{Annotation, ChartObject};

use crate::pane_layout::{KindPane, PaneLayout};

/// Errors from the `from_record` restore family ([`Desk::from_record`],
/// [`Desks::from_records`](crate::desk::Desks::from_records)).
///
/// **Structural mismatch is a typed error; payload-corruption is degrade.** The
/// two failure classes are kept distinct on purpose:
/// - A pane referenced by the layout topology but missing from the
///   caller-supplied pane map (or supplied but unreferenced) is a **caller bug**
///   — the caller owns pane construction from the [`PaneRecord`] list, so a mismatch
///   means the caller built the wrong set. That is a typed
///   [`Self::PaneSetMismatch`] / [`Self::InvalidTree`], not a silent drop.
/// - A corrupt *payload* (duplicate annotation id, indicator the rebinder can't
///   rebuild) degrades in place: skip the offending object, `log::warn!`, keep
///   restoring. Those paths return no error — see the per-call rustdoc on
///   [`Desk::from_record`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RestoreError {
    /// The layout topology and the caller-supplied pane map disagree: a
    /// `pane_id` appears in exactly one of them. The caller builds the pane map from
    /// the persisted [`PaneRecord`]s, so this is a construction bug, not a
    /// corrupt-payload tolerance case — surfaced strictly.
    #[error(
        "pane set mismatch: layout references pane_ids {layout_only:?} absent from the \
         supplied map, and the map carries {map_only:?} absent from the layout"
    )]
    PaneSetMismatch {
        /// Pane ids the layout references but the supplied map lacks.
        layout_only: Vec<PaneId>,
        /// Pane ids the supplied map carries but the layout never references.
        map_only: Vec<PaneId>,
    },

    /// The persisted tree breaks a rule the verbs keep ([`Tree::is_valid`]):
    /// a line outside its rectangle or within `MIN` of an edge, a pane twice,
    /// an `active` or `focused` that names no pane of it.
    #[error("the persisted layout tree is not valid")]
    InvalidTree,

    /// A pane or split id past [`crate::desk::MAX_RESTORED_ID`], which leaves
    /// the id counter too little room to mint.
    #[error("a pane or split id is past {}", crate::desk::MAX_RESTORED_ID)]
    IdPastMintRoom,
}

/// Signature of the indicator-rebind closure threaded through the restore
/// family. Given one persisted [`IndicatorRecord`], the closure rebuilds the
/// live chart object (the kernel supplies one backed by `IndicatorRegistry::get_or_build`
/// — `taji-pane-layout` must not depend on `taji-indicators-host`, so the rebind
/// is caller-supplied). `None` = the indicator could not be rebuilt (definition
/// unknown to the catalog/host, e.g. an agent-compiled artifact that predates
/// the artifact store); restore drops it with a warn and keeps going.
///
/// The closure receives the WHOLE record (id + definition + params + render gates)
/// so it can mint the handle under the persisted `id`. Restore additionally
/// re-applies `z_index`/`visible`/`locked` from the record onto the returned
/// object (the record is the source of truth) so a rebinder that builds with
/// default gates still lands the persisted render state.
pub type IndicatorRebind<'a> = dyn FnMut(&IndicatorRecord) -> Option<Box<dyn ChartObject>> + 'a;

impl Desk {
    /// Reconstruct a [`Desk`] from its persisted form — the inverse of
    /// [`capture`].
    ///
    /// **Mints nothing, stamps nothing.** `id` / `name` / the
    /// timestamps and the two budgets come from `meta` verbatim; no
    /// `DeskId::new`, no wall-clock read runs here. The notes are not in either:
    /// the caller seats `notes.jsonl`'s on the returned Desk.
    /// `sync` / `pane_views` / `agent_pane_provenance` restore verbatim from
    /// `record`; `chart_pane_id` restores verbatim WHEN
    /// it names a pane in the restored layout — a dangling id (corrupt payload)
    /// is warn-and-cleared
    /// to `None` instead, because the kernel `.expect()`s a live chart pane
    /// through it and a stale referent freezes the add-column path.
    ///
    /// **Topology.** The tree and popup of `record` hold the caller-supplied
    /// `panes`, inserted at their RESTORED ids. The caller owns pane
    /// *construction* from the [`PaneRecord`] list; `from_record` only wires
    /// the supplied panes into the topology + rebuilds their chart-objects.
    /// The pane map and the layout's pane ids (the tree's and the popup)
    /// MUST agree exactly — a mismatch is a caller bug
    /// ([`RestoreError::PaneSetMismatch`]), not a corrupt-payload tolerance
    /// case.
    ///
    /// **Annotations**: each `(symbol, Vec<Annotation>)` entry
    /// rebuilds a fresh [`AnnotationSet`](taji_chart_objects::AnnotationSet) and
    /// `add`s each deserialized [`Annotation`] (id-preserving). A duplicate id
    /// within a symbol's payload is corrupt data — skip it with a `log::warn!`,
    /// never a boot failure. The undo stack starts empty by design.
    ///
    /// **Indicators**: for each [`PaneRecord`]'s indicator
    /// list, the `rebind` closure rebuilds the chart object; `Some(obj)` →
    /// re-apply the record's `z_index`/`visible`/`locked` then `add` into that
    /// pane's engine `ChartObjectState`; `None` → drop + `log::warn!` (definition
    /// unknown). A duplicate object id on `add` is likewise skipped + warned.
    ///
    /// # Errors
    /// [`RestoreError::PaneSetMismatch`] (layout/map pane_id disagreement),
    /// [`RestoreError::InvalidTree`] or [`RestoreError::IdPastMintRoom`].
    pub fn from_record(
        meta: DeskMeta,
        record: &LayoutRecord,
        panes: HashMap<u32, Box<dyn Pane>>,
        rebind: &mut IndicatorRebind<'_>,
    ) -> Result<Desk, RestoreError> {
        let (layout, primary_chart_pane_id) = restore_layout(
            &record.layout,
            record.popup,
            &record.panes,
            record.chart_pane_id,
            panes,
            rebind,
        )?;

        // ── Annotations: fresh ChartObjectState per symbol, id-preserving add ─
        let annotations = restore_annotations(&record.annotations);

        // ── Provenance: u32 → PaneId verbatim (PaneId is u32) ───────────────
        let agent_pane_provenance: HashMap<PaneId, TurnId> = record
            .agent_pane_provenance
            .iter()
            .map(|(pane_id, turn_id)| (*pane_id, *turn_id))
            .collect();

        // Exactly one active layout, else the record is corrupt: keep the
        // active one alone.
        let layouts = if record
            .layouts
            .iter()
            .filter(|s| s.shelved.is_none())
            .count()
            == 1
        {
            record.layouts.clone()
        } else {
            if !record.layouts.is_empty() {
                log::warn!(
                    "restore: desk {} holds no single active layout — keeping the active one alone",
                    meta.id
                );
            }
            LayoutSlot::first()
        };

        // Build the Desk struct DIRECTLY — `Desk::new` would stamp
        // a wall-clock read + mint a fresh `DeskId`, both forbidden on the restore
        // path.
        let desk = Desk {
            id: meta.id,
            name: meta.name,
            layout,
            last_active_at: meta.last_active,
            primary_chart_pane_id,
            sync: record.sync,
            pane_views: record.pane_views.clone(),
            annotations,
            agent_pane_provenance,
            notes: Vec::new(),
            created_at: meta.created_at,
            capital_allocation: meta.capital_allocation,
            series: meta.series,
            watches: meta.watches,
            watchlist: meta.watchlist,
            watchlists: meta.watchlists,
            symbol_notes: meta.symbol_notes,
            popup_rect: record.popup_rect,
            layouts,
            answers: record.answers.clone(),
        };
        if desk
            .ids()
            .into_iter()
            .any(|id| id > crate::desk::MAX_RESTORED_ID)
        {
            return Err(RestoreError::IdPastMintRoom);
        }
        Ok(desk)
    }

    /// Make shelved layout `id` the active one over `panes`, built by the
    /// caller from its records as the boot path builds them. The desk's own
    /// layout must already be shelved ([`Desk::shelve`]). On an error the slot
    /// keeps its record and the desk is unchanged.
    ///
    /// # Errors
    /// [`RestoreError`] as [`Desk::from_record`] answers it; `None` for a slot
    /// that is not shelved.
    pub fn unshelve(
        &mut self,
        id: u32,
        panes: HashMap<u32, Box<dyn Pane>>,
        rebind: &mut IndicatorRebind<'_>,
    ) -> Option<Result<(), RestoreError>> {
        let slot = self.layouts.iter_mut().find(|s| s.id == id)?;
        let shelf = slot.shelved.as_ref()?;
        let (layout, primary) = match restore_layout(
            &shelf.layout,
            shelf.popup,
            &shelf.panes,
            shelf.chart_pane_id,
            panes,
            rebind,
        ) {
            Ok(restored) => restored,
            Err(e) => return Some(Err(e)),
        };
        let shelf = slot.shelved.take()?;
        self.layout = layout;
        self.primary_chart_pane_id = primary;
        self.pane_views = shelf.pane_views;
        self.sync = shelf.sync;
        self.popup_rect = shelf.popup_rect;
        self.agent_pane_provenance = shelf.agent_pane_provenance.into_iter().collect();
        Some(Ok(()))
    }

    /// Move `pane` from the shelved layout holding it into shelved layout
    /// `to`, at `position` against `anchor`, else at [`tree::place`]'s
    /// default place; within one layout, as [`tree::shift`] moves it, else
    /// [`tree::shift_place`]. Its record, view and provenance go with it;
    /// each layout's chart pane is re-designated as [`Desk`]'s layout verbs
    /// do. Every layout must be shelved ([`Desk::shelve`]).
    /// Nothing changes on an error.
    ///
    /// # Errors
    /// [`crate::PaneLayoutError::UnknownLayout`]; [`TreeError::UnknownPane`] for a
    /// pane in no shelved layout or an anchor in none of `to`'s stacks;
    /// [`TreeError::NoRoom`].
    ///
    /// [`tree::place`]: crate::tree::place
    /// [`tree::shift`]: crate::tree::shift
    /// [`tree::shift_place`]: crate::tree::shift_place
    /// [`TreeError::UnknownPane`]: crate::tree::TreeError::UnknownPane
    /// [`TreeError::NoRoom`]: crate::tree::TreeError::NoRoom
    pub fn carry(
        &mut self,
        pane: PaneId,
        to: u32,
        anchor: Option<PaneId>,
        position: crate::tree::Position,
        mint: impl FnMut() -> u32,
    ) -> Result<(), crate::PaneLayoutError> {
        carry_in(&mut self.layouts, pane, to, anchor, position, mint)
    }

    /// [`Self::carry`] tried on this desk as it stands, its active layout
    /// unshelved: whether it would land. Nothing changes.
    ///
    /// # Errors
    /// As [`Self::carry`].
    pub fn can_carry(
        &self,
        pane: PaneId,
        to: u32,
        anchor: Option<PaneId>,
        position: crate::tree::Position,
    ) -> Result<(), crate::PaneLayoutError> {
        let mut layouts = self.layouts.clone();
        if let Some(slot) = layouts.iter_mut().find(|s| s.shelved.is_none()) {
            slot.shelved = Some(capture_shelf(self));
        }
        carry_in(&mut layouts, pane, to, anchor, position, || 0)
    }

    /// [`Self::carry`] into the active layout, none of whose panes is
    /// rebuilt: `pane` leaves the shelved layout holding it, is built by
    /// `build` from its record and placed as [`Desk::add_pane`] places a new
    /// pane, its indicators through `rebind`; its view and provenance go with
    /// it. A pane of the active layout moves as [`Desk::move_pane`].
    /// Nothing changes on an error.
    ///
    /// # Errors
    /// As [`Desk::add_pane`] and [`Desk::move_pane`];
    /// [`TreeError::UnknownPane`] for a pane in no layout; `build`'s.
    ///
    /// [`TreeError::UnknownPane`]: crate::tree::TreeError::UnknownPane
    pub fn carry_live(
        &mut self,
        pane: PaneId,
        anchor: Option<PaneId>,
        position: crate::tree::Position,
        mint: impl FnMut() -> u32,
        build: impl FnOnce(&PaneRecord) -> Result<Box<dyn Pane>, crate::PaneLayoutError>,
        rebind: &mut IndicatorRebind<'_>,
    ) -> Result<(), crate::PaneLayoutError> {
        use crate::tree::TreeError;
        let Some((slot, from)) = holding(&self.layouts, pane) else {
            if self.layout.is_empty() {
                return Err(TreeError::UnknownPane(pane).into());
            }
            return self.move_pane(pane, anchor, position, mint);
        };
        let (rest, lifted) = lift(from, pane)?;
        let record = lifted.record.as_ref().ok_or(TreeError::UnknownPane(pane))?;
        let built = build(record)?;
        self.add_pane(pane, &record.kind, anchor, position, mint, |_| built)?;
        self.layouts[slot].shelved = Some(rest);
        self.pane_views.extend(lifted.view.map(|view| (pane, view)));
        self.agent_pane_provenance
            .extend(lifted.turn.map(|turn| (pane, turn)));
        if let Some(grid) = self.layout.as_grid_mut() {
            restore_indicators(grid, std::slice::from_ref(record), rebind);
        }
        Ok(())
    }

    /// Rebind every shelved chart pane in `link` to `symbol` and/or
    /// `timeframe`, as symbol sync spares a frozen pane; a linked pane of
    /// another kind follows its group's chart and binds nothing. Answers the
    /// layouts changed. The active layout's panes are the caller's, which
    /// switches them live.
    pub fn link_fan(
        &mut self,
        link: crate::desk::Link,
        symbol: Option<&taji_brokerage::Subject>,
        timeframe: Option<Timeframe>,
    ) -> Vec<u32> {
        let mut changed = Vec::new();
        for slot in &mut self.layouts {
            let Some(shelf) = slot.shelved.as_mut() else {
                continue;
            };
            let mut moved = false;
            for pane in &mut shelf.panes {
                let Some(view) = shelf.pane_views.get_mut(&pane.pane_id) else {
                    continue;
                };
                if view.link != Some(link)
                    || pane.window.is_some()
                    || pane.kind != PaneKindRecord::Chart
                {
                    continue;
                }
                if let Some(symbol) = symbol.filter(|s| pane.symbol.as_ref() != Some(*s)) {
                    pane.symbol = Some(symbol.clone());
                    view.switched(symbol);
                    moved = true;
                }
                if let Some(tf) = timeframe.filter(|tf| pane.timeframe != Some(*tf)) {
                    pane.timeframe = Some(tf);
                    moved = true;
                }
            }
            if moved {
                changed.push(slot.id);
            }
        }
        changed
    }
}

/// [`Desk::carry`] over `layouts`, every one shelved.
fn carry_in(
    layouts: &mut [LayoutSlot],
    pane: PaneId,
    to: u32,
    anchor: Option<PaneId>,
    position: crate::tree::Position,
    mint: impl FnMut() -> u32,
) -> Result<(), crate::PaneLayoutError> {
    use crate::tree::{self, Tree, TreeError};
    let target = layouts
        .iter()
        .position(|slot| slot.id == to)
        .ok_or(crate::PaneLayoutError::UnknownLayout(to))?;
    let (source, from) = holding(layouts, pane).ok_or(TreeError::UnknownPane(pane))?;
    let kinds: HashMap<u32, PaneKindRecord> = layouts
        .iter()
        .filter_map(|slot| slot.shelved.as_ref())
        .flat_map(|s| s.panes.iter().map(|p| (p.pane_id, p.kind.clone())))
        .collect();
    let least = |id: PaneId| {
        kinds
            .get(&id)
            .map_or_else(|| tree::any_least(id), PaneKindRecord::least)
    };
    if source == target
        && from.popup != Some(pane)
        && let DeskLayoutRecord::Tree(tree) = &from.layout
    {
        let moved = match anchor {
            Some(anchor) => tree::shift(tree, pane, anchor, position, mint, least)?,
            None => tree::shift_place(tree, pane, position, mint, least)?,
        };
        let shelf = layouts[target].shelved.as_mut().expect("shelved");
        shelf.layout = DeskLayoutRecord::Tree(moved);
        settle_chart(shelf);
        return Ok(());
    }
    let (rest, lifted) = lift(from, pane)?;
    let mut into = if source == target {
        rest.clone()
    } else {
        layouts[target]
            .shelved
            .clone()
            .ok_or(crate::PaneLayoutError::UnknownLayout(to))?
    };
    let landed = match (&into.layout, anchor) {
        (DeskLayoutRecord::Tree(tree), Some(anchor)) => {
            tree::split(tree, anchor, pane, position, mint, least)?
        }
        (DeskLayoutRecord::Tree(tree), None) => tree::place(tree, pane, position, mint, least)?,
        (DeskLayoutRecord::Empty, Some(anchor)) => {
            return Err(TreeError::UnknownPane(anchor).into());
        }
        (DeskLayoutRecord::Empty, None) => Tree::single(pane),
    };
    into.layout = DeskLayoutRecord::Tree(landed);
    if let Some(record) = lifted.record {
        into.panes.push(record);
        into.panes.sort_by_key(|p| p.pane_id);
    }
    into.pane_views.extend(lifted.view.map(|view| (pane, view)));
    into.agent_pane_provenance
        .extend(lifted.turn.map(|turn| (pane, turn)));
    settle_chart(&mut into);
    if source != target {
        layouts[source].shelved = Some(rest);
    }
    layouts[target].shelved = Some(into);
    Ok(())
}

/// The slot of the shelved layout holding `pane`, and its shelf.
fn holding(layouts: &[LayoutSlot], pane: PaneId) -> Option<(usize, &ShelvedLayout)> {
    layouts.iter().enumerate().find_map(|(ix, slot)| {
        let shelf = slot.shelved.as_ref()?;
        shelf.pane_ids().contains(&pane).then_some((ix, shelf))
    })
}

/// What leaves a shelf with its pane.
struct Lifted {
    record: Option<PaneRecord>,
    view: Option<crate::desk::PaneView>,
    turn: Option<TurnId>,
}

/// `shelf` without `pane`, out of its tree or its popup, its chart pane
/// re-designated; and what left with it.
fn lift(
    shelf: &ShelvedLayout,
    pane: PaneId,
) -> Result<(ShelvedLayout, Lifted), crate::tree::TreeError> {
    let mut rest = shelf.clone();
    if rest.popup == Some(pane) {
        rest.popup = None;
    } else if let DeskLayoutRecord::Tree(tree) = &rest.layout {
        rest.layout =
            crate::tree::take(tree, pane)?.map_or(DeskLayoutRecord::Empty, DeskLayoutRecord::Tree);
    }
    let lifted = Lifted {
        record: (rest.panes.iter().position(|p| p.pane_id == pane)).map(|ix| rest.panes.remove(ix)),
        view: rest.pane_views.remove(&pane),
        turn: rest.agent_pane_provenance.remove(&pane),
    };
    settle_chart(&mut rest);
    Ok((rest, lifted))
}

/// A shelf's chart pane names one of its chart panes: the focused one, else
/// the one it names, else the first in slot order, else a chart popup, else
/// none (`Desk::settle`).
fn settle_chart(shelf: &mut ShelvedLayout) {
    let chart = |id: u32| {
        shelf
            .panes
            .iter()
            .any(|p| p.pane_id == id && p.kind == PaneKindRecord::Chart)
    };
    let focused = match &shelf.layout {
        DeskLayoutRecord::Tree(tree) => Some(tree.focused).filter(|&id| chart(id)),
        DeskLayoutRecord::Empty => None,
    };
    if focused.is_some() {
        shelf.chart_pane_id = focused;
        return;
    }
    if shelf.chart_pane_id.is_some_and(&chart) {
        return;
    }
    shelf.chart_pane_id = shelf.pane_ids().into_iter().find(|&id| chart(id));
}

/// The layout a record names over the caller's `panes`, its indicators
/// rebound, and its chart pane id when that names a pane of it.
fn restore_layout(
    record: &DeskLayoutRecord,
    popup: Option<u32>,
    pane_records: &[PaneRecord],
    chart_pane_id: Option<u32>,
    panes: HashMap<u32, Box<dyn Pane>>,
    rebind: &mut IndicatorRebind<'_>,
) -> Result<(DeskLayout, Option<PaneId>), RestoreError> {
    let tree = match record {
        DeskLayoutRecord::Tree(tree) if !tree.is_valid() => return Err(RestoreError::InvalidTree),
        DeskLayoutRecord::Tree(tree) => Some(tree.clone()),
        DeskLayoutRecord::Empty => None,
    };
    let mut layout_ids: Vec<PaneId> = tree.as_ref().map_or_else(Vec::new, Tree::panes);
    layout_ids.extend(popup);
    let layout_ids: std::collections::HashSet<PaneId> = layout_ids.into_iter().collect();
    let map_ids: std::collections::HashSet<PaneId> = panes.keys().copied().collect();
    if layout_ids != map_ids {
        let mut layout_only: Vec<PaneId> = layout_ids.difference(&map_ids).copied().collect();
        let mut map_only: Vec<PaneId> = map_ids.difference(&layout_ids).copied().collect();
        layout_only.sort_unstable();
        map_only.sort_unstable();
        return Err(RestoreError::PaneSetMismatch {
            layout_only,
            map_only,
        });
    }

    let layout = if layout_ids.is_empty() {
        DeskLayout::Empty
    } else {
        let mut pane_layout = PaneLayout::from_parts(panes, tree, popup);
        restore_indicators(&mut pane_layout, pane_records, rebind);
        DeskLayout::Grid(pane_layout)
    };

    // ── chart_pane_id liveness: the kernel `.expect()`s a ──────────────
    // live chart pane through this id, and a stale referent freezes the
    // add-column path. Warn-and-clear rather than restore
    // a pointer into nothing; the rest of the desk restores intact.
    let primary = match chart_pane_id {
        Some(id) if !layout_ids.contains(&id) => {
            log::warn!(
                "restore: chart_pane_id {id} is not a pane in the restored layout — \
                 clearing it (dangling id would degrade redraw; add-column freeze class)"
            );
            None
        }
        other => other,
    };
    Ok((layout, primary))
}

/// Rebuild the per-symbol annotation map. One fresh
/// [`AnnotationSet`](taji_chart_objects::AnnotationSet) per symbol; each
/// deserialized [`Annotation`] is `add`ed id-preserving. A duplicate id within a
/// symbol's payload is corrupt data — skip + `log::warn!`, never boot failure.
/// The undo stack starts empty by design.
fn restore_annotations(
    records: &BTreeMap<String, Vec<Annotation>>,
) -> HashMap<Subject, taji_chart_objects::AnnotationSet> {
    let mut out: HashMap<Subject, taji_chart_objects::AnnotationSet> = HashMap::new();
    for (symbol, anns) in records {
        let Ok(key) = symbol.parse::<Subject>() else {
            log::warn!("restore: skipping the annotations of {symbol}: no item");
            continue;
        };
        let mut set = taji_chart_objects::AnnotationSet::new(key.clone());
        for ann in anns {
            let id = ann.id.0;
            if let Err(err) = set.state.add(Box::new(ann.clone())) {
                log::warn!(
                    "restore: skipping annotation {id} for symbol {symbol} \
                     (corrupt payload — duplicate id): {err}"
                );
            }
        }
        out.insert(key, set);
    }
    out
}

/// Rebind and re-attach each pane's indicators. For each [`PaneRecord`], look up
/// the inserted pane, downcast to [`ChartPane`], and for each indicator entry
/// call `rebind`. `Some(obj)` → re-apply the record's `z_index`/`visible`/`locked`
/// (the record is the source of truth) then `add` into the pane's engine
/// `ChartObjectState`; `None` → drop + `log::warn!`. A duplicate object id
/// on `add` is likewise skipped + warned. Non-chart panes carry no indicators
/// and are skipped (matching capture).
fn restore_indicators(
    layout: &mut PaneLayout,
    panes: &[PaneRecord],
    rebind: &mut IndicatorRebind<'_>,
) {
    for pane_record in panes {
        if pane_record.indicators.is_empty() {
            continue;
        }
        let Some(chart_pane) = layout.chart_pane_mut(pane_record.pane_id) else {
            // Caller built a non-chart pane for an id that captured indicators,
            // or the id is absent — both are caller bugs the pane-set check
            // could not see (kind mismatch). Degrade: warn + skip its indicators.
            log::warn!(
                "restore: pane {} has persisted indicators but is not a live ChartPane; \
                 dropping its indicators",
                pane_record.pane_id
            );
            continue;
        };
        // `engine_mut(DATA)` bumps the pane version so the next encode re-runs
        // with the re-attached objects; `chart_objects_mut` is the in-place
        // mutable seam (`taji-chart/src/engine.rs:871`).
        let mut engine = chart_pane.engine_mut(DirtyReasons::DATA);
        let state = engine.chart_objects_mut();
        for ind in &pane_record.indicators {
            let Some(mut obj) = rebind(ind) else {
                log::warn!(
                    "restore: indicator {} ({}) could not be rebound — \
                     dropping the binding (catalog/host miss)",
                    ind.id.0,
                    ind.snapshot.definition,
                );
                continue;
            };
            // The record is the source of truth for the render gates — re-apply
            // them so a rebinder that built with defaults still lands persisted
            // state (the trait setters are no-ops on objects that don't carry
            // the field, so this is safe across object kinds).
            obj.set_z_index(ind.z_index);
            obj.set_visible(ind.visible);
            obj.set_locked(ind.locked);
            let id = ind.id.0;
            if let Err(err) = state.add(obj) {
                log::warn!(
                    "restore: skipping indicator {id} on pane {} \
                     (corrupt payload — duplicate id): {err}",
                    pane_record.pane_id
                );
            }
        }
    }
}

// ─── Pane view capture (the wire's `chart/view`) ────────────────────────────

/// Capture every chart pane's **view state** — binding + visible time window
/// — as [`PaneViewSnapshot`]s, the live viewport the wire's `chart/view` node
/// reads.
///
/// Non-chart panes are skipped (no binding/viewport). Output is
/// `PaneId`-sorted for determinism. The window is bare UTC seconds from the
/// edge bars — no price extents, which the reader re-derives from data.
#[must_use]
pub fn capture_pane_view_snapshots(desk: &Desk) -> Vec<PaneViewSnapshot> {
    let mut snapshots: Vec<PaneViewSnapshot> = desk
        .layout
        .as_grid()
        .into_iter()
        .flat_map(PaneLayout::panes_iter)
        .filter_map(|(id, pane)| {
            let cp = pane.as_any().downcast_ref::<ChartPane>()?;
            let engine = cp.engine_ref();
            let binding = cp.binding();
            Some(PaneViewSnapshot {
                pane_id: id,
                symbol: binding.symbol.clone(),
                timeframe: binding.timeframe,
                // The frozen historical window is binding identity — restore
                // must rebind frozen analogs faithfully, not un-freeze them.
                window: binding.window,
                window_label: binding.window_label.clone(),
                visible_range: visible_window_utc(&engine),
            })
        })
        .collect();
    snapshots.sort_by_key(|snapshot| snapshot.pane_id);
    snapshots
}

/// The visible window's edge-bar UTC seconds ([`ChartEngine::window_bars`]).
/// `None` when no bar is in view.
fn visible_window_utc(engine: &ChartEngine) -> Option<VisibleRangeSnapshot> {
    let (start, end) = engine.window_bars()?;
    let bars = engine.bars();
    Some(VisibleRangeSnapshot {
        start_utc: bars[start].time,
        end_utc: bars[end].time,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{Desk, Link};

    fn item(symbol: &str) -> taji_brokerage::Subject {
        format!("equity:{symbol}").parse().unwrap()
    }
    use crate::pane_layout::PaneLayout;
    use crate::tree::{self, Preset};
    use std::sync::atomic::{AtomicU64, Ordering};
    use taji_chart::{ChartBinding, ChartEngine, ChartPane, DirtyReasons, Pane, PaneEvent, PaneId};
    use taji_chart_objects::{
        Anchor, Annotation, AnnotationScope, AnnotationSet, AnnotationStyle, ChartAabb,
        ChartCommand, ChartObject, ChartObjectSnapshot, ChartObjectSource, DeskId, LineStyle,
        ObjectId, ObjectOwner, TurnId,
    };
    use taji_types::{HistoricalWindow, OHLCV, Timeframe};
    use uuid::Uuid;

    // ── Fixtures ─────────────────────────────────────────────────────────

    /// Deterministic id minter for fixtures — fixed UUID v7 bytes so the golden
    /// fixture is byte-stable across runs (real `ObjectId::new()` is time-based).
    fn fixed_uuid(n: u8) -> Uuid {
        let mut bytes = [0u8; 16];
        bytes[15] = n;
        // Force the v7 version/variant nibbles so it's a well-formed UUID; the
        // exact value is irrelevant for a fixture, only stability matters.
        bytes[6] = 0x70 | (bytes[6] & 0x0f);
        bytes[8] = 0x80 | (bytes[8] & 0x3f);
        Uuid::from_bytes(bytes)
    }

    fn user_source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId(fixed_uuid(0xAA)),
            model: None,
            turn_id: None,
        }
    }

    fn solid_style() -> AnnotationStyle {
        AnnotationStyle {
            color: 0xFF_33_AA_FF,
            width: 2.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        }
    }

    /// A minimal `ChartObject` standing in for a real indicator binding —
    /// this leaf test deliberately does not depend on `taji-indicators-host`.
    #[derive(Debug)]
    struct StubIndicator {
        id: ObjectId,
        source: ChartObjectSource,
        visible: bool,
        locked: bool,
        z_index: i16,
        definition: String,
        params: serde_json::Value,
    }

    impl ChartObject for StubIndicator {
        fn id(&self) -> ObjectId {
            self.id
        }
        fn source(&self) -> &ChartObjectSource {
            &self.source
        }
        fn aabb(&self) -> ChartAabb {
            ChartAabb {
                time_min: 0.0,
                time_max: 1.0,
                price_min: 0.0,
                price_max: 1.0,
            }
        }
        fn snapshot(&self) -> ChartObjectSnapshot {
            ChartObjectSnapshot {
                id: self.id,
                source: self.source.clone(),
                z_index: self.z_index,
                visible: self.visible,
                locked: self.locked,
                aabb: self.aabb(),
                kind_payload: ChartObjectSnapshotPayload::Indicator(IndicatorBindingSnapshot {
                    definition: self.definition.clone(),
                    params: self.params.clone(),
                }),
            }
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    /// Non-chart pane — must be SKIPPED by capture.
    struct StubPane {
        id: PaneId,
        version: AtomicU64,
    }
    impl StubPane {
        fn new(id: PaneId) -> Self {
            Self {
                id,
                version: AtomicU64::new(1),
            }
        }
    }
    impl Pane for StubPane {
        fn id(&self) -> PaneId {
            self.id
        }
        fn version(&self) -> u64 {
            self.version.load(Ordering::Acquire)
        }
        fn handle_event(&mut self, _event: &PaneEvent) -> DirtyReasons {
            DirtyReasons::empty()
        }
        fn subscribes_to(&self, _event: &PaneEvent) -> bool {
            false
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    fn daily_bars(n: i64) -> Vec<OHLCV> {
        (0..n)
            .map(|i| {
                let p = rust_decimal::Decimal::from(100 + i);
                OHLCV {
                    time: 1_700_000_000 + i * 86_400,
                    open: p,
                    high: p + rust_decimal::Decimal::ONE,
                    low: p - rust_decimal::Decimal::ONE,
                    close: p + rust_decimal::Decimal::new(5, 1),
                    volume: rust_decimal::Decimal::from(1_000),
                    vwap: None,
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    /// `preset` over `ids`, split ids from `first_split`.
    fn laid(preset: Preset, ids: &[PaneId], first_split: u32) -> Tree {
        let mut next = first_split - 1;
        tree::preset(preset, ids, || {
            next += 1;
            next
        })
    }

    /// A representative `LayoutRecord` for the golden fixture + round-trip:
    /// two columns (split 3), 2 panes (chart live, chart frozen), 2
    /// annotations across 2 symbols, 1 indicator. Built directly (NOT via the
    /// encoder under test) with f32 values exactly representable in JSON
    /// (0.5 / 0.25) to avoid float-format flake.
    fn representative_record() -> LayoutRecord {
        let mut annotations: BTreeMap<String, Vec<Annotation>> = BTreeMap::new();
        // Two symbols, one annotation each — deterministic ids.
        let mut nvda = Annotation::horizontal(
            150.0,
            solid_style(),
            AnnotationScope::Desk,
            ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(fixed_uuid(0xAA)),
                model: None,
                turn_id: None,
            },
        );
        nvda.id = ObjectId::from_uuid(fixed_uuid(0x01));
        nvda.label = Some("support".into());
        let mut rklb = Annotation::horizontal(
            42.0,
            solid_style(),
            AnnotationScope::Global,
            ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(fixed_uuid(0xAA)),
                model: None,
                turn_id: None,
            },
        );
        rklb.id = ObjectId::from_uuid(fixed_uuid(0x02));
        annotations.insert("equity:NVDA".to_string(), vec![nvda]);
        annotations.insert("equity:RKLB".to_string(), vec![rklb]);

        let mut provenance: BTreeMap<u32, TurnId> = BTreeMap::new();
        provenance.insert(2, TurnId(fixed_uuid(0xBB)));

        LayoutRecord {
            layout: DeskLayoutRecord::Tree(laid(Preset::TwoCol, &[1, 2], 3)),
            popup: None,
            panes: vec![
                PaneRecord {
                    pane_id: 1,
                    kind: PaneKindRecord::Chart,
                    props: serde_json::Value::Null,
                    symbol: Some(item("RKLB")),
                    timeframe: Some(Timeframe::FiveMinute),
                    window: None,
                    window_label: None,
                    visible_range: None,
                    indicators: vec![IndicatorRecord {
                        id: ObjectId::from_uuid(fixed_uuid(0x03)),
                        snapshot: IndicatorBindingSnapshot {
                            definition: "sma@1".to_string(),
                            params: serde_json::json!({ "period": 20 }),
                        },
                        z_index: 0,
                        visible: true,
                        locked: false,
                    }],
                },
                PaneRecord {
                    pane_id: 2,
                    kind: PaneKindRecord::Chart,
                    props: serde_json::Value::Null,
                    symbol: Some(item("NVDA")),
                    timeframe: Some(Timeframe::Daily),
                    window: Some(HistoricalWindow::new(1_700_000_000, 1_700_864_000)),
                    window_label: Some("+1.3% in 80 bars".into()),
                    visible_range: Some(VisibleRangeRecord {
                        start_utc: 1_700_000_000,
                        end_utc: 1_700_864_000,
                    }),
                    indicators: vec![],
                },
            ],
            annotations,
            agent_pane_provenance: provenance,
            chart_pane_id: Some(1),
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: vec![crate::answers::Answer {
                pane_id: 4,
                kind: PaneKindRecord::Plugin("taji.card".into()),
                props: serde_json::json!({ "study": "s1" }),
                chat: Some("c1".into()),
                at_utc: 1_700_000_000,
                last_focus_utc: 1_700_000_060,
                focus_seq: 1,
                lease: Some(crate::answers::Lease {
                    chart: 1,
                    symbol: None,
                    layers: vec![crate::answers::LeaseLayer {
                        definition: "taji.path_bands".into(),
                        params: serde_json::json!({ "study": "s1" }),
                    }],
                }),
                redrawn: 0,
                unread: None,
            }],
        }
    }

    /// [`representative_record`] as schema 14 wrote it: no answers, no props.
    const V14: &str = r#"{"layout":{"kind":"tree","value":{"root":{"split":{"id":3,"dir":"row","at":12,"a":{"stack":{"panes":[1],"active":1}},"b":{"stack":{"panes":[2],"active":2}}}},"focused":1}},"popup":null,"panes":[{"paneId":1,"kind":"chart","symbol":"equity:RKLB","timeframe":"5m","window":null,"windowLabel":null,"visibleRange":null,"indicators":[{"id":"00000000-0000-7000-8000-000000000003","snapshot":{"definition":"sma@1","params":{"period":20}},"zIndex":0,"visible":true,"locked":false}]},{"paneId":2,"kind":"chart","symbol":"equity:NVDA","timeframe":"D","window":{"start_utc":1700000000,"end_utc":1700864000},"windowLabel":"+1.3% in 80 bars","visibleRange":{"startUtc":1700000000,"endUtc":1700864000},"indicators":[]}],"annotations":{"equity:NVDA":[{"id":"00000000-0000-7000-8000-000000000001","primitive":{"kind":"horizontal","payload":{"anchor":{"kind":"price_only","price":150.0}}},"label":"support","style":{"color":4281576191,"width":2.0,"line_style":"solid","opacity":1.0},"scope":{"kind":"desk"},"visible":true,"locked":false,"z_index":0,"source":{"owner":"user","desk_id":"00000000-0000-7000-8000-0000000000aa"}}],"equity:RKLB":[{"id":"00000000-0000-7000-8000-000000000002","primitive":{"kind":"horizontal","payload":{"anchor":{"kind":"price_only","price":42.0}}},"label":null,"style":{"color":4281576191,"width":2.0,"line_style":"solid","opacity":1.0},"scope":{"kind":"global"},"visible":true,"locked":false,"z_index":0,"source":{"owner":"user","desk_id":"00000000-0000-7000-8000-0000000000aa"}}]},"agentPaneProvenance":{"2":"00000000-0000-7000-8000-0000000000bb"},"chartPaneId":1,"sync":{"symbol":false,"interval":false,"crosshair":true,"time":false,"date_range":false},"layouts":[{"id":1,"name":"Layout 1"}]}"#;

    // ── (a) Golden fixture — hand-pinned JSON, byte-for-byte ─────────────

    #[test]
    fn golden_fixture_encodes_byte_for_byte() {
        // Hand-pinned wire bytes. If this assertion fails, the LayoutRecord
        // shape changed: bump the version AND re-pin below.
        let expected = r#"{"layout":{"kind":"tree","value":{"root":{"split":{"id":3,"dir":"row","at":12,"a":{"stack":{"panes":[1],"active":1}},"b":{"stack":{"panes":[2],"active":2}}}},"focused":1}},"popup":null,"panes":[{"paneId":1,"kind":"chart","symbol":"equity:RKLB","timeframe":"5m","window":null,"windowLabel":null,"visibleRange":null,"indicators":[{"id":"00000000-0000-7000-8000-000000000003","snapshot":{"definition":"sma@1","params":{"period":20}},"zIndex":0,"visible":true,"locked":false}]},{"paneId":2,"kind":"chart","symbol":"equity:NVDA","timeframe":"D","window":{"start_utc":1700000000,"end_utc":1700864000},"windowLabel":"+1.3% in 80 bars","visibleRange":{"startUtc":1700000000,"endUtc":1700864000},"indicators":[]}],"annotations":{"equity:NVDA":[{"id":"00000000-0000-7000-8000-000000000001","primitive":{"kind":"horizontal","payload":{"anchor":{"kind":"price_only","price":150.0}}},"label":"support","style":{"color":4281576191,"width":2.0,"line_style":"solid","opacity":1.0},"scope":{"kind":"desk"},"visible":true,"locked":false,"z_index":0,"source":{"owner":"user","desk_id":"00000000-0000-7000-8000-0000000000aa"}}],"equity:RKLB":[{"id":"00000000-0000-7000-8000-000000000002","primitive":{"kind":"horizontal","payload":{"anchor":{"kind":"price_only","price":42.0}}},"label":null,"style":{"color":4281576191,"width":2.0,"line_style":"solid","opacity":1.0},"scope":{"kind":"global"},"visible":true,"locked":false,"z_index":0,"source":{"owner":"user","desk_id":"00000000-0000-7000-8000-0000000000aa"}}]},"agentPaneProvenance":{"2":"00000000-0000-7000-8000-0000000000bb"},"chartPaneId":1,"sync":{"symbol":false,"interval":false,"crosshair":true,"time":false,"date_range":false},"layouts":[{"id":1,"name":"Layout 1"}],"answers":[{"paneId":4,"kind":"taji.card","props":{"study":"s1"},"chat":"c1","atUtc":1700000000,"lastFocusUtc":1700000060,"focusSeq":1,"lease":{"chart":1,"layers":[{"definition":"taji.path_bands","params":{"study":"s1"}}]}}]}"#;
        assert_eq!(encode(&representative_record()), expected);
    }

    // ── (b) Round-trip ──────────────────────────────────────────────────

    #[test]
    fn a_v14_record_loads_with_no_answers_and_null_props() {
        let back = decode(14, V14).expect("a v14 record reads as the current shape");
        assert!(back.answers.is_empty());
        assert!(back.panes.iter().all(|p| p.props.is_null()));
        let current = LayoutRecord {
            answers: Vec::new(),
            ..representative_record()
        };
        assert_eq!(back, current);
    }

    #[test]
    fn round_trip_decode_encode_identity() {
        let record = representative_record();
        let json = encode(&record);
        let back = decode(LAYOUT_SCHEMA_VERSION, &json).expect("decode v1");
        assert_eq!(record, back);
    }

    #[test]
    fn a_single_pane_record_with_a_popup_round_trips() {
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Tree(Tree::single(1)),
            popup: Some(2),
            panes: vec![],
            annotations: BTreeMap::new(),
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: None,
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: Vec::new(),
        };
        let back = decode(LAYOUT_SCHEMA_VERSION, &encode(&record)).expect("decode");
        assert_eq!(record, back);
    }

    /// An [`DeskLayoutRecord::Empty`] desk round-trips as `Empty` — the
    /// bare-desk round-trip contract. No panes,
    /// no layout topology.
    #[test]
    fn empty_layout_record_round_trips() {
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Empty,
            popup: None,
            panes: vec![],
            annotations: BTreeMap::new(),
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: None,
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: Vec::new(),
        };
        let back = decode(LAYOUT_SCHEMA_VERSION, &encode(&record)).expect("decode");
        assert_eq!(record, back);
        assert!(matches!(back.layout, DeskLayoutRecord::Empty));
    }

    // ── (c) NewerSchema rejection ────────────────────────────────────────

    #[test]
    fn decode_rejects_newer_schema() {
        let json = encode(&representative_record());
        let err = decode(LAYOUT_SCHEMA_VERSION + 1, &json)
            .expect_err("a newer schema version must be rejected");
        match err {
            PersistDecodeError::NewerSchema { found, known } => {
                assert_eq!(found, LAYOUT_SCHEMA_VERSION + 1);
                assert_eq!(known, LAYOUT_SCHEMA_VERSION);
            }
            other => panic!("expected NewerSchema, got {other:?}"),
        }
    }

    #[test]
    fn decode_rejects_malformed_json() {
        let err = decode(LAYOUT_SCHEMA_VERSION, "{ not json")
            .expect_err("malformed payload must be a typed error, not a panic");
        assert!(matches!(err, PersistDecodeError::Malformed(_)));
    }

    /// A field with a sensible empty value may be absent, in the desk's layout
    /// and a shelved one alike.
    #[test]
    fn a_record_without_its_empty_fields_reads_them_as_empty() {
        let bare = r#"{"layout":{"kind":"empty"},"panes":[]}"#;
        let shelved =
            r#"{"id":2,"name":"Layout 2","shelved":{"layout":{"kind":"empty"},"panes":[]}}"#;
        let record = format!(r#"{{"layout":{{"kind":"empty"}},"panes":[],"layouts":[{shelved}]}}"#);
        for json in [bare, &record] {
            let back = decode(LAYOUT_SCHEMA_VERSION, json).expect("the empty fields may be absent");
            assert!(back.annotations.is_empty());
            assert!(back.agent_pane_provenance.is_empty());
            assert_eq!(back.chart_pane_id, None);
        }
    }

    #[test]
    fn decode_a_grid_layout_is_malformed() {
        let grid_json = r#"{"layout":{"kind":"grid","value":{"columns":[{"width":{"kind":"proportion","value":1.0},"tiles":[{"paneId":1,"heightFrac":1.0}],"activeTileIdx":0}],"focusedColumn":0}},"panes":[],"annotations":{},"agentPaneProvenance":{},"chartPaneId":null}"#;
        let err = decode(12, grid_json).expect_err("a grid layout is not a record");
        assert!(matches!(err, PersistDecodeError::Malformed(_)));
    }

    // ── (d) Capture over a real Desk ───────────────────────────────────

    fn insert_chart(
        layout: &mut PaneLayout,
        id: PaneId,
        symbol: &str,
        tf: Timeframe,
        engine: ChartEngine,
    ) {
        let symbol = symbol.to_string();
        layout.insert_pane_with(id, move |id| {
            Box::new(ChartPane::new(
                id,
                engine,
                ChartBinding::new(item(&symbol), tf),
            ))
        });
    }

    fn add_annotation(set: &mut AnnotationSet, ann: Annotation) {
        ChartCommand::AddAnnotation { annotation: ann }
            .apply(&mut set.state, None)
            .expect("AddAnnotation apply succeeds on a fresh id");
    }

    #[test]
    fn capture_real_desk_topology_bindings_annotations_indicators() {
        // Two chart panes + one stub pane (the stub must be skipped).
        let mut engine1 = ChartEngine::new(800.0, 600.0);
        engine1
            .chart_objects_mut()
            .add(Box::new(StubIndicator {
                id: ObjectId::new(),
                source: user_source(),
                visible: true,
                locked: false,
                z_index: 3,
                definition: "ema@1".to_string(),
                params: serde_json::json!({ "period": 9 }),
            }))
            .expect("add indicator");

        let mut layout = PaneLayout::create();
        insert_chart(&mut layout, 1, "RKLB", Timeframe::FiveMinute, engine1);
        insert_chart(
            &mut layout,
            2,
            "NVDA",
            Timeframe::Daily,
            ChartEngine::new(800.0, 600.0),
        );
        layout.insert_pane_with(3, |id| Box::new(StubPane::new(id)));

        // 1 | (2 over 3), focused on 3.
        let installed = tree::focus(&laid(Preset::LeftMajorRightStacked, &[1, 2, 3], 10), 3)
            .expect("3 is a pane");
        layout
            .set_workspace_layout(installed.clone())
            .expect("the tree references only live panes");

        let mut desk = Desk::new(layout);

        // Annotations across two symbols.
        let mut rklb_set = AnnotationSet::new(item("RKLB"));
        let mut a =
            Annotation::horizontal(150.0, solid_style(), AnnotationScope::Desk, user_source());
        a.label = Some("support".into());
        add_annotation(&mut rklb_set, a);
        desk.annotations.insert(item("RKLB"), rklb_set);

        let mut nvda_set = AnnotationSet::new(item("NVDA"));
        add_annotation(
            &mut nvda_set,
            Annotation::trendline(
                Anchor::TimePrice {
                    time: 1_000.0,
                    price: 10.0,
                },
                Anchor::TimePrice {
                    time: 2_000.0,
                    price: 20.0,
                },
                false,
                true,
                solid_style(),
                AnnotationScope::Global,
                user_source(),
            ),
        );
        desk.annotations.insert(item("NVDA"), nvda_set);

        desk.primary_chart_pane_id = Some(1);
        desk.agent_pane_provenance
            .insert(2, TurnId(fixed_uuid(0xCC)));

        let (meta, record) = capture(&desk);

        // Metadata columns.
        assert_eq!(meta.id, desk.id);
        assert_eq!(meta.name, None);

        // Layout topology is the installed tree exactly.
        assert_eq!(record.layout, DeskLayoutRecord::Tree(installed));
        assert_eq!(record.popup, None);

        // Panes captured, sorted, stub skipped (the stub appears in the tree
        // above — topology persists every pane — but gets no PaneRecord).
        assert_eq!(record.panes.len(), 2, "stub pane skipped");
        assert_eq!(record.panes[0].pane_id, 1, "pane_id-sorted");
        assert_eq!(record.panes[1].pane_id, 2);

        // Bindings.
        assert_eq!(record.panes[0].symbol, Some(item("RKLB")));
        assert_eq!(record.panes[0].timeframe, Some(Timeframe::FiveMinute));
        assert_eq!(record.panes[0].kind, PaneKindRecord::Chart);
        assert_eq!(record.panes[1].symbol, Some(item("NVDA")));
        assert_eq!(record.panes[1].timeframe, Some(Timeframe::Daily));

        // Indicators: pane 1 has one (z=3, visible, unlocked); pane 2 none.
        assert_eq!(record.panes[0].indicators.len(), 1);
        assert_eq!(record.panes[0].indicators[0].z_index, 3);
        assert!(record.panes[0].indicators[0].visible);
        assert!(!record.panes[0].indicators[0].locked);
        assert_eq!(record.panes[0].indicators[0].snapshot.definition, "ema@1");
        assert!(record.panes[1].indicators.is_empty());

        // Annotations: two symbols, one each.
        assert_eq!(record.annotations.len(), 2);
        assert_eq!(record.annotations["equity:RKLB"].len(), 1);
        assert_eq!(
            record.annotations["equity:RKLB"][0].label.as_deref(),
            Some("support")
        );
        assert_eq!(record.annotations["equity:NVDA"].len(), 1);

        // Provenance + flags.
        assert_eq!(record.agent_pane_provenance.len(), 1);
        assert_eq!(
            record.agent_pane_provenance.get(&2),
            Some(&TurnId(fixed_uuid(0xCC)))
        );
        assert_eq!(record.chart_pane_id, Some(1));
        assert!(record.sync.crosshair);

        // The captured record round-trips.
        let back = decode(LAYOUT_SCHEMA_VERSION, &encode(&record)).expect("decode");
        assert_eq!(record, back);
    }

    #[test]
    fn indicator_sort_is_total_same_definition_same_z_orders_by_params() {
        // Two bindings of the SAME indicator (same definition) at the SAME z_index
        // — only params differ (the SMA(20) + SMA(50) shape). Without the
        // params tiebreak their relative order would inherit nondeterministic
        // `HashMap` iteration order: a latent golden-fixture flake.
        let mut engine = ChartEngine::new(800.0, 600.0);
        for period in [50, 20] {
            engine
                .chart_objects_mut()
                .add(Box::new(StubIndicator {
                    id: ObjectId::new(),
                    source: user_source(),
                    visible: true,
                    locked: false,
                    z_index: 0,
                    definition: "sma@1".to_string(),
                    params: serde_json::json!({ "period": period }),
                }))
                .expect("add indicator");
        }
        let mut layout = PaneLayout::create();
        insert_chart(&mut layout, 1, "RKLB", Timeframe::FiveMinute, engine);
        let desk = Desk::new(layout);

        let (_, first) = capture(&desk);
        let (_, second) = capture(&desk);

        // Total order: the params-string tiebreak puts period 20 before 50
        // ("{\"period\":20}" < "{\"period\":50}").
        let inds = &first.panes[0].indicators;
        assert_eq!(inds.len(), 2);
        assert_eq!(inds[0].snapshot.params, serde_json::json!({ "period": 20 }));
        assert_eq!(inds[1].snapshot.params, serde_json::json!({ "period": 50 }));
        // Stable across capture calls.
        assert_eq!(first, second);
    }

    // ── (e) Frozen-vs-live visible_range rule ────────────────────────────

    #[test]
    fn visible_range_captured_only_for_frozen_panes() {
        // Live pane WITH bars + a fitted viewport → visible_range still NOT
        // captured (live panes re-anchor on restore).
        let mut live_engine = ChartEngine::new(800.0, 600.0);
        live_engine.set_data(daily_bars(50));
        let mut layout = PaneLayout::create();
        insert_chart(&mut layout, 1, "RKLB", Timeframe::Daily, live_engine);

        // Frozen pane WITH bars → visible_range IS captured.
        let mut frozen_engine = ChartEngine::new(800.0, 600.0);
        frozen_engine.set_data(daily_bars(50));
        let window = HistoricalWindow::new(1_700_000_000, 1_700_000_000 + 49 * 86_400);
        layout.insert_pane_with(2, move |id| {
            Box::new(ChartPane::new(
                id,
                frozen_engine,
                ChartBinding::frozen(
                    item("NVDA"),
                    Timeframe::Daily,
                    window,
                    Some("evidence".into()),
                ),
            ))
        });

        let desk = Desk::new(layout);
        let (_meta, record) = capture(&desk);

        let live = record.panes.iter().find(|p| p.pane_id == 1).unwrap();
        assert!(live.window.is_none(), "pane 1 is a live binding");
        assert!(
            live.visible_range.is_none(),
            "live pane viewport must NOT be persisted (re-anchors via reveal matrix)"
        );

        let frozen = record.panes.iter().find(|p| p.pane_id == 2).unwrap();
        assert!(frozen.window.is_some(), "pane 2 is frozen");
        assert_eq!(frozen.window_label.as_deref(), Some("evidence"));
        assert!(
            frozen.visible_range.is_some(),
            "frozen evidence pane viewport must be persisted verbatim"
        );
        let vr = frozen.visible_range.unwrap();
        assert!(vr.start_utc <= vr.end_utc);
    }

    // ── Restore — the `from_record` family ─────────────────────────────

    use crate::desk::Desks;
    use std::collections::HashMap;

    /// Build the caller-supplied pane map from a [`LayoutRecord`]'s `PaneRecord`s
    /// — this mirrors what the caller does at boot:
    /// it dispatches on `kind`, building a `ChartPane` (fresh `ChartEngine` +
    /// frozen-or-live `ChartBinding`) for each `Chart` record, keyed by the
    /// restored `pane_id`. Indicators are
    /// NOT built here — `from_record` rebuilds them via the rebind closure.
    fn panes_from_record(record: &LayoutRecord) -> HashMap<u32, Box<dyn Pane>> {
        panes_from(&record.panes)
    }

    fn panes_from(records: &[PaneRecord]) -> HashMap<u32, Box<dyn Pane>> {
        records
            .iter()
            .map(|pr| {
                let pane: Box<dyn Pane> = match &pr.kind {
                    PaneKindRecord::Chart => {
                        let symbol = pr.symbol.clone().expect("chart record carries a symbol");
                        let timeframe = pr.timeframe.expect("chart record carries a timeframe");
                        let binding = match (pr.window, pr.window_label.clone()) {
                            (Some(window), label) => {
                                ChartBinding::frozen(symbol, timeframe, window, label)
                            }
                            (None, _) => ChartBinding::new(symbol, timeframe),
                        };
                        Box::new(ChartPane::new(
                            pr.pane_id,
                            ChartEngine::new(800.0, 600.0),
                            binding,
                        ))
                    }
                    kind => Box::new(KindPane {
                        id: pr.pane_id,
                        kind: kind.clone(),
                        props: pr.props.clone(),
                        unread: None,
                    }),
                };
                (pr.pane_id, pane)
            })
            .collect()
    }

    /// A rebind closure that faithfully rebuilds a [`StubIndicator`] from a
    /// persisted [`IndicatorRecord`] — id + definition + params + render gates all
    /// preserved. The stand-in for the caller's `IndicatorRegistry::get_or_build`
    /// closure; capturing the rebuilt object must reproduce the original record.
    fn stub_rebind(ind: &IndicatorRecord) -> Option<Box<dyn ChartObject>> {
        Some(Box::new(StubIndicator {
            id: ind.id,
            source: user_source(),
            visible: ind.visible,
            locked: ind.locked,
            z_index: ind.z_index,
            definition: ind.snapshot.definition.clone(),
            params: ind.snapshot.params.clone(),
        }))
    }

    /// Build a representative live [`Desk`] (NOT via `representative_record`)
    /// to exercise capture → restore → capture over a real multi-column
    /// topology: pane 1 (one indicator) left of pane 2 (frozen) over pane 5
    /// (live), focused on 5, splits 6 and 7. Annotations across two symbols.
    /// Pane ids are intentionally sparse (1, 2, 5) so the `next_pane_id = max+1`
    /// test sees a gap.
    fn representative_desk() -> Desk {
        let mut engine1 = ChartEngine::new(800.0, 600.0);
        engine1
            .chart_objects_mut()
            .add(Box::new(StubIndicator {
                id: ObjectId::from_uuid(fixed_uuid(0x30)),
                source: user_source(),
                visible: true,
                locked: false,
                z_index: 3,
                definition: "ema@1".to_string(),
                params: serde_json::json!({ "period": 9 }),
            }))
            .expect("add indicator");

        let mut layout = PaneLayout::create();
        insert_chart(&mut layout, 1, "RKLB", Timeframe::FiveMinute, engine1);

        let window = HistoricalWindow::new(1_700_000_000, 1_700_864_000);
        layout.insert_pane_with(2, move |id| {
            Box::new(ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                ChartBinding::frozen(
                    item("NVDA"),
                    Timeframe::Daily,
                    window,
                    Some("evidence".into()),
                ),
            ))
        });
        insert_chart(
            &mut layout,
            5,
            "AAPL",
            Timeframe::OneHour,
            ChartEngine::new(800.0, 600.0),
        );

        layout
            .set_workspace_layout(
                tree::focus(&laid(Preset::LeftMajorRightStacked, &[1, 2, 5], 6), 5)
                    .expect("5 is a pane"),
            )
            .expect("the tree references only live panes");

        let mut desk = Desk::new(layout);

        // Annotations across two symbols.
        let mut rklb_set = AnnotationSet::new(item("RKLB"));
        let mut a =
            Annotation::horizontal(150.0, solid_style(), AnnotationScope::Desk, user_source());
        a.id = ObjectId::from_uuid(fixed_uuid(0x01));
        a.label = Some("support".into());
        add_annotation(&mut rklb_set, a);
        desk.annotations.insert(item("RKLB"), rklb_set);

        let mut nvda_set = AnnotationSet::new(item("NVDA"));
        let mut t = Annotation::trendline(
            Anchor::TimePrice {
                time: 1_000.0,
                price: 10.0,
            },
            Anchor::TimePrice {
                time: 2_000.0,
                price: 20.0,
            },
            false,
            true,
            solid_style(),
            AnnotationScope::Global,
            user_source(),
        );
        t.id = ObjectId::from_uuid(fixed_uuid(0x02));
        add_annotation(&mut nvda_set, t);
        desk.annotations.insert(item("NVDA"), nvda_set);

        desk.primary_chart_pane_id = Some(1);
        desk.agent_pane_provenance
            .insert(2, TurnId(fixed_uuid(0xCC)));
        desk.sync.crosshair = false;
        desk.pane_views.insert(
            2,
            crate::desk::PaneView {
                style: crate::desk::ChartStyle::Renko,
                box_size: Some(0.5),
                compare: vec!["equity:SPY".parse().unwrap()],
                scale: crate::desk::Scale::Indexed,
                invert: true,
                ratio: Some(0.25),
                axis: crate::desk::Axis::Left,
                ..Default::default()
            },
        );
        desk
    }

    // ── (a) The round-trip invariant: capture∘restore∘capture == capture ──

    #[test]
    fn round_trip_capture_restore_capture_is_identity() {
        let original = representative_desk();
        let (meta0, record0) = capture(&original);

        let panes = panes_from_record(&record0);
        let restored = Desk::from_record(meta0.clone(), &record0, panes, &mut stub_rebind)
            .expect("restore the representative desk");

        // Identity restored verbatim (mint-nothing / stamp-nothing).
        assert_eq!(restored.id, original.id, "desk id verbatim");
        assert_eq!(
            restored.last_active_at, original.last_active_at,
            "last_active_at verbatim — the desk list's sort key"
        );
        assert_eq!(restored.sync, original.sync);
        assert_eq!(restored.pane_views, original.pane_views);
        assert_eq!(
            restored.primary_chart_pane_id,
            original.primary_chart_pane_id
        );

        // The cardinal round-trip property: re-capturing the restored desk
        // reproduces the byte-identical record + meta.
        let (meta1, record1) = capture(&restored);
        assert_eq!(meta1, meta0, "meta round-trips");
        assert_eq!(record1, record0, "record round-trips");
        assert_eq!(encode(&record1), encode(&record0), "wire bytes round-trip");
        let decoded = decode(LAYOUT_SCHEMA_VERSION, &encode(&record0)).expect("decodes");
        assert_eq!(
            decoded.pane_views, original.pane_views,
            "view picks survive the bytes"
        );
    }

    #[test]
    fn the_watchlist_round_trips_through_desk_json() {
        let mut original = representative_desk();
        original.watchlist = vec![
            crate::Listed::Section("Indices".into()),
            crate::Listed::Item(item("AAPL")),
            crate::Listed::Item("continuous:ES.c.0".parse().unwrap()),
            crate::Listed::Item("crypto:BTC/USD".parse().unwrap()),
        ];
        original.symbol_notes = vec![
            crate::SymbolNote {
                id: "b".into(),
                symbol: None,
                text: "rates first".into(),
                created_utc: 2,
                edited_utc: 3,
            },
            crate::SymbolNote {
                id: "a".into(),
                symbol: Some("AAPL".into()),
                text: "the one to beat".into(),
                created_utc: 1,
                edited_utc: 1,
            },
        ];
        original.watchlists = crate::Watchlists {
            name: Some("Ready".into()),
            shelved: vec![crate::ShelvedList {
                name: "Watchlist".into(),
                rows: vec![crate::Listed::Item(item("QQQ"))],
            }],
            columns: vec![
                crate::WatchColumn::Figure(crate::WatchFigure::Last),
                crate::WatchColumn::Figure(crate::WatchFigure::Volume),
            ],
            logo: false,
            show: crate::SymbolDisplay::Name,
            flags: [(item("AAPL"), crate::Flag::Green)].into(),
        };
        let (meta, record) = capture(&original);
        let text = serde_json::to_string(&meta).expect("desk.json prints");
        assert!(
            text.contains(r#"{"symbol":"continuous:ES.c.0"}"#),
            "no note, no key: {text}"
        );
        let meta: DeskMeta = serde_json::from_str(&text).expect("desk.json parses");
        let panes = panes_from_record(&record);
        let restored = Desk::from_record(meta, &record, panes, &mut stub_rebind).expect("restore");
        assert_eq!(
            restored.watchlist, original.watchlist,
            "sections keep their place"
        );
        assert_eq!(restored.watchlists, original.watchlists);
        assert_eq!(restored.symbol_notes, original.symbol_notes);

        // An empty list writes no key, and a desk.json without one reads empty.
        let (bare, _) = capture(&representative_desk());
        let text = serde_json::to_string(&bare).expect("desk.json prints");
        assert!(!text.contains("watchlist"), "{text}");
        let read: DeskMeta = serde_json::from_str(&text).expect("desk.json parses");
        assert!(read.watchlist.is_empty());
        assert!(read.watchlists.is_default());

        assert!(!text.contains("symbol_notes"), "{text}");
        assert!(read.symbol_notes.is_empty());
    }

    // ── (b) next_pane_id = max(restored) + 1, incl. lower-persisted-counter ──

    #[test]
    fn from_records_next_pane_id_is_max_plus_one() {
        // The representative desk has pane ids {1, 2, 5} and split ids
        // {6, 7}; max+1 = 8.
        let original = representative_desk();
        let (meta, record) = capture(&original);
        let panes = panes_from_record(&record);
        let restored = Desk::from_record(meta, &record, panes, &mut stub_rebind).expect("restore");

        let stack = Desks::from_records(vec![restored], None).expect("non-empty stack");
        assert_eq!(
            stack.next_pane_id(),
            8,
            "next_pane_id = max(restored pane and split ids) + 1, computed from the data"
        );

        // Lower-persisted-counter case: even if a (hypothetical) persisted
        // counter said 3, the invariant recomputes from the live ids. We model
        // this by asserting the constructor IGNORES any external counter — it
        // takes none, so the only source is the data. A subsequent mint must
        // not collide with the existing max id (7).
        let mut stack = stack;
        let next = stack.mint_pane_id();
        assert_eq!(
            next, 8,
            "first mint after restore is max+1, never a live id"
        );
    }

    // ── (c) Annotation id preservation through restore ───────────────────

    #[test]
    fn restore_preserves_annotation_ids() {
        let original = representative_desk();
        let (meta, record) = capture(&original);
        let panes = panes_from_record(&record);
        let restored = Desk::from_record(meta, &record, panes, &mut stub_rebind).expect("restore");

        let rklb = restored
            .annotations
            .get(&item("RKLB"))
            .expect("RKLB set restored");
        let rklb_store = AnnotationStore::new(rklb);
        let anns = rklb_store.annotations();
        assert_eq!(anns.len(), 1);
        assert_eq!(
            anns[0].id,
            ObjectId::from_uuid(fixed_uuid(0x01)),
            "annotation id preserved verbatim through restore (agent references survive a boot)"
        );

        let nvda = restored
            .annotations
            .get(&item("NVDA"))
            .expect("NVDA set restored");
        let nvda_store = AnnotationStore::new(nvda);
        let anns = nvda_store.annotations();
        assert_eq!(anns.len(), 1);
        assert_eq!(anns[0].id, ObjectId::from_uuid(fixed_uuid(0x02)));
    }

    // ── (d) pane/layout mismatch → typed error ───────────────────────────

    #[test]
    fn from_record_pane_set_mismatch_is_typed_error() {
        let original = representative_desk();
        let (meta, record) = capture(&original);

        // Drop pane 5 from the supplied map — the layout still references it.
        let mut panes = panes_from_record(&record);
        panes.remove(&5);

        // `Desk` is not `Debug`, so destructure the `Result` rather than
        // `.expect_err()` (which requires `T: Debug`).
        match Desk::from_record(meta, &record, panes, &mut stub_rebind) {
            Err(RestoreError::PaneSetMismatch {
                layout_only,
                map_only,
            }) => {
                assert_eq!(layout_only, vec![5], "pane 5 is layout-only");
                assert!(map_only.is_empty());
            }
            Err(other) => panic!("expected PaneSetMismatch, got {other:?}"),
            Ok(_) => panic!("expected a typed error, restore succeeded"),
        }
    }

    // ── The persisted-`Empty` scenario ───────────────────────────────────

    #[test]
    fn from_record_empty_layout_restores_as_empty() {
        let meta = minimal_meta();
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Empty,
            popup: None,
            panes: vec![],
            annotations: BTreeMap::new(),
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: None,
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: Vec::new(),
        };
        let panes = panes_from_record(&record); // empty — no PaneRecords to build
        let desk = Desk::from_record(meta, &record, panes, &mut stub_rebind)
            .expect("an Empty layout record restores cleanly");
        assert!(desk.layout.is_empty(), "restores as DeskLayout::Empty");
        assert!(desk.layout.as_grid().is_none());
        assert_eq!(desk.primary_chart_pane_id, None);
    }

    /// An `Empty` layout record paired with a non-empty caller-supplied pane
    /// map is the same typed mismatch as any other layout's.
    #[test]
    fn from_record_empty_layout_with_panes_is_a_pane_set_mismatch() {
        let meta = minimal_meta();
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Empty,
            popup: None,
            ..minimal_record()
        };
        match Desk::from_record(meta, &record, panes_from_record(&record), &mut stub_rebind) {
            Err(RestoreError::PaneSetMismatch {
                layout_only,
                map_only,
            }) => {
                assert_eq!((layout_only, map_only), (vec![], vec![1]));
            }
            Err(other) => panic!("expected PaneSetMismatch, got {other:?}"),
            Ok(_) => panic!("expected a typed error, restore succeeded"),
        }
    }

    /// An empty canvas holding a popup restores as a layout of one pane, the
    /// popup, which is its chart pane.
    #[test]
    fn a_popup_alone_restores_as_the_desks_one_pane() {
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Empty,
            popup: Some(1),
            ..minimal_record()
        };
        let desk = Desk::from_record(
            minimal_meta(),
            &record,
            panes_from_record(&record),
            &mut stub_rebind,
        )
        .expect("restores");
        let grid = desk.layout.as_grid().expect("the popup holds the desk");
        assert_eq!((grid.tree(), grid.popup()), (None, Some(1)));
        assert_eq!(desk.primary_chart_pane_id, Some(1));
        let (_, recap) = capture(&desk);
        assert_eq!(
            (recap.layout, recap.popup),
            (DeskLayoutRecord::Empty, Some(1))
        );
    }

    /// A pane id that leaves no room to mint refuses its Desk at restore,
    /// before a later pane's mint could panic.
    #[test]
    fn an_id_past_the_mint_room_is_a_typed_error() {
        let big = u32::MAX;
        let record = LayoutRecord {
            layout: DeskLayoutRecord::Tree(Tree::single(big)),
            panes: vec![PaneRecord {
                pane_id: big,
                ..minimal_record().panes[0].clone()
            }],
            chart_pane_id: Some(big),
            ..minimal_record()
        };
        let restored = Desk::from_record(
            minimal_meta(),
            &record,
            panes_from_record(&record),
            &mut stub_rebind,
        );
        assert!(
            matches!(restored, Err(RestoreError::IdPastMintRoom)),
            "{:?}",
            restored.map(|desk| desk.id)
        );
    }

    #[test]
    fn from_record_extra_pane_in_map_is_typed_error() {
        let original = representative_desk();
        let (meta, record) = capture(&original);

        // Add an extra pane the layout never references.
        let mut panes = panes_from_record(&record);
        panes.insert(
            99,
            Box::new(ChartPane::new(
                99,
                ChartEngine::new(800.0, 600.0),
                ChartBinding::new(item("TSLA"), Timeframe::Daily),
            )),
        );

        match Desk::from_record(meta, &record, panes, &mut stub_rebind) {
            Err(RestoreError::PaneSetMismatch { map_only, .. }) => {
                assert_eq!(map_only, vec![99]);
            }
            Err(other) => panic!("expected PaneSetMismatch, got {other:?}"),
            Ok(_) => panic!("expected a typed error, restore succeeded"),
        }
    }

    // ── (e) rebind-None drops the indicator + the desk still restores ──

    #[test]
    fn rebind_none_drops_indicator_desk_still_restores() {
        let original = representative_desk();
        let (meta, record) = capture(&original);
        // Sanity: the original has exactly one indicator (on pane 1).
        let total_inds: usize = record.panes.iter().map(|p| p.indicators.len()).sum();
        assert_eq!(total_inds, 1);

        let panes = panes_from_record(&record);
        // A rebinder that can never rebuild anything (every definition is "unknown").
        let mut never = |_ind: &IndicatorRecord| -> Option<Box<dyn ChartObject>> { None };
        let restored = Desk::from_record(meta, &record, panes, &mut never).expect("desk restores");

        // The desk restored fine; re-capturing shows the indicator was dropped.
        let (_m, record2) = capture(&restored);
        let total_inds2: usize = record2.panes.iter().map(|p| p.indicators.len()).sum();
        assert_eq!(
            total_inds2, 0,
            "rebind miss drops the binding — never blocks boot"
        );
        // Topology + bindings are otherwise intact.
        assert_eq!(record2.panes.len(), record.panes.len());
        assert_eq!(record2.layout, record.layout);
    }

    // ── (f) duplicate annotation id skips + continues ────────────────────

    #[test]
    fn duplicate_annotation_id_skips_and_continues() {
        // Hand-build a record whose RKLB payload has two annotations sharing an
        // id (corrupt payload) + one distinct id. Restore must keep the first +
        // the distinct one, skip the duplicate, and not fail.
        let dup_id = ObjectId::from_uuid(fixed_uuid(0x07));
        let distinct_id = ObjectId::from_uuid(fixed_uuid(0x08));
        let mk = |id: ObjectId| {
            let mut a =
                Annotation::horizontal(100.0, solid_style(), AnnotationScope::Desk, user_source());
            a.id = id;
            a
        };
        let mut annotations: BTreeMap<String, Vec<Annotation>> = BTreeMap::new();
        annotations.insert(
            "equity:RKLB".to_string(),
            vec![mk(dup_id), mk(dup_id), mk(distinct_id)],
        );
        // A key that is no item is skipped, never a failed boot.
        annotations.insert("RKLB".to_string(), vec![mk(distinct_id)]);

        let record = LayoutRecord {
            layout: DeskLayoutRecord::Tree(Tree::single(1)),
            popup: None,
            panes: vec![PaneRecord {
                pane_id: 1,
                kind: PaneKindRecord::Chart,
                props: serde_json::Value::Null,
                symbol: Some(item("RKLB")),
                timeframe: Some(Timeframe::Daily),
                window: None,
                window_label: None,
                visible_range: None,
                indicators: vec![],
            }],
            annotations,
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: Some(1),
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: Vec::new(),
        };
        let meta = DeskMeta {
            id: taji_types::DeskId::new(),
            name: None,
            created_at: 0,
            last_active: chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()),
            capital_allocation: 0.0,
            series: Vec::new(),
            watches: Vec::new(),
            watchlist: Vec::new(),
            watchlists: crate::Watchlists::default(),
            symbol_notes: Vec::new(),
        };
        let panes = panes_from_record(&record);
        let restored = Desk::from_record(meta, &record, panes, &mut stub_rebind).expect("restore");

        let rklb = restored
            .annotations
            .get(&item("RKLB"))
            .expect("RKLB set restored");
        let rklb_store = AnnotationStore::new(rklb);
        let anns = rklb_store.annotations();
        assert_eq!(
            anns.len(),
            2,
            "duplicate id skipped (one of the two dup'd), distinct id kept — boot did not fail"
        );
        assert!(anns.iter().any(|a| a.id == dup_id));
        assert!(anns.iter().any(|a| a.id == distinct_id));
        assert_eq!(restored.annotations.len(), 1, "the bare key is skipped");
    }

    // ── (g) active_id fallback to first when absent ───────────────

    #[test]
    fn from_records_active_fallback_to_first_when_absent() {
        let t0 = representative_desk();
        let id0 = t0.id;
        let (m0, r0) = capture(&t0);
        let restored0 =
            Desk::from_record(m0, &r0, panes_from_record(&r0), &mut stub_rebind).unwrap();

        // A persisted active id that is NOT in the set → fall back to first.
        let stale = taji_types::DeskId::new();
        let stack = Desks::from_records(vec![restored0], Some(stale)).expect("non-empty stack");
        assert_eq!(
            stack.active_id(),
            Some(id0),
            "stale persisted active id → fall back to the first desk, never panic"
        );
    }

    #[test]
    fn from_records_active_restored_when_present() {
        let t0 = representative_desk();
        let id0 = t0.id;
        let (m0, r0) = capture(&t0);
        let restored0 =
            Desk::from_record(m0, &r0, panes_from_record(&r0), &mut stub_rebind).unwrap();

        let stack = Desks::from_records(vec![restored0], Some(id0)).expect("non-empty stack");
        assert_eq!(
            stack.active_id(),
            Some(id0),
            "present active id restored verbatim"
        );
    }

    #[test]
    fn from_records_takes_zero_desks() {
        let Ok(stack) = Desks::from_records(vec![], None) else {
            panic!("zero desks restore");
        };
        assert!(stack.is_empty());
        assert_eq!(stack.active_id(), None);
    }

    #[test]
    fn from_records_orders_by_vec_position() {
        // Two desks; from_records preserves vec order (== persisted position).
        let t0 = representative_desk();
        let t1 = representative_desk();
        let (id0, id1) = (t0.id, t1.id);
        let (m0, r0) = capture(&t0);
        let (m1, r1) = capture(&t1);
        let r0p = Desk::from_record(m0, &r0, panes_from_record(&r0), &mut stub_rebind).unwrap();
        let r1p = Desk::from_record(m1, &r1, panes_from_record(&r1), &mut stub_rebind).unwrap();

        let stack = Desks::from_records(vec![r0p, r1p], Some(id1)).expect("stack");
        assert_eq!(stack.all()[0].id, id0, "vec order preserved");
        assert_eq!(stack.all()[1].id, id1);
        // next_pane_id spans BOTH desks' ids (both have max id 7 → 8).
        assert_eq!(stack.next_pane_id(), 8);
    }

    // ── hostile-payload guards — degrade-not-crash ─────────────────────

    /// A minimal single-column, single-pane record for hostile-payload tests —
    /// callers mutate the field under test before restoring.
    fn minimal_record() -> LayoutRecord {
        LayoutRecord {
            layout: DeskLayoutRecord::Tree(Tree::single(1)),
            popup: None,
            panes: vec![PaneRecord {
                pane_id: 1,
                kind: PaneKindRecord::Chart,
                props: serde_json::Value::Null,
                symbol: Some(item("RKLB")),
                timeframe: Some(Timeframe::Daily),
                window: None,
                window_label: None,
                visible_range: None,
                indicators: vec![],
            }],
            annotations: BTreeMap::new(),
            agent_pane_provenance: BTreeMap::new(),
            chart_pane_id: Some(1),
            sync: crate::desk::Sync::default(),
            pane_views: BTreeMap::new(),
            popup_rect: None,
            layouts: LayoutSlot::first(),
            answers: Vec::new(),
        }
    }

    fn minimal_meta() -> DeskMeta {
        DeskMeta {
            id: taji_types::DeskId::new(),
            name: None,
            created_at: 0,
            last_active: chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()),
            capital_allocation: 0.0,
            series: Vec::new(),
            watches: Vec::new(),
            watchlist: Vec::new(),
            watchlists: crate::Watchlists::default(),
            symbol_notes: Vec::new(),
        }
    }

    /// A tree that breaks a rule the verbs keep is a typed error, so the boot
    /// path skips the desk instead of drawing a stack under 3 lines.
    #[test]
    fn a_hostile_tree_is_a_typed_error_not_a_panic() {
        use crate::tree::{Dir, Node};
        let two = |at: u8, active: PaneId, focused: PaneId| Tree {
            root: Node::Split {
                id: 3,
                dir: Dir::Row,
                at,
                a: Box::new(Node::Stack {
                    panes: vec![1],
                    active: 1,
                }),
                b: Box::new(Node::Stack {
                    panes: vec![2],
                    active,
                }),
            },
            focused,
        };
        let mut record = minimal_record();
        record
            .panes
            .push(PaneRecord::of_kind(2, PaneKindRecord::Book));
        for hostile in [two(2, 2, 1), two(22, 2, 1), two(12, 1, 1), two(12, 2, 9)] {
            record.layout = DeskLayoutRecord::Tree(hostile.clone());
            match Desk::from_record(
                minimal_meta(),
                &record,
                panes_from_record(&record),
                &mut stub_rebind,
            ) {
                Err(RestoreError::InvalidTree) => {}
                Err(other) => panic!("expected InvalidTree, got {other:?}"),
                Ok(_) => panic!("{hostile:?} must not restore"),
            }
        }
        record.layout = DeskLayoutRecord::Tree(two(3, 2, 2));
        assert!(
            Desk::from_record(
                minimal_meta(),
                &record,
                panes_from_record(&record),
                &mut stub_rebind
            )
            .is_ok()
        );
    }

    #[test]
    fn dangling_chart_pane_id_clears_to_none_rest_intact() {
        // A chart_pane_id naming no pane in the restored layout silently
        // degrades redraw (the add-column freeze class) —
        // restore warn-and-clears it to None; the rest restores intact.
        let mut record = minimal_record();
        record.chart_pane_id = Some(42); // not a pane in the layout
        let panes = panes_from_record(&record);
        let restored = Desk::from_record(minimal_meta(), &record, panes, &mut stub_rebind)
            .expect("desk restores despite the dangling chart_pane_id");
        assert_eq!(
            restored.primary_chart_pane_id, None,
            "dangling id warn-and-cleared"
        );

        // Rest intact: topology + binding survived the degrade.
        let (_m, recap) = capture(&restored);
        assert_eq!(recap.layout, record.layout);
        assert_eq!(recap.panes.len(), 1);
        assert_eq!(recap.panes[0].symbol, Some(item("RKLB")));
        assert_eq!(recap.chart_pane_id, None);
    }

    #[test]
    fn schema_version_is_16() {
        assert_eq!(LAYOUT_SCHEMA_VERSION, 16);
    }

    /// `chart/view` must not echo a window the price gutter widened to the
    /// right, or the page, framing the echo, snaps right after every pan or
    /// zoom inside the history.
    #[test]
    fn the_visible_range_reads_back_the_window_that_was_set() {
        let bars = daily_bars(300);
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(bars.clone());
        for (a, b) in [(100, 150), (10, 250), (0, 299), (290, 299)] {
            engine
                .set_visible_time_window(bars[a].time, bars[b].time)
                .unwrap();
            let range = visible_window_utc(&engine).unwrap();
            assert_eq!(
                (range.start_utc, range.end_utc),
                (bars[a].time, bars[b].time),
                "bars {a}..={b}"
            );
        }
    }

    /// A record with no layouts restores to one layout, `Layout 1`.
    #[test]
    fn a_record_without_layouts_restores_one_layout() {
        let mut read = representative_record();
        read.layouts.clear();
        let desk = Desk::from_record(
            minimal_meta(),
            &read,
            panes_from_record(&read),
            &mut stub_rebind,
        )
        .expect("restores");
        assert_eq!(desk.layouts, LayoutSlot::first());
    }

    /// A pick puts the layout away and brings it back whole: its tree and
    /// popup, a Book pane its kind, the chart its binding, the layout its
    /// sync; the shelved pane and split ids count toward the next mint after
    /// a relaunch.
    #[test]
    fn a_shelved_layout_comes_back_and_its_ids_are_not_reminted() {
        let mut layout = PaneLayout::create();
        insert_chart(
            &mut layout,
            1,
            "AAPL",
            Timeframe::FiveMinute,
            ChartEngine::new(800.0, 600.0),
        );
        layout.insert_pane_with(7, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Book,
                props: serde_json::Value::Null,
                unread: None,
            })
        });
        layout
            .set_workspace_layout(laid(Preset::TwoCol, &[1, 7], 10))
            .expect("two live panes");
        let mut desk = Desk::new(layout);
        desk.set_primary_chart_pane_id(1);
        desk.popup(&PaneKindRecord::Ladder, || {
            (
                4,
                Box::new(KindPane {
                    id: 4,
                    kind: PaneKindRecord::Ladder,
                    props: serde_json::Value::Null,
                    unread: None,
                }),
            )
        })
        .expect("the popup opens");
        desk.sync.time = true;

        drop(desk.shelve());
        assert_eq!(
            desk.sync,
            crate::desk::Sync::default(),
            "a new layout's sync is the default"
        );
        let second = desk.open_layout(Some("Options".into()));
        desk.install_single(
            8,
            Box::new(ChartPane::new(
                8,
                ChartEngine::new(800.0, 600.0),
                ChartBinding::new(item("SPY"), Timeframe::Daily),
            )),
        );
        assert_eq!((second, desk.active_layout()), (2, Some(2)));

        let (meta, record) = capture(&desk);
        let restored = Desk::from_record(
            meta,
            &decode(LAYOUT_SCHEMA_VERSION, &encode(&record)).expect("decodes"),
            panes_from_record(&record),
            &mut stub_rebind,
        )
        .expect("restores");
        let stack = crate::desk::Desks::from_records(vec![restored], None).expect("one desk");
        let mut stack = stack;
        assert_eq!(
            stack.mint_pane_id(),
            11,
            "max over both layouts' panes and splits + 1"
        );

        let desk = stack.active_mut().expect("one desk");
        let shelf = desk.layouts[0]
            .shelved
            .clone()
            .expect("layout 1 is shelved");
        drop(desk.shelve());
        desk.unshelve(1, panes_from(&shelf.panes), &mut stub_rebind)
            .expect("layout 1 is shelved")
            .expect("restores");
        let grid = desk.layout.as_grid().expect("a grid");
        assert_eq!(grid.tree(), Some(&laid(Preset::TwoCol, &[1, 7], 10)));
        assert_eq!(grid.popup(), Some(4));
        assert_eq!(grid.pane_kind(4), Some(PaneKindRecord::Ladder));
        assert_eq!(grid.pane_kind(7), Some(PaneKindRecord::Book));
        assert_eq!(
            grid.chart_pane(1).map(|c| c.binding().symbol.clone()),
            Some(item("AAPL"))
        );
        assert_eq!(desk.primary_chart_pane_id, Some(1));
        assert!(desk.sync.time, "sync is the layout's");
        assert_eq!(desk.active_layout(), Some(1));
        assert!(desk.layouts[1].shelved.is_some(), "Options is put away");
    }

    /// Layout 1: chart 1 beside book 7, ladder 4 the popup; layout 2 a lone
    /// chart 8. Both shelved.
    fn two_shelved() -> Desk {
        let mut layout = PaneLayout::create();
        insert_chart(
            &mut layout,
            1,
            "AAPL",
            Timeframe::FiveMinute,
            ChartEngine::new(800.0, 600.0),
        );
        layout.insert_pane_with(7, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Book,
                props: serde_json::Value::Null,
                unread: None,
            })
        });
        layout
            .set_workspace_layout(laid(Preset::TwoCol, &[1, 7], 10))
            .expect("two live panes");
        let mut desk = Desk::new(layout);
        desk.set_primary_chart_pane_id(1);
        desk.popup(&PaneKindRecord::Ladder, || {
            (
                4,
                Box::new(KindPane {
                    id: 4,
                    kind: PaneKindRecord::Ladder,
                    props: serde_json::Value::Null,
                    unread: None,
                }),
            )
        })
        .expect("the popup opens");
        desk.pane_views.insert(7, crate::desk::PaneView::default());
        drop(desk.shelve());
        desk.open_layout(None);
        desk.install_single(
            8,
            Box::new(ChartPane::new(
                8,
                ChartEngine::new(800.0, 600.0),
                ChartBinding::new(item("SPY"), Timeframe::Daily),
            )),
        );
        drop(desk.shelve());
        desk
    }

    fn shelf(desk: &Desk, id: u32) -> &ShelvedLayout {
        desk.layouts[(id - 1) as usize]
            .shelved
            .as_ref()
            .expect("shelved")
    }

    fn tree_of(desk: &Desk, id: u32) -> Option<Tree> {
        match &shelf(desk, id).layout {
            DeskLayoutRecord::Tree(tree) => Some(tree.clone()),
            DeskLayoutRecord::Empty => None,
        }
    }

    #[test]
    fn a_pane_carried_to_another_layout_takes_its_record_and_view_there() {
        use crate::tree::{Position, TreeError};
        let mut desk = two_shelved();
        let mut next = 20;
        let mut mint = || {
            next += 1;
            next
        };
        desk.carry(7, 2, None, Position::Right, &mut mint)
            .expect("carried");
        assert_eq!(tree_of(&desk, 1), Some(Tree::single(1)));
        let landed = tree_of(&desk, 2).expect("a tree");
        assert_eq!((landed.panes(), landed.focused), (vec![8, 7], 7));
        assert!(shelf(&desk, 2).panes.iter().any(|p| p.pane_id == 7));
        assert!(!shelf(&desk, 1).panes.iter().any(|p| p.pane_id == 7));
        assert!(
            shelf(&desk, 2).pane_views.contains_key(&7),
            "its view goes with it"
        );

        desk.carry(1, 2, Some(8), Position::Below, &mut mint)
            .expect("the chart carried");
        assert_eq!(tree_of(&desk, 1), None, "layout 1 keeps its popup alone");
        assert_eq!(shelf(&desk, 1).popup, Some(4));
        assert_eq!(
            shelf(&desk, 1).chart_pane_id,
            None,
            "no chart is left there"
        );
        assert_eq!(
            shelf(&desk, 2).chart_pane_id,
            Some(1),
            "the chart it lands focused"
        );

        desk.carry(4, 2, Some(7), Position::Tab, &mut mint)
            .expect("the popup carried");
        assert_eq!(shelf(&desk, 1).layout, DeskLayoutRecord::Empty);
        assert_eq!(shelf(&desk, 1).popup, None);
        assert_eq!(
            tree_of(&desk, 2).and_then(|t| t.stack(7).map(|(tabs, _)| tabs.to_vec())),
            Some(vec![7, 4])
        );

        desk.carry(4, 2, Some(1), Position::Tab, &mut mint)
            .expect("within one layout");
        assert_eq!(
            tree_of(&desk, 2).and_then(|t| t.stack(1).map(|(tabs, _)| tabs.to_vec())),
            Some(vec![1, 4])
        );

        desk.carry(1, 1, None, Position::Right, &mut mint)
            .expect("into the empty canvas");
        assert_eq!(tree_of(&desk, 1), Some(Tree::single(1)));
        assert_eq!(shelf(&desk, 1).chart_pane_id, Some(1));

        desk.carry(7, 2, Some(8), Position::Above, &mut mint)
            .expect("the chart over the chart, 6 rows each");
        let shelves = desk.layouts.clone();
        assert!(matches!(
            desk.carry(1, 9, None, Position::Right, &mut mint),
            Err(crate::PaneLayoutError::UnknownLayout(9))
        ));
        assert!(matches!(
            desk.carry(42, 2, None, Position::Right, &mut mint),
            Err(crate::PaneLayoutError::Tree(TreeError::UnknownPane(42)))
        ));
        assert!(
            matches!(
                desk.carry(4, 2, Some(7), Position::Above, &mut mint),
                Err(crate::PaneLayoutError::Tree(TreeError::NoRoom))
            ),
            "a ladder spans 7 rows, the chart's 6 cannot halve for it"
        );
        assert_eq!(desk.layouts, shelves, "nothing changes on a refusal");
    }

    /// The popup's rectangle is the layout's: kept on the record, shelved
    /// with it, and back on a pick.
    #[test]
    fn the_popup_rect_is_kept_per_layout() {
        let rect = taji_chart_objects::PopupRect {
            x: 40,
            y: 30,
            w: 480,
            h: 420,
        };
        let mut desk = Desk::new(PaneLayout::create());
        desk.popup_rect = Some(rect);
        let (_, record) = capture(&desk);
        let json = encode(&record);
        assert!(json.contains(r#""popupRect":{"x":40,"y":30,"w":480,"h":420}"#));
        assert_eq!(
            decode(LAYOUT_SCHEMA_VERSION, &json).unwrap().popup_rect,
            Some(rect)
        );
        drop(desk.shelve());
        assert_eq!(desk.popup_rect, None, "a new layout's is unplaced");
        assert_eq!(shelf(&desk, 1).popup_rect, Some(rect));
        desk.open_layout(None);
        drop(desk.shelve());
        desk.unshelve(1, HashMap::new(), &mut stub_rebind)
            .expect("shelved")
            .expect("restores");
        assert_eq!(desk.popup_rect, Some(rect));
    }

    /// A linked switch reaches the shelved layouts' panes in its group, and
    /// only those: a frozen pane and another group's stay.
    #[test]
    fn a_link_fans_into_the_shelved_layouts_in_its_group() {
        let mut layout = PaneLayout::create();
        for (id, symbol) in [(1, "AAPL"), (2, "MSFT"), (3, "QQQ")] {
            insert_chart(
                &mut layout,
                id,
                symbol,
                Timeframe::FiveMinute,
                ChartEngine::new(800.0, 600.0),
            );
        }
        layout
            .set_workspace_layout(laid(Preset::ThreeCol, &[1, 2, 3], 4))
            .expect("three live panes");
        let mut desk = Desk::new(layout);
        desk.set_primary_chart_pane_id(1);
        for (id, link) in [(1, Link::Leaf), (2, Link::Heart), (3, Link::Leaf)] {
            desk.pane_views.entry(id).or_default().link = Some(link);
        }
        drop(desk.shelve());
        let shelf = desk.layouts[0]
            .shelved
            .as_mut()
            .expect("layout 1 is shelved");
        shelf
            .panes
            .iter_mut()
            .find(|p| p.pane_id == 3)
            .expect("pane 3")
            .window = Some(HistoricalWindow::new(1_700_000_000, 1_700_864_000));
        desk.open_layout(None);

        assert_eq!(
            desk.link_fan(Link::Leaf, Some(&item("NVDA")), None),
            vec![1]
        );
        assert_eq!(
            desk.link_fan(Link::Leaf, None, Some(Timeframe::Daily)),
            vec![1]
        );
        assert!(
            desk.link_fan(Link::Drop, Some(&item("TSLA")), None)
                .is_empty()
        );
        let shelf = desk.layouts[0].shelved.as_ref().expect("still shelved");
        let bound = |id: u32| {
            let p = shelf
                .panes
                .iter()
                .find(|p| p.pane_id == id)
                .expect("a pane");
            (
                p.symbol.clone().map(|s| s.to_string()).unwrap_or_default(),
                p.timeframe,
            )
        };
        assert_eq!(bound(1), ("equity:NVDA".into(), Some(Timeframe::Daily)));
        assert_eq!(
            bound(2),
            ("equity:MSFT".into(), Some(Timeframe::FiveMinute))
        );
        assert_eq!(
            bound(3),
            ("equity:QQQ".into(), Some(Timeframe::FiveMinute)),
            "frozen stays"
        );
    }

    /// A linked book is no chart: a fan leaves its record unbound, and its
    /// group survives unshelve, capture and restore, and shelve.
    #[test]
    fn a_linked_pane_that_is_no_chart_keeps_its_group_and_is_never_fanned() {
        let mut desk = two_shelved();
        let views = &mut desk.layouts[0]
            .shelved
            .as_mut()
            .expect("layout 1 is shelved")
            .pane_views;
        for id in [1, 7] {
            views.entry(id).or_default().link = Some(Link::Leaf);
        }

        assert_eq!(
            desk.link_fan(Link::Leaf, Some(&item("NVDA")), Some(Timeframe::Daily)),
            vec![1]
        );
        let book = shelf(&desk, 1)
            .panes
            .iter()
            .find(|p| p.pane_id == 7)
            .expect("the book");
        assert_eq!((book.symbol.clone(), book.timeframe), (None, None));

        let panes = panes_from(&shelf(&desk, 1).panes);
        desk.unshelve(1, panes, &mut stub_rebind)
            .expect("layout 1 is shelved")
            .expect("restores");
        assert_eq!(desk.pane_views[&7].link, Some(Link::Leaf));

        let (meta, record) = capture(&desk);
        let mut restored = Desk::from_record(
            meta,
            &decode(LAYOUT_SCHEMA_VERSION, &encode(&record)).expect("decodes"),
            panes_from_record(&record),
            &mut stub_rebind,
        )
        .expect("restores");
        assert_eq!(restored.pane_views[&7].link, Some(Link::Leaf));

        drop(restored.shelve());
        assert_eq!(shelf(&restored, 1).pane_views[&7].link, Some(Link::Leaf));
    }

    /// A chart carried within its own layout, out of a stack or the popup,
    /// lands focused and is that layout's chart.
    #[test]
    fn a_chart_carried_within_its_layout_is_its_chart() {
        use crate::tree::Position;
        let mut layout = PaneLayout::create();
        for (id, symbol) in [(1, "AAPL"), (2, "MSFT")] {
            insert_chart(
                &mut layout,
                id,
                symbol,
                Timeframe::FiveMinute,
                ChartEngine::new(800.0, 600.0),
            );
        }
        layout.insert_pane_with(7, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Watchlist,
                props: serde_json::Value::Null,
                unread: None,
            })
        });
        layout
            .set_workspace_layout(laid(Preset::ThreeCol, &[1, 2, 7], 10))
            .expect("three live panes");
        let mut desk = Desk::new(layout);
        desk.set_primary_chart_pane_id(1);
        drop(desk.shelve());
        // A chart popup beside tree charts: `popup {kind: chart}` would focus one instead.
        let held = desk.layouts[0].shelved.as_mut().expect("shelved");
        let mut popup = held.panes[0].clone();
        popup.pane_id = 9;
        held.panes.push(popup);
        held.popup = Some(9);
        let mut next = 20;
        let mut mint = || {
            next += 1;
            next
        };

        desk.carry(2, 1, Some(1), Position::Tab, &mut mint)
            .expect("within one layout");
        assert_eq!(shelf(&desk, 1).chart_pane_id, Some(2), "out of a stack");
        desk.carry(9, 1, Some(7), Position::Tab, &mut mint)
            .expect("the popup into its own tree");
        assert_eq!(shelf(&desk, 1).chart_pane_id, Some(9), "out of the popup");
    }

    #[test]
    fn a_copied_layout_is_the_same_tree_under_new_ids() {
        let mut layout = PaneLayout::create();
        insert_chart(
            &mut layout,
            1,
            "AAPL",
            Timeframe::FiveMinute,
            ChartEngine::new(800.0, 600.0),
        );
        layout.insert_pane_with(7, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Book,
                props: serde_json::Value::Null,
                unread: None,
            })
        });
        layout
            .set_workspace_layout(laid(Preset::TwoCol, &[1, 7], 3))
            .expect("two live panes");
        let mut desk = Desk::new(layout);
        desk.set_primary_chart_pane_id(1);
        desk.agent_pane_provenance.insert(7, TurnId::new());
        let mut shelf = capture_shelf(&desk);
        let rsi = ObjectId::new();
        shelf.panes[0].indicators.push(IndicatorRecord {
            id: rsi,
            snapshot: IndicatorBindingSnapshot {
                definition: "sma@1".to_string(),
                params: serde_json::json!({ "length": 14 }),
            },
            z_index: 0,
            visible: true,
            locked: false,
        });
        let stack = crate::desk::ViewPane {
            main: false,
            indicators: vec![rsi.0.to_string()],
            share: 1.0,
            collapsed: false,
            maximized: false,
            log: false,
        };
        shelf.pane_views.insert(
            1,
            crate::desk::PaneView {
                panes: vec![stack],
                ..Default::default()
            },
        );

        let mut next = 20;
        let copy = shelf.copied(|| {
            next += 1;
            next
        });
        assert_eq!(copy.pane_ids(), vec![21, 22]);
        assert_eq!(
            copy.layout,
            DeskLayoutRecord::Tree(laid(Preset::TwoCol, &[21, 22], 23)),
            "the split under a new id too"
        );
        assert_eq!(
            copy.panes.iter().map(|p| p.pane_id).collect::<Vec<_>>(),
            vec![21, 22]
        );
        assert_eq!(copy.chart_pane_id, Some(21));
        let fresh = copy.panes[0].indicators[0].id;
        assert_ne!(fresh, rsi, "an indicator is its own in the copy");
        assert_eq!(
            copy.pane_views[&21].panes[0].indicators,
            vec![fresh.0.to_string()]
        );
        assert_eq!(
            copy.panes[0].indicators[0].snapshot.params,
            serde_json::json!({ "length": 14 })
        );
        assert!(
            copy.agent_pane_provenance.is_empty(),
            "the user made the copy"
        );
        assert_eq!(shelf.pane_ids(), vec![1, 7], "the original keeps its ids");
    }

    /// A kind is its word: the first-party kinds parse as before and any other
    /// word is a plugin's, kept as written; a record written before parses
    /// equal.
    #[test]
    fn a_pane_kind_is_its_word_and_any_other_word_is_a_plugins() {
        for (kind, word) in [
            (PaneKindRecord::Chart, "chart"),
            (PaneKindRecord::Ladder, "ladder"),
            (PaneKindRecord::Book, "book"),
            (PaneKindRecord::Watchlist, "watchlist"),
            (PaneKindRecord::Details, "details"),
            (PaneKindRecord::Alerts, "alerts"),
            (PaneKindRecord::Notes, "notes"),
            (PaneKindRecord::Chain, "chain"),
            (PaneKindRecord::Ticket, "ticket"),
            (PaneKindRecord::Table, "table"),
            (PaneKindRecord::News, "news"),
            (PaneKindRecord::Financials, "financials"),
            (PaneKindRecord::Filings, "filings"),
            (PaneKindRecord::Calendar, "calendar"),
            (PaneKindRecord::Screener, "screener"),
            (PaneKindRecord::Agent, "agent"),
            (
                PaneKindRecord::Plugin("outsider.levels".into()),
                "outsider.levels",
            ),
        ] {
            assert_eq!(
                serde_json::to_value(&kind).unwrap(),
                serde_json::json!(word)
            );
            assert_eq!(
                serde_json::from_value::<PaneKindRecord>(serde_json::json!(word)).unwrap(),
                kind
            );
        }
        let before = r#"{"paneId":7,"kind":"book","window":null,"windowLabel":null,"visibleRange":null,"indicators":[]}"#;
        assert_eq!(
            serde_json::from_str::<PaneRecord>(before).unwrap(),
            PaneRecord::of_kind(7, PaneKindRecord::Book)
        );
        let plugin = PaneRecord::of_kind(8, PaneKindRecord::Plugin("outsider.levels".into()));
        assert_eq!(
            serde_json::from_str::<PaneRecord>(&serde_json::to_string(&plugin).unwrap()).unwrap(),
            plugin
        );
    }
}
