//! [`built`]: a checked recipe as a new Desk's two records and the tools its
//! directory plants, each name the recipe gives a tool rewritten to the id
//! the Desk holds and each custom binding pinned to the version a build
//! writes, `name@1`.

use std::collections::BTreeMap;

use serde_json::Value;
use taji_chart_objects::{IndicatorBindingSnapshot, ObjectId};
use taji_pane_layout::{
    DeskLayoutRecord, DeskMeta, IndicatorRecord, LayoutRecord, LayoutSlot, PaneKindRecord,
    PaneRecord, PaneView, ShelvedLayout, Tree, Trigger, Watch, WatchColumn,
};
use taji_types::DeskId;

use super::{Checked, Layout, Pane, shaped};
use crate::playbooks::Step;
use crate::stock_panes;
use crate::study::runs::Kept;
use crate::study::{Events, Spec};
use crate::table;

/// A tool as its plant writes it.
pub enum Tool {
    Table {
        id: String,
        spec: Box<table::Spec>,
        rank: Option<table::Rank>,
    },
    Study {
        id: String,
        spec: Box<Spec>,
    },
}

impl Tool {
    /// The view the first pass runs it as.
    #[must_use]
    pub fn kept(&self) -> Kept {
        match self {
            Self::Table { id, .. } => Kept::Table(id.clone()),
            Self::Study { id, .. } => Kept::Study(id.clone()),
        }
    }
}

/// A checked recipe as a Desk.
pub struct Built {
    pub meta: DeskMeta,
    pub record: LayoutRecord,
    /// In the order the first pass runs them: tables, then studies.
    pub tools: Vec<Tool>,
}

/// `checked` as Desk `name`'s records at `now`: a new Desk id; its tools
/// under ids minted here, its pane and split ids through `mint`
/// ([`ShelvedLayout::copied`]); each chart focused where its layout has one,
/// else its first pane.
#[must_use]
pub fn built(
    checked: &Checked,
    name: Option<String>,
    now: i64,
    mut mint: impl FnMut() -> u32,
) -> Built {
    let recipe = &checked.recipe;
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut tools: Vec<Tool> = Vec::new();
    for step in &recipe.tools {
        match step {
            Step::Table(body) => {
                let spec: table::Spec = serde_json::from_value(body.clone()).expect("checked");
                let id = taji_types::ids::mint("table").to_string();
                ids.insert(spec.name.clone().expect("checked"), id.clone());
                tools.push(Tool::Table {
                    id,
                    spec: Box::new(spec),
                    rank: None,
                });
            }
            // Canonical order puts a table's rank right after it.
            Step::Rank(body) => {
                if let Some(Tool::Table { rank, .. }) = tools.last_mut() {
                    *rank = Some(serde_json::from_value(body.clone()).expect("checked"));
                }
            }
            Step::Study(body) => {
                let mut spec: Spec = serde_json::from_value(body.clone()).expect("checked");
                if let Events::Rank(ranked) = &mut spec.events {
                    ranked.rank.clone_from(&ids[&ranked.rank]);
                }
                let id = taji_types::ids::mint("study").to_string();
                ids.insert(spec.name.clone().expect("checked"), id.clone());
                tools.push(Tool::Study {
                    id,
                    spec: Box::new(spec),
                });
            }
            Step::Read(_) => unreachable!("check refuses a read"),
        }
    }
    let customs: Vec<&str> = recipe.customs.iter().map(|c| c.name.as_str()).collect();
    let mut shelves: Vec<ShelvedLayout> = (recipe.layouts.iter())
        .map(|layout| shelf(layout, &ids, &customs).copied(&mut mint))
        .collect();
    let layouts = (recipe.layouts.iter().enumerate())
        .map(|(i, layout)| LayoutSlot {
            id: u32::try_from(i).expect("a few layouts") + 1,
            name: layout.name.clone(),
            shelved: (i != recipe.active).then(|| shelves[i].clone()),
        })
        .collect();
    let active = shelves.swap_remove(recipe.active);

    let mut watches = checked.watches.clone();
    for watch in &mut watches {
        tools_named(watch, &ids);
    }
    let mut watchlists = recipe.watchlists.clone();
    for column in &mut watchlists.columns {
        if let WatchColumn::Tool { tool } = column {
            tool.table.clone_from(&ids[&tool.table]);
        }
    }
    let meta = DeskMeta {
        id: DeskId::new(),
        name,
        created_at: now,
        last_active: chrono::DateTime::from_timestamp(now, 0).unwrap_or_default(),
        capital_allocation: 0.0,
        series: Vec::new(),
        watches,
        watchlist: recipe.watchlist.clone(),
        watchlists,
        symbol_notes: Vec::new(),
    };
    let record = LayoutRecord {
        layout: active.layout,
        popup: None,
        panes: active.panes,
        annotations: BTreeMap::new(),
        agent_pane_provenance: BTreeMap::new(),
        chart_pane_id: active.chart_pane_id,
        sync: active.sync,
        pane_views: active.pane_views,
        popup_rect: None,
        layouts,
        answers: Vec::new(),
    };
    Built {
        meta,
        record,
        tools,
    }
}

/// `layout` as a shelved one under the stand-in ids [`shaped`] gives.
fn shelf(layout: &Layout, ids: &BTreeMap<String, String>, customs: &[&str]) -> ShelvedLayout {
    let (mut tree, panes) = match &layout.tree {
        Some(node) => {
            let mut n = 0;
            let root = shaped(node, &mut n);
            (Some(Tree { root, focused: 0 }), node.panes())
        }
        None => (None, Vec::new()),
    };
    let numbered: Vec<(u32, &Pane)> = (tree.iter().flat_map(Tree::panes)).zip(panes).collect();
    let records: Vec<PaneRecord> = (numbered.iter())
        .map(|(id, pane)| record(*id, pane, ids, customs))
        .collect();
    let chart = (records.iter())
        .find(|record| record.kind == PaneKindRecord::Chart)
        .map(|record| record.pane_id);
    if let Some(tree) = &mut tree {
        tree.focused = chart.unwrap_or(records[0].pane_id);
    }
    let pane_views = (numbered.iter())
        .filter(|(_, pane)| pane.link.is_some() || pane.from.is_some())
        .map(|(id, pane)| {
            (
                *id,
                PaneView {
                    link: pane.link,
                    from: pane.from.clone(),
                    ..PaneView::default()
                },
            )
        })
        .collect();
    ShelvedLayout {
        layout: tree.map_or(DeskLayoutRecord::Empty, DeskLayoutRecord::Tree),
        popup: None,
        panes: records,
        agent_pane_provenance: BTreeMap::new(),
        chart_pane_id: chart,
        pane_views,
        sync: layout.sync,
        popup_rect: None,
    }
}

/// `pane` as record `id`: its props' tools and a layer's study by id, a
/// custom binding pinned.
fn record(id: u32, pane: &Pane, ids: &BTreeMap<String, String>, customs: &[&str]) -> PaneRecord {
    let mut props = pane.props.clone().unwrap_or(Value::Null);
    let slots: &[&str] = match stock_panes::word(&pane.kind).as_str() {
        stock_panes::TABLE => &["/source/table"],
        stock_panes::CARD => &["/study", "/table"],
        _ => &[],
    };
    for slot in slots {
        if let Some(Value::String(name)) = props.pointer_mut(slot) {
            name.clone_from(&ids[name.as_str()]);
        }
    }
    let indicators = (pane.indicators.iter().zip(0..))
        .map(|(binding, z)| {
            let mut params = binding.params.clone();
            if let Some(Value::String(study)) = params.get_mut("study")
                && let Some(id) = ids.get(study.as_str())
            {
                study.clone_from(id);
            }
            let definition = if customs.contains(&binding.definition.as_str()) {
                format!("{}@1", binding.definition)
            } else {
                binding.definition.clone()
            };
            IndicatorRecord {
                id: ObjectId::new(),
                snapshot: IndicatorBindingSnapshot {
                    definition,
                    params: Value::Object(params),
                },
                z_index: z,
                visible: binding.visible,
                locked: false,
            }
        })
        .collect();
    PaneRecord {
        pane_id: id,
        kind: pane.kind.clone(),
        props,
        symbol: pane.symbol.clone(),
        timeframe: pane.timeframe,
        window: None,
        window_label: None,
        visible_range: None,
        indicators,
    }
}

/// Each `{tool}` operand of `watch` naming its table's id.
fn tools_named(watch: &mut Watch, ids: &BTreeMap<String, String>) {
    let Trigger::Level { condition, and, .. } = &mut watch.trigger else {
        return;
    };
    let operands = (std::iter::once(condition).chain(and.iter_mut()))
        .flat_map(|condition| condition.operands_mut())
        .flatten();
    for operand in operands {
        if let taji_pane_layout::Operand::Tool { tool } = operand {
            tool.table.clone_from(&ids[&tool.table]);
        }
    }
}
