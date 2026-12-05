//! A registered `series:<name>` column drawn on a pane as an indicator series.
//!
//! The seam is the indicator side, not a fourth chart-object primitive: a bound
//! row is an `IndicatorRecord` plus the `Series` it steps, so
//! `get/indicators`, the legend chip and the tree's indicator node all read it
//! with no new shape.
//!
//! The release rule is [`store::release_at`]'s, the same one `get/series`
//! filters a registered table by: a row is drawn at a bar only once its
//! availability instant has passed, so every reader sees one dataset the
//! same way.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use crate::wire::Code;
use taji_chart_objects::{AgentCommand, Bar, ObjectId};
use taji_indicators_host::compute;
use taji_indicators_host::compute::Series;
use taji_pane_layout::SeriesRecord;

use taji_trading::hub::store::{self, Available, Kind, Table};

/// Why a bind did not happen: the wire's status and code word, and the words a
/// desk note carries when the boot path rebinds and fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: Code,
    pub words: String,
}

impl Refusal {
    fn new(code: Code, words: impl std::fmt::Display) -> Self {
        Self {
            code,
            words: words.to_string(),
        }
    }
}

/// One registered column, resolved: which dataset version answered, the bytes
/// it was registered from, its release rule, and the column to step.
#[derive(Debug, Clone)]
pub struct Bound {
    pub dataset_id: String,
    /// `None` where each row's stamp is its release.
    pub available: Option<Available>,
    /// [`store::Custom::arrived`]: when its late rows landed.
    pub arrived: Vec<[i64; 2]>,
    pub table: Table,
    pub column: usize,
    /// [`released`], sorted by instant, shared with the instance that walks it.
    pub released: Arc<[(i64, f64)]>,
    /// Its last [`stepped`] series.
    pub stepped: Stepped,
}

/// A bound column's series as [`stepped`] last drew it, the pane's
/// `history_rev` and the bars handle it drew over, the handle held so its
/// pointer is never reused while compared. A `RefCell`: a Bound lives on the
/// loop, borrowed only inside `stepped`.
#[derive(Debug, Clone, Default)]
pub struct Stepped(RefCell<Option<(StepKey, Arc<Vec<Series>>)>>);

type StepKey = (String, Option<u64>, Arc<[Bar]>);

#[cfg(test)]
impl Stepped {
    /// Whether the last step's key holds this very bars handle.
    pub(crate) fn holds(&self, bars: &Arc<[Bar]>) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|((_, _, held), _)| Arc::ptr_eq(held, bars))
    }
}

/// [`step_series`] over `bars` as a handle, drawn again only when a bar time
/// may have moved (a step reads the bars' times alone), with the points this
/// call drew: 0 on a hit. `history_rev` is the pane engine's
/// ([`crate::tree::ChartNode::history_rev`]): while it holds at the same count
/// every bar time does, so a forming tick's new handle hits by it; with none,
/// the same handle.
#[must_use]
pub fn stepped(
    name: &str,
    bound: &Bound,
    bars: &Arc<[Bar]>,
    history_rev: Option<u64>,
) -> (Arc<Vec<Series>>, usize) {
    let mut last = bound.stepped.0.borrow_mut();
    if let Some(((held, rev, over), series)) = &mut *last
        && held == name
        && ((history_rev.is_some() && *rev == history_rev && over.len() == bars.len())
            || Arc::ptr_eq(over, bars))
    {
        // A forming tick's new handle over the same times: the next build's.
        *over = bars.clone();
        return (series.clone(), 0);
    }
    let series = Arc::new(vec![step_series(name, bound, bars)]);
    let points = series[0].points.len();
    *last = Some((
        (name.to_string(), history_rev, bars.clone()),
        series.clone(),
    ));
    (series, points)
}

/// The newest version of `dataset` (`series:<name>`) and the column to draw.
///
/// # Errors
/// Nothing registered under the name, a `file` (declarable and never served), a
/// registration with no availability rule, or a column that is not there — and
/// an absent `column` on a table with more than one, which is named rather than
/// guessed.
pub fn bind(cache: &Path, dataset: &str, column: Option<&str>) -> Result<Bound, Refusal> {
    let name = dataset
        .strip_prefix(store::CUSTOM)
        .unwrap_or(dataset)
        .to_lowercase();
    let held = store::try_find_custom(cache, &name, None)
        .map_err(|why| {
            Refusal::new(
                Code::Store,
                format!("{}{name}: the store would not read: {why}", store::CUSTOM),
            )
        })?
        .ok_or_else(|| {
            Refusal::new(
                Code::NoDataset,
                format!(
                    "nothing is registered as {}{name}; register it with data/register",
                    store::CUSTOM
                ),
            )
        })?;
    let registered = held
        .custom()
        .ok_or_else(|| Refusal::new(Code::Registration, "a dataset without a registration"))?;
    if registered.kind == Kind::File {
        return Err(Refusal::new(
            Code::BadAsk,
            format!(
                "{}{name} is a file: it is declarable and never served",
                store::CUSTOM
            ),
        ));
    }
    let available = registered.available.clone().ok_or_else(|| {
        Refusal::new(
            Code::BadAsk,
            format!("{}{name} declared no availability rule", store::CUSTOM),
        )
    })?;
    let table = store::read_table(cache, &held.id).map_err(|e| {
        Refusal::new(
            Code::Rows,
            format!("{}{name} would not read: {e}", store::CUSTOM),
        )
    })?;
    let column = pick(&name, &table, column)?;
    let arrived = registered.arrived.clone();
    Ok(sealed(Bound {
        dataset_id: held.id,
        available: Some(available),
        arrived,
        table,
        column,
        released: Arc::default(),
        stepped: crate::series::Stepped::default(),
    }))
}

/// Whether `dataset` has a newer registered version than `held` was bound from.
#[must_use]
pub fn stale(cache: &Path, dataset: &str, held: &Bound) -> bool {
    let name = dataset
        .strip_prefix(store::CUSTOM)
        .unwrap_or(dataset)
        .to_lowercase();
    store::find_custom(cache, &name, None).is_some_and(|found| found.id != held.dataset_id)
}

fn sealed(mut bound: Bound) -> Bound {
    bound.released = released(&bound).into();
    bound
}

/// The column to draw: the one asked, else the only one.
fn pick(name: &str, table: &Table, column: Option<&str>) -> Result<usize, Refusal> {
    let named = |column: &str| {
        table.column(column).ok_or_else(|| {
            Refusal::new(
                Code::BadAsk,
                format!(
                    "no column {column:?}; {}{name} carries {}",
                    store::CUSTOM,
                    table.columns.join(", ")
                ),
            )
        })
    };
    match (column, table.columns.as_slice()) {
        (Some(asked), _) => named(asked),
        (None, [_only]) => Ok(0),
        (None, columns) => Err(Refusal::new(
            Code::BadAsk,
            format!(
                "{}{name} carries {}; name the column to draw",
                store::CUSTOM,
                columns.join(", ")
            ),
        )),
    }
}

/// The bound column stepped over `bars`: one point per bar, carrying the newest
/// released row forward.
///
/// A row is released at bar `b` once its availability instant is at or before
/// `b.time` — so yesterday's high is one row drawn across today, and a series on
/// the bars' own timeframe degenerates to exact matches. Before the first
/// released row there is no point at all; rows past the last bar draw nothing. A
/// timeframe mismatch is not a refusal.
#[must_use]
pub fn step_series(name: &str, bound: &Bound, bars: &[Bar]) -> Series {
    let released = released(bound);
    let mut next = 0;
    let mut held: Option<f64> = None;
    let mut points = Vec::with_capacity(bars.len());
    for bar in bars {
        while next < released.len() && released[next].0 <= bar.time {
            held = Some(released[next].1);
            next += 1;
        }
        if let Some(value) = held {
            points.push(compute::Point {
                time: bar.time,
                value,
                valid: value.is_finite(),
            });
        }
    }
    Series {
        name: name.to_string(),
        points,
        // The wire never reads a bound series' style: `get/indicators` carries
        // values, and the page colours a chip by its slot.
        style: compute::Style {
            color: 0,
            width: 1.0,
            line_style: compute::LineStyle::Solid,
            render_kind: compute::OutputRenderKind::Line,
        },
    }
}

/// The bound column's `(release instant, value)` rows, sorted by instant.
#[must_use]
pub fn released(bound: &Bound) -> Vec<(i64, f64)> {
    let mut released: Vec<(i64, f64)> = bound
        .table
        .rows
        .iter()
        .filter_map(|row| {
            let at = match &bound.available {
                Some(available) => taji_trading::hub::products::known_at(
                    None,
                    Some((available, &bound.arrived)),
                    &bound.table.columns,
                    row,
                )?,
                None => row.0,
            };
            Some((at, *row.1.get(bound.column)?))
        })
        .collect();
    released.sort_by_key(|(at, _)| *at);
    released
}

/// The bound series a chart `remove_indicator` or `delete_object` names on its
/// own pane: a series lists at `chart/indicators`, so the id read there
/// removes it as `desk/<id>/series` `remove` does.
#[must_use]
pub fn named_by(command: &AgentCommand, bound: &[(SeriesRecord, Bound)]) -> Option<ObjectId> {
    let (pane_id, id) = match command {
        AgentCommand::RemoveIndicator(cmd) => (cmd.pane_id, cmd.id),
        AgentCommand::DeleteObject(cmd) => (cmd.pane_id, cmd.id),
        _ => return None,
    };
    bound
        .iter()
        .any(|(record, _)| record.id == id && record.pane_id == pane_id)
        .then_some(id)
}

/// Takes series `id` off the bound rows and the Desk's records: the pane it
/// drew on, or `None` when nothing is bound under `id`.
pub fn remove(
    bound: &mut Vec<(SeriesRecord, Bound)>,
    records: &mut Vec<SeriesRecord>,
    id: ObjectId,
) -> Option<u32> {
    let pane_id = bound.iter().find(|(record, _)| record.id == id)?.0.pane_id;
    bound.retain(|(record, _)| record.id != id);
    records.retain(|record| record.id != id);
    Some(pane_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use taji_trading::hub::store::{Custom, Origin, Provenance};

    const HOUR: i64 = 3_600;
    const SHA: &str = "aa00000000000000000000000000000000000000000000000000000000000011";

    fn bar(time: i64) -> Bar {
        Bar {
            time,
            open: 1.0,
            high: 2.0,
            low: 0.5,
            close: 1.5,
            volume: 10.0,
        }
    }

    fn written(root: &Path, name: &str, kind: Kind, available: Option<Available>, table: &Table) {
        let provenance = Provenance {
            id: store::custom_id(name, 1),
            origin: Origin::Custom(Custom {
                name: name.to_string(),
                version: 1,
                sha256: SHA.to_string(),
                kind,
                columns: table.columns.clone(),
                source: "a test".to_string(),
                url: None,
                how: None,
                available,
                from_utc: table.rows.first().map(|row| row.0),
                to_utc: table.rows.last().map(|row| row.0),
                arrived: Vec::new(),
            }),
            fetched_at_utc: 0,
            cost_usd: Decimal::ZERO,
            rows: table.rows.len(),
            desk_id: "d".to_string(),
        };
        store::write_table(root, &provenance, table).expect("the rows");
    }

    /// A registration's rule; these tests read no release instant off it.
    fn at_column() -> Available {
        Available::LocalTime {
            local_time: "00:00".to_string(),
            zone: "UTC".to_string(),
        }
    }

    fn one_column() -> Table {
        Table {
            columns: vec!["high".to_string()],
            rows: vec![(HOUR, vec![10.0]), (3 * HOUR, vec![20.0])],
        }
    }

    #[test]
    fn binds_the_only_column_and_refuses_what_cannot_be_drawn() {
        let tmp = tempfile::tempdir().expect("a temp dir");
        let root = tmp.path();
        let bind = |dataset: &str, column: Option<&str>| bind(root, dataset, column);
        written(root, "vix", Kind::Series, Some(at_column()), &one_column());
        let bound = bind("series:vix", None).expect("the one column");
        assert_eq!(bound.column, 0);
        assert_eq!(bound.dataset_id, "series:vix@1");

        assert_eq!(
            bind("series:nope", None)
                .expect_err("nothing registered")
                .code,
            Code::NoDataset
        );
        assert_eq!(
            bind("series:vix", Some("low"))
                .expect_err("no such column")
                .code,
            Code::BadAsk
        );

        let two = Table {
            columns: vec!["high".to_string(), "low".to_string()],
            rows: vec![(HOUR, vec![10.0, 5.0])],
        };
        written(root, "pair", Kind::Series, Some(at_column()), &two);
        assert_eq!(
            bind("series:pair", None).expect_err("two columns").code,
            Code::BadAsk
        );
        assert_eq!(bind("series:pair", Some("low")).expect("named").column, 1);

        let file = Table {
            columns: vec!["high".to_string()],
            rows: vec![(HOUR, vec![1.0])],
        };
        written(root, "doc", Kind::File, None, &file);
        assert_eq!(
            bind("series:doc", None).expect_err("a file").code,
            Code::BadAsk
        );
    }

    /// A store that will not open is not "nothing registered": a boot that
    /// read it as that would drop every bound row.
    #[test]
    fn an_unreadable_store_is_no_missing_dataset() {
        let tmp = tempfile::tempdir().expect("a temp dir");
        let root = tmp.path().join("store");
        std::fs::write(&root, b"not a directory").expect("a file where the store root goes");
        let refused = bind(&root, "series:vix", None).expect_err("the store does not open");
        assert_ne!(refused.code, Code::NoDataset, "{refused:?}");
    }

    #[test]
    fn a_released_row_carries_forward_and_nothing_draws_before_the_first() {
        let bound = Bound {
            dataset_id: "x".to_string(),
            available: None,
            arrived: Vec::new(),
            table: Table {
                columns: vec!["high".to_string()],
                rows: vec![(2 * HOUR, vec![10.0]), (4 * HOUR, vec![20.0])],
            },
            column: 0,
            released: Arc::default(),
            stepped: crate::series::Stepped::default(),
        };
        let bars: Vec<Bar> = (1..=6).map(|n| bar(n * HOUR)).collect();
        let series = step_series("vix.high", &bound, &bars);
        assert_eq!(series.name, "vix.high");
        assert_eq!(
            series
                .points
                .iter()
                .map(|p| (p.time, p.value))
                .collect::<Vec<_>>(),
            vec![
                (2 * HOUR, 10.0),
                (3 * HOUR, 10.0),
                (4 * HOUR, 20.0),
                (5 * HOUR, 20.0),
                (6 * HOUR, 20.0),
            ],
            "nothing before the first released row, and each row carries forward"
        );
    }

    #[test]
    fn a_stepped_series_is_one_handle_until_the_bars_move() {
        let bound = Bound {
            dataset_id: "x".to_string(),
            available: None,
            arrived: Vec::new(),
            table: Table {
                columns: vec!["high".to_string()],
                rows: vec![(2 * HOUR, vec![10.0])],
            },
            column: 0,
            released: Arc::default(),
            stepped: Stepped::default(),
        };
        let mut bars: Vec<Bar> = (1..=4).map(|n| bar(n * HOUR)).collect();
        let handle: Arc<[Bar]> = bars.clone().into();
        let (first, drawn) = stepped("vix.high", &bound, &handle, Some(7));
        assert_eq!(drawn, 3);
        let (again, drawn) = stepped("vix.high", &bound, &handle, Some(7));
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(drawn, 0, "a hit draws nothing");
        // A forming tick: a new handle, the pane's history_rev the same.
        bars[3].close += 1.0;
        let ticked: Arc<[Bar]> = bars.clone().into();
        let (held, drawn) = stepped("vix.high", &bound, &ticked, Some(7));
        assert!(
            Arc::ptr_eq(&first, &held) && drawn == 0,
            "the same history_rev and count, a hit"
        );
        assert!(bound.stepped.holds(&ticked), "the hit keys the new handle");
        bars.push(bar(5 * HOUR));
        let (later, drawn) = stepped("vix.high", &bound, &bars.clone().into(), Some(7));
        assert!(
            !Arc::ptr_eq(&first, &later),
            "a new bar, the same history_rev: draws again"
        );
        assert_eq!((later[0].points.len(), drawn), (4, 4));
        assert_eq!(later[0], step_series("vix.high", &bound, &bars));
    }

    #[test]
    fn a_stepped_series_with_no_rev_draws_again_over_another_handle() {
        let bound = Bound {
            dataset_id: "x".to_string(),
            available: None,
            arrived: Vec::new(),
            table: Table {
                columns: vec!["high".to_string()],
                rows: vec![(2 * HOUR, vec![10.0])],
            },
            column: 0,
            released: Arc::default(),
            stepped: Stepped::default(),
        };
        let gappy: Vec<Bar> = [1, 3, 4, 5].map(|n| bar(n * HOUR)).to_vec();
        let other: Vec<Bar> = [1, 2, 4, 5].map(|n| bar(n * HOUR)).to_vec();
        let gappy: Arc<[Bar]> = gappy.into();
        let (first, _) = stepped("vix.high", &bound, &gappy, None);
        let (same, drawn) = stepped("vix.high", &bound, &gappy, None);
        assert!(
            Arc::ptr_eq(&first, &same) && drawn == 0,
            "no rev, the same handle hits"
        );
        let (second, drawn) = stepped("vix.high", &bound, &other.clone().into(), None);
        assert!(
            !Arc::ptr_eq(&first, &second),
            "same length and ends, no rev: another handle draws again"
        );
        assert_eq!(drawn, 3);
        assert_eq!(second[0], step_series("vix.high", &bound, &other));
    }

    #[test]
    fn a_rule_withholds_a_row_until_its_instant_has_passed() {
        let bound = Bound {
            dataset_id: "x".to_string(),
            available: Some(Available::Column {
                column: "at".to_string(),
            }),
            arrived: Vec::new(),
            table: Table {
                columns: vec!["high".to_string(), "at".to_string()],
                rows: vec![(HOUR, vec![10.0, (3 * HOUR) as f64])],
            },
            column: 0,
            released: Arc::default(),
            stepped: crate::series::Stepped::default(),
        };
        let bars: Vec<Bar> = (1..=4).map(|n| bar(n * HOUR)).collect();
        let series = step_series("x.high", &bound, &bars);
        assert_eq!(
            series.points.first().map(|p| p.time),
            Some(3 * HOUR),
            "the row stamped at 1h is knowable at 3h, not before"
        );
        assert_eq!(series.points.len(), 2);
    }

    /// A series lists at `chart/indicators`, so the id read there removes it,
    /// through `remove_indicator` and `delete_object` alike, off the bound rows
    /// and the Desk's records both; an id that is not a series is the chart's.
    #[test]
    fn a_chart_remove_naming_a_series_removes_it() {
        let cache = tempfile::tempdir().expect("a temp dir");
        written(
            cache.path(),
            "vix",
            Kind::Series,
            Some(at_column()),
            &one_column(),
        );
        let (mut stack, pane_id) = crate::tree::tests::stack_with_pane("equity:SPY");
        let desk = stack.active_mut().expect("the fixture desk");
        let mut bound = Vec::new();
        let listed = |tree: &crate::tree::Tree| -> Vec<String> {
            tree.read(&tree.chart_path(pane_id, "indicators"))
                .and_then(|rows| rows.as_array().cloned())
                .expect("the indicators node")
                .iter()
                .filter_map(|row| row["id"].as_str().map(str::to_string))
                .collect()
        };
        for tool in ["remove_indicator", "delete_object"] {
            let record = SeriesRecord {
                id: ObjectId::new(),
                pane_id,
                dataset: "series:vix".to_string(),
                column: "high".to_string(),
            };
            let resolved = bind(cache.path(), "series:vix", None).expect("vix");
            bound.push((record.clone(), resolved));
            desk.series.push(record.clone());
            let id = record.id.0.to_string();
            let tree = crate::tree::Tree::from_desk(desk).with_series(&bound);
            assert_eq!(listed(&tree), vec![id.clone()], "{tool}");

            let command = taji_chart_objects::ingest_chart_command(
                &format!("chart.{tool}"),
                &serde_json::json!({ "pane_id": pane_id, "id": id }),
            )
            .expect("the gate takes it");
            let named = named_by(&command, &bound).expect("the id is a series");
            assert_eq!(remove(&mut bound, &mut desk.series, named), Some(pane_id));

            assert!(bound.is_empty() && desk.series.is_empty(), "{tool}");
            let tree = crate::tree::Tree::from_desk(desk).with_series(&bound);
            assert!(listed(&tree).is_empty(), "{tool}");
            let series = tree
                .read(&format!("desk/{}/series", desk.id))
                .expect("the series node");
            assert_eq!(series, serde_json::json!([]), "{tool}");
        }

        let other = taji_chart_objects::ingest_chart_command(
            "chart.remove_indicator",
            &serde_json::json!({ "pane_id": pane_id, "id": ObjectId::new().0.to_string() }),
        )
        .expect("the gate takes it");
        assert_eq!(named_by(&other, &bound), None);
    }
}
