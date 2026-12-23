//! A tree on disk, and the boot that reads one back.
//!
//! A Desk's directory ([`desks_dir`]: `desk.json` when the tree has a meta,
//! `layout.json`, `notes.jsonl`) plus `bars/<pane_id>.json` (the OHLCV rows a
//! pane holds), `tree.json` ([`Tree::snapshot`] verbatim) and `trading.json`,
//! the root's [`TradingNode`], when one was seated.
//! Values are PINNED — [`Tree::load`] reads them back out of `tree.json` and
//! never recomputes, so a snapshot reads as what the app drew rather than as
//! what a re-run would produce. `serde_json`'s `float_roundtrip` feature (the
//! workspace dependency line) is what makes that exact: without it a reparsed
//! `f64` moves by an ulp and every pinned value is a near-miss.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;
use taji_chart_objects::Bar;
use taji_indicators_host::IndicatorHost;
use taji_indicators_host::compute;
use taji_pane_layout::persist::{self, DeskMeta, IndicatorRecord, PaneKindRecord, PaneRecord};
use taji_pane_layout::{Desk, Desks};
use taji_types::{DeskId, px};

use super::{ChartNode, Series, TradingNode, Tree};
use crate::desks_dir::{self, DESK_JSON, LAYOUT_JSON, NOTES_JSONL};

const TREE: &str = "tree.json";
const TRADING: &str = "trading.json";
const BARS: &str = "bars";

/// What a snapshot directory would not answer.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{}: {source}", path.display())]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{}: {why}", path.display())]
    Shape { path: PathBuf, why: &'static str },
    #[error("the snapshot's Desk did not restore: {0}")]
    Restore(#[from] persist::RestoreError),
}

/// One bar row as a snapshot writes it.
#[derive(Deserialize)]
struct BarRow {
    t: i64,
    o: Decimal,
    h: Decimal,
    l: Decimal,
    c: Decimal,
    v: Decimal,
}

impl Tree {
    /// Write this tree to `dir`, creating it if it is not there, and the
    /// root's `trading` beside it when there is one. The answer is the files it
    /// wrote, `dir`-relative and in the order they were written.
    ///
    /// # Errors
    /// Whatever the filesystem answered.
    pub fn write(&self, dir: &Path, trading: Option<&TradingNode>) -> io::Result<Vec<String>> {
        let mut written = Vec::new();
        fs::create_dir_all(dir.join(BARS))?;
        if let Some(meta) = &self.meta {
            fs::write(dir.join(DESK_JSON), desks_dir::desk_json(meta))?;
            written.push(DESK_JSON.to_string());
        }
        fs::write(dir.join(LAYOUT_JSON), desks_dir::layout_json(&self.record))?;
        written.push(LAYOUT_JSON.to_string());
        fs::write(dir.join(NOTES_JSONL), desks_dir::notes_jsonl(&self.notes))?;
        written.push(NOTES_JSONL.to_string());
        for chart in &self.charts {
            let rows: Vec<Value> = chart
                .bars
                .iter()
                .map(|b| {
                    serde_json::json!({
                        "t": b.time, "o": dec(b.open), "h": dec(b.high),
                        "l": dec(b.low), "c": dec(b.close), "v": dec(b.volume),
                    })
                })
                .collect();
            let bars = format!("{BARS}/{}.json", chart.pane.pane_id);
            fs::write(dir.join(&bars), pretty(&Value::Array(rows)))?;
            written.push(bars);
        }
        let trading = trading.map_or(Value::Null, TradingNode::value);
        if !trading.is_null() {
            fs::write(dir.join(TRADING), pretty(&trading))?;
            written.push(TRADING.to_string());
        }
        fs::write(dir.join(TREE), pretty(&self.snapshot()))?;
        written.push(TREE.to_string());
        Ok(written)
    }

    /// Read the tree back out of `dir`, and the recording's `trading.json`
    /// beside it for the caller to seat on the root. The values are
    /// `tree.json`'s, never recomputed: `load(dir).snapshot()` is the
    /// `tree.json` that was written, byte for byte.
    ///
    /// # Errors
    /// [`SnapshotError`] when a file is missing, unreadable, or not the shape a
    /// snapshot writes.
    pub fn load(dir: &Path) -> Result<(Self, Option<Value>), SnapshotError> {
        let tree_path = dir.join(TREE);
        let pinned = read_json(&tree_path)?;
        let desk_id = pinned["desk"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .map(DeskId)
            .ok_or_else(|| SnapshotError::Shape {
                path: tree_path.clone(),
                why: "no desk id at \"desk\"",
            })?;

        let io = |file: &str| {
            let path = dir.join(file);
            move |source| SnapshotError::Io { path, source }
        };
        let record = desks_dir::read_layout(dir).map_err(io(LAYOUT_JSON))?;

        let panes: Vec<&PaneRecord> = record
            .panes
            .iter()
            .filter(|pane| pane.kind == PaneKindRecord::Chart)
            .collect();
        let single = panes.len() == 1;
        let mut charts = Vec::with_capacity(panes.len());
        let mut trading_objects: HashMap<String, Vec<Value>> = HashMap::new();
        let mut looks = HashMap::new();
        for pane in panes {
            let node = if single {
                &pinned["chart"]
            } else {
                &pinned["charts"][pane.pane_id.to_string()]
            };
            // Each binding's name and pane as the recording pinned them; a
            // bound column's is its dataset, read off its params.
            let rows = || node["indicators"].as_array().into_iter().flatten();
            for record in &pane.indicators {
                let id = record.id.0.to_string();
                let Some(definition) = (rows())
                    .find(|row| row["id"] == id.as_str())
                    .map(|row| &row["definition"])
                else {
                    continue;
                };
                if let (Some(name), Some(pane), true) = (
                    definition["source"].as_str(),
                    definition["pane"].as_str(),
                    record.snapshot.params["dataset"].is_null(),
                ) {
                    looks.insert(record.id, (name.to_string(), pane.to_string()));
                }
            }
            let annotations = pane
                .symbol
                .as_ref()
                .and_then(|symbol| record.annotations.get(&symbol.to_string()))
                .cloned()
                .unwrap_or_default();
            // The trading lines are the pinned node's own rows: the objects
            // that drew them are gone, and re-deriving them from `trading.json`
            // would answer with what a re-fold produces rather than what the
            // recording drew.
            if let Some(symbol) = pane.symbol.as_ref() {
                let lines: Vec<Value> = node["objects"]
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .filter(|row| {
                                row["node"]
                                    .as_str()
                                    .is_some_and(|n| n.starts_with("trading/"))
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if !lines.is_empty() {
                    trading_objects.insert(symbol.key(), lines);
                }
            }
            charts.push(ChartNode {
                bars: read_bars(&dir.join(BARS).join(format!("{}.json", pane.pane_id)))?.into(),
                history_rev: None,
                // Each binding's drawn series, as the recording pinned them.
                indicators: pane
                    .indicators
                    .iter()
                    .map(|record| {
                        let drawn = &pinned["values"][pane.pane_id.to_string()];
                        (
                            record.clone(),
                            std::sync::Arc::new(series(&drawn[record.id.0.to_string()])),
                        )
                    })
                    .collect(),
                annotations,
                pane: pane.clone(),
            });
        }

        // A tree assembled by hand has no `desk.json`, and it still loads.
        let meta = match dir.join(DESK_JSON).exists() {
            true => Some(desks_dir::read_meta(dir).map_err(io(DESK_JSON))?),
            false => None,
        };
        let trading_path = dir.join(TRADING);
        let pinned_trading = match trading_path.exists() {
            true => Some(read_json(&trading_path)?),
            false => None,
        };

        let watches = meta.as_ref().map(|m| m.watches.clone()).unwrap_or_default();
        // Every bar and point here was read off disk, none shared.
        let points_copied: usize = charts
            .iter()
            .flat_map(|c| &c.indicators)
            .flat_map(|(_, series)| series.iter())
            .map(|series| series.points.len())
            .sum();
        Ok((
            Self {
                desk_id,
                meta,
                record,
                notes: desks_dir::read_notes(dir),
                path: None,
                bars_copied: charts.iter().map(|c| c.bars.len()).sum(),
                charts,
                trading_objects,
                // A snapshot's panes carry their indicator VALUES already; the
                // dataset cache it was recorded against is not here to rebind.
                series: Vec::new(),
                watches,
                quotes: HashMap::new(),
                trades_as: HashMap::new(),
                charted: HashMap::new(),
                loading: HashSet::new(),
                refused: HashMap::new(),
                zone: "America/New_York".into(),
                store: None,
                budget_under: None,
                undo: (false, false),
                looks,
                defs: HashMap::new(),
                points_copied,
                studies: crate::study::runs::Runs::default(),
            },
            pinned_trading,
        ))
    }
}

/// Boot the Desk the snapshot at `dir` holds: the record's own topology, each
/// chart pane seeded from its `bars/<pane_id>.json` and anchored at the range
/// the snapshot was taken over, and every indicator re-bound through `host` the
/// way a restore re-binds one. No pipeline subscription, no vendor, no arm —
/// the pane holds the bars it was handed and asks for nothing.
///
/// The Desk's `desk.json` and notes are the snapshot's; the activity stamp is
/// minted here. The recording's `trading.json`, when it has one, comes back for
/// the caller to seat on the root.
///
/// # Errors
/// [`SnapshotError`] when the directory is not a snapshot, or when its record
/// does not restore.
pub fn boot_from_snapshot(
    dir: &Path,
    host: &IndicatorHost,
    chart_w: f64,
    chart_h: f64,
) -> Result<(Desks, Tree, Option<Value>), SnapshotError> {
    let (tree, trading) = Tree::load(dir)?;
    let mut panes: HashMap<u32, Box<dyn taji_chart::Pane>> = HashMap::new();
    for record in &tree.record.panes {
        match &record.kind {
            PaneKindRecord::Chart => {
                let (Some(symbol), Some(timeframe)) = (record.symbol.clone(), record.timeframe)
                else {
                    return Err(SnapshotError::Shape {
                        path: dir.join(LAYOUT_JSON),
                        why: "a chart pane record carries no symbol/timeframe",
                    });
                };
                let bars = tree
                    .charts
                    .iter()
                    .find(|c| c.pane.pane_id == record.pane_id)
                    .map(|c| &*c.bars)
                    .unwrap_or_default();
                let mut engine = taji_chart::ChartEngine::new(chart_w, chart_h);
                engine.set_data(
                    bars.iter()
                        .map(|b| taji_types::OHLCV {
                            time: b.time,
                            open: dec(b.open),
                            high: dec(b.high),
                            low: dec(b.low),
                            close: dec(b.close),
                            volume: dec(b.volume),
                            vwap: None,
                            ..taji_types::OHLCV::default()
                        })
                        .collect(),
                );
                // The snapshot's own range, applied exactly: a frozen pane's
                // exhibit pad would move the viewport the snapshot recorded.
                if let Some(range) = record.visible_range
                    && let Err(e) = engine.set_visible_time_window(range.start_utc, range.end_utc)
                {
                    log::warn!(
                        "snapshot boot: pane {} would not anchor at [{}, {}] ({e:?}) — \
                         the pane opens at its default viewport",
                        record.pane_id,
                        range.start_utc,
                        range.end_utc
                    );
                }
                let binding = match record.window {
                    Some(window) => taji_chart::ChartBinding::frozen(
                        symbol,
                        timeframe,
                        window,
                        record.window_label.clone(),
                    ),
                    None => taji_chart::ChartBinding::new(symbol, timeframe),
                };
                let mut pane = taji_chart::ChartPane::new(record.pane_id, engine, binding.clone());
                pane.set_binding(binding);
                // The bars ARE the authoritative load — nothing else is coming.
                pane.set_bootstrap_state(taji_chart::PaneBootstrapState::Ready);
                pane.set_atomic_load_received(true);
                panes.insert(record.pane_id, Box::new(pane));
            }
            kind => {
                panes.insert(
                    record.pane_id,
                    Box::new(taji_pane_layout::KindPane {
                        id: record.pane_id,
                        kind: kind.clone(),
                        props: record.props.clone(),
                        unread: crate::stock_panes::unread(kind, &record.props),
                    }),
                );
            }
        }
    }

    let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now());
    let mut meta = tree.meta.clone().unwrap_or(DeskMeta {
        id: tree.desk_id,
        name: None,
        created_at: now.timestamp(),
        last_active: now,
        capital_allocation: 0.0,
        series: Vec::new(),
        watches: Vec::new(),
        watchlist: Vec::new(),
        watchlists: taji_pane_layout::Watchlists::default(),
        symbol_notes: Vec::new(),
    });
    meta.last_active = now;
    let mut rebind =
        |record: &IndicatorRecord| crate::kernel::rebind_indicator(host, tree.desk_id, record);
    let mut desk = Desk::from_record(meta, &tree.record, panes, &mut rebind)?;
    desk.notes = tree.notes.clone();
    for answer in &mut desk.answers {
        answer.unread = crate::stock_panes::unread(&answer.kind, &answer.props);
    }
    let desks = Desks::from_records(vec![desk], Some(tree.desk_id))?;
    Ok((desks, tree, trading))
}

/// Each recorded chart's rows by its pane's subscription, which a snapshot
/// boot's `/ws/market` answers; none where `dir` does not load, as the boot
/// then has no desk.
#[must_use]
pub fn recorded_bars(dir: &Path) -> crate::data::Recorded {
    let Ok((tree, _)) = Tree::load(dir) else {
        return crate::data::Recorded::new();
    };
    let views = &tree.record.pane_views;
    tree.charts
        .iter()
        .filter_map(|chart| {
            let key = crate::data::SubscriptionKey::for_pane(
                chart.pane.symbol.as_ref()?,
                chart.pane.timeframe?,
                views.get(&chart.pane.pane_id),
            );
            let rows = chart
                .bars
                .iter()
                .map(|b| taji_types::OHLCV {
                    time: b.time,
                    open: dec(b.open),
                    high: dec(b.high),
                    low: dec(b.low),
                    close: dec(b.close),
                    volume: dec(b.volume),
                    vwap: None,
                    ..taji_types::OHLCV::default()
                })
                .collect();
            Some((key, rows))
        })
        .collect()
}

/// One indicator's pinned series back as the series it was written from. The
/// style is a placeholder: a pinned tree is read, never drawn.
fn series(values: &Value) -> Vec<Series> {
    values
        .as_array()
        .map(|values| {
            values
                .iter()
                .map(|series| Series {
                    name: series["name"].as_str().unwrap_or_default().to_string(),
                    points: series["points"]
                        .as_array()
                        .map(|points| {
                            points
                                .iter()
                                .map(|p| compute::Point {
                                    time: p[0].as_i64().unwrap_or_default(),
                                    value: p[1].as_f64().unwrap_or_default(),
                                    valid: true,
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    style: compute::Style {
                        color: 0,
                        width: 1.0,
                        line_style: compute::LineStyle::Solid,
                        render_kind: compute::OutputRenderKind::Line,
                    },
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A tree bar's f64 (the drawing's) as the decimal it was.
fn dec(v: f64) -> Decimal {
    px::from_f64(v).unwrap_or_default()
}

fn read_bars(path: &Path) -> Result<Vec<Bar>, SnapshotError> {
    let rows: Vec<BarRow> =
        serde_json::from_str(&read_text(path)?).map_err(|source| SnapshotError::Json {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(rows
        .into_iter()
        .map(|r| Bar {
            time: r.t,
            open: px::to_f64(r.o),
            high: px::to_f64(r.h),
            low: px::to_f64(r.l),
            close: px::to_f64(r.c),
            volume: px::to_f64(r.v),
        })
        .collect())
}

fn read_json(path: &Path) -> Result<Value, SnapshotError> {
    serde_json::from_str(&read_text(path)?).map_err(|source| SnapshotError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn read_text(path: &Path) -> Result<String, SnapshotError> {
    fs::read_to_string(path).map_err(|source| SnapshotError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// A JSON file as this crate writes them: pretty, one trailing newline.
fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("invariant: a serde_json::Value is always printable")
        + "\n"
}
