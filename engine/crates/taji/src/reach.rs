//! A stored table's values as an alert or a watchlist column reads them
//! (`{tool}`, T13): each table held once per compute, per Desk, read off disk
//! at the first ask ([`crate::study::runs::stored`]) and dropped where its
//! compute frames `changed desk/<id>/tables/<tid>` ([`Reach::computed`]), so
//! the poll pass sees each new `computed_utc` without waiting on the study
//! thread. And a product column's value on each listed symbol (`{product}`):
//! [`Cells`] reads each product once per symbol and words, off the app loop on
//! `Lane::Bulk`, every [`REREAD`] and at once on a list or column change,
//! through the alert's read ([`crate::indicators::ProductRows::read_on`], cut
//! by [`crate::indicators::ProductRows::as_of`]); each cell lands in [`Reach`]
//! without the poll waiting.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use taji_brokerage::{DataProduct, Subject};
use taji_chart_objects::DeskId;
use taji_pane_layout::{ProductColumn, ToolColumn};

use crate::indicators::{ProductRows, REREAD, ReadProducts, product_column, query_words};
use crate::table::{Table, TableCell};

/// The pseudo-column naming a row's 1-based place in its ranked table.
pub const RANK: &str = "rank";

/// Each Desk's stored tables as last read, `None` for one not stored, and
/// each product cell as last landed; clones share both.
#[derive(Clone, Default)]
pub struct Reach {
    tables: Arc<Mutex<Held>>,
    cells: Arc<Mutex<HashMap<Cell, Landed>>>,
}

/// A product cell as landed: its value, or why its read was refused where it
/// holds no row.
type Landed = Result<TableCell, String>;

/// Each table by Desk and id.
type Held = HashMap<(DeskId, String), Option<Arc<Table>>>;

/// A product column, as all but its label tells it apart (its words as
/// stored, canonical), on a symbol.
type Cell = (Named, Subject);
type Named = (String, String, String);

/// One product read: its name, its canonical words, the symbol.
type Read = (String, String, Subject);

fn named(column: &ProductColumn) -> Named {
    let words = serde_json::to_string(&column.words).unwrap_or_default();
    (column.name.clone(), column.column.clone(), words)
}

impl Reach {
    /// `desk`'s table `id` as stored under `dir`, read at the first ask
    /// after its last compute.
    #[must_use]
    pub fn table(&self, desk: DeskId, dir: &Path, id: &str) -> Option<Arc<Table>> {
        // Read under the lock: a compute that lands mid-read drops after
        // this insert, never before it, so no older table outlives it.
        let mut held = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        (held.entry((desk, id.to_owned())))
            .or_insert_with(|| stored(dir, id).map(Arc::new))
            .clone()
    }

    /// `desk`'s table `id` computed again: the next ask reads it.
    pub fn computed(&self, desk: DeskId, id: &str) {
        let mut held = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        held.remove(&(desk, id.to_owned()));
    }

    /// `column` on `symbol` as last landed; `None` for no row, a null cell,
    /// a refused read ([`Self::refused`]), or none landed yet.
    #[must_use]
    pub fn product(&self, column: &ProductColumn, symbol: &Subject) -> Option<TableCell> {
        (self.cells().get(&(named(column), symbol.clone()))).and_then(|landed| landed.clone().ok())
    }

    /// Why `column`'s read on `symbol` was refused, where it holds no row.
    #[must_use]
    pub fn refused(&self, column: &ProductColumn, symbol: &Subject) -> Option<String> {
        (self.cells().get(&(named(column), symbol.clone()))).and_then(|landed| landed.clone().err())
    }

    fn cells(&self) -> std::sync::MutexGuard<'_, HashMap<Cell, Landed>> {
        self.cells.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The pass over every listed symbol's product cells: one running at a time,
/// its cells landing as each read ends.
#[derive(Default)]
pub struct Cells {
    /// Each product's rows by name, canonical words and symbol, from the
    /// newest knowable at the last pass on.
    rows: Arc<Mutex<HashMap<Read, ProductRows>>>,
    /// The cells the last pass read, and when it began.
    asked: BTreeMap<Cell, ProductColumn>,
    at: Option<Instant>,
    landing: Option<Receiver<(Cell, Option<Landed>)>>,
}

impl Cells {
    /// The running pass's cells landed in `reach` so far; the symbols whose
    /// cell moved.
    pub fn land(&mut self, reach: &Reach) -> HashSet<Subject> {
        let mut moved = HashSet::new();
        while let Some(landing) = &self.landing {
            match landing.try_recv() {
                Ok((cell, value)) => {
                    let mut cells = reach.cells();
                    let changed = match value {
                        Some(value) => cells.insert(cell.clone(), value.clone()) != Some(value),
                        None => cells.remove(&cell).is_some(),
                    };
                    if changed {
                        moved.insert(cell.1);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.landing = None,
            }
        }
        moved
    }

    /// A pass over `wanted`, each listed symbol under each product column,
    /// read through `read` as of UTC second `at`, unless one runs: at once
    /// when `wanted` changed, else every [`REREAD`] from `now`. Cells no
    /// longer wanted leave `reach`.
    pub fn ask(
        &mut self,
        wanted: impl IntoIterator<Item = (ProductColumn, Subject)>,
        reach: &Reach,
        read: impl FnOnce() -> ReadProducts,
        at: i64,
        now: Instant,
    ) {
        let wanted: BTreeMap<Cell, ProductColumn> = (wanted.into_iter())
            .map(|(column, symbol)| ((named(&column), symbol), column))
            .collect();
        if wanted.is_empty() {
            reach.cells().clear();
            (self.asked, self.at) = (wanted, None);
            return;
        }
        let fresh = self.at.is_some_and(|was| now.duration_since(was) < REREAD);
        if self.landing.is_some() || (fresh && wanted == self.asked) {
            return;
        }
        reach.cells().retain(|cell, _| wanted.contains_key(cell));
        let mut reads: BTreeMap<Read, Vec<(Cell, ProductColumn)>> = BTreeMap::new();
        for (cell, column) in &wanted {
            let ((name, _, words), symbol) = cell;
            (reads.entry((name.clone(), words.clone(), symbol.clone())))
                .or_default()
                .push((cell.clone(), column.clone()));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (rows, read) = (self.rows.clone(), read());
        std::thread::spawn(move || {
            let mut rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
            rows.retain(|key, _| reads.contains_key(key));
            for (key, columns) in reads {
                let held = rows.entry(key.clone()).or_default();
                let landed = pass(held, &read, &key.2, &columns, at);
                for cell in landed {
                    if tx.send(cell).is_err() {
                        return;
                    }
                }
            }
        });
        (self.asked, self.at, self.landing) = (wanted, Some(now), Some(rx));
    }
}

/// `held`, one product's rows on `symbol` under one set of words, read on
/// through `read` and cut at `at`: each of `columns`' cell, the read's
/// refusal where no row is knowable by `at`, else a null for no row, a null
/// cell, or a column that does not check.
fn pass(
    held: &mut ProductRows,
    read: &ReadProducts,
    symbol: &Subject,
    columns: &[(Cell, ProductColumn)],
    at: i64,
) -> Vec<(Cell, Option<Landed>)> {
    let picks: Vec<_> = (columns.iter())
        .map(|(cell, column)| (cell.clone(), product_column(column)))
        .collect();
    let name = &columns[0].1.name;
    let refused =
        (picks.iter().find_map(|(_, pick)| pick.as_ref().ok())).and_then(|(picked, words)| {
            read_on(held, read, (symbol, name, words), &picked.columns).err()
        });
    let row = held.as_of_at(at);
    let provider = held.provider().map(str::to_owned);
    let cells = (picks.into_iter())
        .map(|(cell, pick)| {
            let value = (pick.ok().zip(row))
                .map(|((picked, _), (knowable, row))| (picked.one(Some(row)), knowable))
                .filter(|(value, _)| value.is_finite())
                .map(|(value, at_utc)| TableCell {
                    value,
                    provider: provider.clone(),
                    at_utc,
                });
            let landed = match (value, &refused) {
                (Some(value), _) => Some(Ok(value)),
                (None, Some(why)) if row.is_none() => Some(Err(why.clone())),
                (None, _) => None,
            };
            (cell, landed)
        })
        .collect();
    held.keep_from(at);
    cells
}

/// `held` read on, whole from the epoch when it holds none: a cell is the
/// newest row, however old.
fn read_on(
    held: &mut ProductRows,
    read: &ReadProducts,
    (symbol, name, words): (&Subject, &str, &str),
    columns: &[(String, crate::indicators::Served)],
) -> Result<(), String> {
    let product = DataProduct::of_wire(name).ok_or_else(|| format!("no product {name}"))?;
    let words = query_words(words);
    let (from, rows) =
        ProductRows::read_on(read, (symbol, product, &words), columns, held.newest(), 0)?;
    held.replace_from(from, &rows);
    Ok(())
}

/// The table `id` stored under `dir`; `None` for an id that is no table's
/// UUID, which never names a path.
#[must_use]
pub fn stored(dir: &Path, id: &str) -> Option<Table> {
    crate::study::runs::stored(dir, uuid::Uuid::parse_str(id).ok()?)
}

/// `<table title> · <column label>` for `column` on `table`, its stored table.
///
/// # Errors
/// No table stored, no such column, or `rank` on a table no rank scored.
pub fn label(column: &ToolColumn, table: Option<&Table>) -> Result<String, String> {
    let table = table.ok_or_else(|| format!("no stored table {}", column.table))?;
    let label = if column.column == RANK {
        if table.rank.is_none() {
            return Err(format!("table {} is not ranked", column.table));
        }
        "Rank"
    } else {
        (table.columns.iter())
            .find(|held| held.name == column.column)
            .map(|held| held.label.as_str())
            .ok_or_else(|| format!("table {} has no column {}", column.table, column.column))?
    };
    Ok(format!("{} · {label}", table.title))
}

/// `column`'s cell on `symbol`'s row of `table`, or for [`RANK`] the row's
/// 1-based place among the rows its rank scored, as of the table's compute.
/// `None` for a symbol with no row, a null cell, or a row the rank could not
/// score.
#[must_use]
pub fn cell(table: &Table, column: &str, symbol: &str) -> Option<TableCell> {
    let at = table.rows.iter().position(|row| row.symbol == symbol)?;
    let cells = &table.rows[at].cells;
    let value = |c: usize| cells.get(c)?.as_ref();
    if column == RANK {
        table.rank.as_ref()?;
        // The score is the last column; a row it is null on is sorted last, unranked.
        value(table.columns.len().checked_sub(1)?)?;
        return Some(TableCell {
            value: (at + 1) as f64,
            provider: None,
            at_utc: table.computed_utc,
        });
    }
    let c = table.columns.iter().position(|held| held.name == column)?;
    value(c).cloned()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::table::{TableColumn, TableRow};
    use serde_json::json;
    use std::time::Duration;
    use taji_pane_layout::{Fired, Repeat, ToolJudged, Watch};

    const AAPL: &str = "equity:AAPL";

    /// A table ranked by `score`, its rows in rank order, AAPL's place
    /// `place` (absent at 0), computed at `at`.
    pub(crate) fn ranked(id: &str, at: i64, place: usize) -> Table {
        let column = |name: &str, label: &str| TableColumn {
            name: name.into(),
            label: label.into(),
            unit: None,
            how: String::new(),
            origin: None,
        };
        let mut symbols: Vec<String> = (1..=8).map(|n| format!("equity:S{n}")).collect();
        if place > 0 {
            symbols.insert(place - 1, AAPL.into());
        }
        let rows = (symbols.into_iter().enumerate())
            .map(|(i, symbol)| TableRow {
                symbol,
                cells: [10.0 - i as f64, 1.0 / (i + 1) as f64]
                    .map(|value| {
                        Some(TableCell {
                            value,
                            provider: None,
                            at_utc: at,
                        })
                    })
                    .to_vec(),
            })
            .collect();
        Table {
            id: id.into(),
            spec: serde_json::from_value(json!({"universe": {"list": []}, "columns": []}))
                .expect("a spec"),
            rank: Some(
                serde_json::from_value(json!({"of": "t", "weights": {"gap": 1}})).expect("a rank"),
            ),
            title: "Movers".into(),
            computed_utc: at,
            columns: vec![column("gap", "Gap"), column("score", "Score")],
            rows,
            filtered: 0,
            gaps: Vec::new(),
            assumed: Vec::new(),
            due: crate::study::runs::Due::Close,
            reading: None,
        }
    }

    /// `table` stored under `dir` as its compute stores it.
    pub(crate) fn store(dir: &Path, table: &Table) {
        let path = dir.join(crate::desks_dir::TABLES);
        std::fs::create_dir_all(&path).unwrap();
        let body = serde_json::to_vec(table).unwrap();
        std::fs::write(path.join(format!("{}.json", table.id)), body).unwrap();
    }

    /// An alert on AAPL entering `id`'s top five, added (labelled and
    /// seeded) beside the table `reach` holds.
    fn top_five(reach: &Reach, desk: DeskId, dir: &Path, id: &str) -> Watch {
        let body = json!({"symbol": AAPL, "when": "below", "price": 6,
            "of": {"tool": {"table": id, "column": "rank", "label": "mine"}}});
        let (trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("adds");
        let mut watch = crate::watches::new(trigger, alert, 0);
        crate::watches::tooled(&mut watch, reach.table(desk, dir, id).as_deref())
            .expect("a stored table's rank");
        watch
    }

    /// A Desk's table `id`, stored and dropped as its compute does
    /// ([`Desk::compute`]), and polled as the poll pass judges it
    /// ([`Desk::poll`]: a second poll of one compute never fires).
    struct Desk {
        dir: tempfile::TempDir,
        desk: DeskId,
        id: String,
        reach: Reach,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                desk: DeskId::new(),
                id: taji_types::ids::mint("table").to_string(),
                reach: Reach::default(),
            }
        }

        fn compute(&self, at: i64, place: usize) {
            store(self.dir.path(), &ranked(&self.id, at, place));
            self.reach.computed(self.desk, &self.id);
        }

        fn poll(&self, watch: &mut Watch, now: i64) -> Option<Fired> {
            let table = self.reach.table(self.desk, self.dir.path(), &self.id);
            let zone = jiff::tz::TimeZone::UTC;
            let fired = crate::watches::tool_trip(watch, table.as_deref(), Some(100.0), now, &zone);
            let again =
                crate::watches::tool_trip(watch, table.as_deref(), Some(100.0), now + 1, &zone);
            assert!(again.is_none(), "one judgement per compute");
            fired
        }

        fn watch(&self) -> Watch {
            top_five(&self.reach, self.desk, self.dir.path(), &self.id)
        }
    }

    #[test]
    fn entering_the_top_five_fires_once_and_staying_does_not() {
        let desk = Desk::new();
        desk.compute(1_000, 7);
        let mut watch = desk.watch();
        watch.alert.repeat = Repeat::Every;
        assert_eq!(desk.poll(&mut watch, 1_001), None, "outside at add");
        desk.compute(2_000, 3);
        let fired = desk.poll(&mut watch, 2_001).expect("entered");
        assert_eq!((fired.at_utc, fired.price), (2_001, Some(100.0)));
        desk.compute(3_000, 1);
        assert_eq!(desk.poll(&mut watch, 3_001), None, "stayed in");
        assert_eq!(watch.fires.len(), 1);
    }

    #[test]
    fn leaving_and_re_entering_fires_again() {
        let desk = Desk::new();
        desk.compute(1_000, 8);
        let mut watch = desk.watch();
        watch.alert.repeat = Repeat::Every;
        let mut fired = Vec::new();
        for (at, place) in [(2_000, 2), (3_000, 6), (4_000, 0), (5_000, 5), (6_000, 4)] {
            desk.compute(at, place);
            fired.extend(desk.poll(&mut watch, at + 1).map(|fire| fire.at_utc));
        }
        assert_eq!(fired, [2_001, 5_001]);
    }

    #[test]
    fn an_absent_row_holds_nothing() {
        let desk = Desk::new();
        desk.compute(1_000, 2);
        let mut watch = desk.watch();
        watch.alert.repeat = Repeat::Every;
        assert_eq!(watch.tool.map(|judged| judged.held), Some(true));
        desk.compute(2_000, 0);
        assert_eq!(desk.poll(&mut watch, 2_001), None);
        assert_eq!(watch.tool.map(|judged| judged.held), Some(false));
        let table = desk.reach.table(desk.desk, desk.dir.path(), &desk.id);
        assert_eq!(cell(table.as_deref().unwrap(), RANK, AAPL), None);
        assert_eq!(cell(table.as_deref().unwrap(), "gap", AAPL), None);
        desk.compute(3_000, 1);
        assert!(desk.poll(&mut watch, 3_001).is_some(), "back in");
    }

    #[test]
    fn a_restart_neither_refires_nor_misses() {
        let desk = Desk::new();
        desk.compute(1_000, 7);
        let mut watch = desk.watch();
        watch.alert.repeat = Repeat::Every;
        desk.compute(2_000, 2);
        assert!(desk.poll(&mut watch, 2_001).is_some());
        let restart = |watch: &Watch| -> Watch {
            serde_json::from_value(serde_json::to_value(watch).unwrap()).unwrap()
        };
        // Down with no compute since: the held table is judged already.
        let mut watch = restart(&watch);
        let desk = Desk {
            reach: Reach::default(),
            ..desk
        };
        assert_eq!(desk.poll(&mut watch, 2_500), None, "no refire");
        desk.compute(3_000, 9);
        assert_eq!(desk.poll(&mut watch, 3_001), None, "left");
        // A compute while down that enters is heard at the first poll up.
        let mut watch = restart(&watch);
        desk.compute(4_000, 1);
        let desk = Desk {
            reach: Reach::default(),
            ..desk
        };
        assert!(desk.poll(&mut watch, 4_500).is_some(), "no miss");
    }

    #[test]
    fn an_alert_added_beside_a_computed_table_fires_neither_at_add_nor_on_staying() {
        let desk = Desk::new();
        desk.compute(1_000, 2);
        let mut watch = desk.watch();
        assert_eq!(
            watch.tool,
            Some(ToolJudged {
                computed_utc: 1_000,
                held: true
            })
        );
        assert!(watch.fires.is_empty());
        assert_eq!(desk.poll(&mut watch, 1_001), None);
        desk.compute(2_000, 4);
        assert_eq!(
            desk.poll(&mut watch, 2_001),
            None,
            "held at add, holds still"
        );
    }

    #[test]
    fn a_table_never_computed_seeds_none_and_its_first_compute_fires_nothing() {
        let desk = Desk::new();
        desk.compute(0, 1);
        let mut watch = desk.watch();
        assert_eq!(watch.tool, None);
        assert_eq!(
            desk.poll(&mut watch, 1),
            None,
            "a planted table judges nothing"
        );
        assert_eq!(watch.tool, None);
        desk.compute(1_000, 1);
        assert_eq!(
            desk.poll(&mut watch, 1_001),
            None,
            "the first compute seeds"
        );
        assert_eq!(watch.tool.map(|judged| judged.held), Some(true));
        desk.compute(2_000, 9);
        desk.poll(&mut watch, 2_001);
        desk.compute(3_000, 3);
        assert!(
            desk.poll(&mut watch, 3_001).is_some(),
            "an entry after the seed"
        );
    }

    #[test]
    fn a_held_table_is_read_once_per_compute() {
        let desk = Desk::new();
        desk.compute(1_000, 1);
        let first = desk
            .reach
            .table(desk.desk, desk.dir.path(), &desk.id)
            .unwrap();
        store(desk.dir.path(), &ranked(&desk.id, 2_000, 1));
        let held = desk
            .reach
            .table(desk.desk, desk.dir.path(), &desk.id)
            .unwrap();
        assert!(Arc::ptr_eq(&first, &held), "no re-read before its frame");
        desk.reach.computed(desk.desk, &desk.id);
        let read = desk
            .reach
            .table(desk.desk, desk.dir.path(), &desk.id)
            .unwrap();
        assert_eq!(read.computed_utc, 2_000);
        assert!(
            desk.reach
                .table(desk.desk, desk.dir.path(), "../x")
                .is_none()
        );
    }

    #[test]
    fn a_cell_is_its_rows_and_rank_its_scored_place() {
        let mut table = ranked("t", 1, 3);
        let value = |table: &Table, column: &str, symbol: &str| {
            cell(table, column, symbol).map(|cell| cell.value)
        };
        assert_eq!(
            cell(&table, RANK, AAPL),
            Some(TableCell {
                value: 3.0,
                provider: None,
                at_utc: 1
            })
        );
        assert_eq!(value(&table, "gap", AAPL), Some(8.0));
        assert_eq!(value(&table, "nope", AAPL), None);
        table.rows[2].cells[1] = None;
        assert_eq!(value(&table, RANK, AAPL), None, "unscored");
        table.rank = None;
        assert_eq!(value(&table, RANK, "equity:S1"), None, "unranked");
    }

    /// `toy-k7.levels`, registered once: a knowable instant, a time and two
    /// walls, `put_wall` nullable; it takes no word.
    pub(crate) fn levels() -> DataProduct {
        static TOY: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        *TOY.get_or_init(|| {
            use arrow::datatypes::{DataType, Field, Schema};
            crate::plugin::declare_product_words("toy-k7.levels", Vec::new());
            DataProduct::register(
                "toy-k7.levels",
                "Toy levels.",
                &[],
                Arc::new(Schema::new(vec![
                    Field::new("knowable_utc", DataType::Int64, false),
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("call_wall", DataType::Float64, false),
                    Field::new("put_wall", DataType::Float64, true),
                ])),
            )
            .expect("registers")
        })
    }

    /// `column` of [`levels`].
    pub(crate) fn wall(column: &str) -> ProductColumn {
        levels();
        ProductColumn {
            name: "toy-k7.levels".into(),
            column: column.into(),
            words: BTreeMap::new(),
            label: None,
        }
    }

    /// A hub fake: each symbol's [`levels`] rows, answered from a read's
    /// `from` on by provider `toy`, each read counted, every read waiting
    /// while `gate` is shut.
    #[derive(Clone, Default)]
    pub(crate) struct Hub {
        pub(crate) rows: Arc<Mutex<HashMap<String, Vec<serde_json::Value>>>>,
        pub(crate) reads: Arc<Mutex<Vec<(String, i64)>>>,
        /// Each symbol whose read is refused, with the hub's words.
        pub(crate) refuse: Arc<Mutex<HashMap<String, String>>>,
        gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }

    impl Hub {
        /// `symbol`'s row knowable at `at` (stamped then), its walls.
        pub(crate) fn row(&self, symbol: &str, at: i64, call: f64, put: Option<f64>) {
            let row = json!({"knowable_utc": at, "ts_utc": at, "call_wall": call, "put_wall": put});
            let mut rows = self.rows.lock().unwrap();
            rows.entry(symbol.into()).or_default().push(row);
        }

        pub(crate) fn reader(&self) -> ReadProducts {
            let hub = self.clone();
            Arc::new(move |item, product, _, from| {
                let (shut, open) = &*hub.gate;
                drop(open.wait_while(shut.lock().unwrap(), |shut| *shut).unwrap());
                hub.reads.lock().unwrap().push((item.to_string(), from));
                if let Some(why) = hub.refuse.lock().unwrap().get(&item.to_string()) {
                    return Err(why.clone());
                }
                let rows: Vec<_> = (hub.rows.lock().unwrap().get(&item.to_string()))
                    .into_iter()
                    .flatten()
                    .filter(|row| row["ts_utc"].as_i64() >= Some(from))
                    .cloned()
                    .collect();
                Ok(crate::indicators::ProductAnswer {
                    batches: vec![product.batch(&json!(rows))?],
                    providers: vec!["toy".into()],
                    pending: false,
                })
            })
        }

        fn shut(&self, shut: bool) {
            *self.gate.0.lock().unwrap() = shut;
            self.gate.1.notify_all();
        }

        fn reads(&self) -> usize {
            self.reads.lock().unwrap().len()
        }
    }

    /// `cells`' running pass landed whole in `reach`; the symbols it moved.
    pub(crate) fn landed(cells: &mut Cells, reach: &Reach) -> HashSet<Subject> {
        let mut moved = HashSet::new();
        let until = Instant::now() + Duration::from_secs(10);
        while cells.landing.is_some() {
            assert!(Instant::now() < until, "the pass never ended");
            moved.extend(cells.land(reach));
            std::thread::yield_now();
        }
        moved
    }

    fn listed(columns: &[&str], symbols: &[&str]) -> Vec<(ProductColumn, Subject)> {
        (columns.iter())
            .flat_map(|c| symbols.iter().map(|s| (wall(c), crate::it(s))))
            .collect()
    }

    #[test]
    fn a_product_cell_lands_after_one_pass_off_one_read_per_symbol() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        hub.row(AAPL, 100, 5.0, Some(2.0));
        hub.row(AAPL, 300, 7.0, Some(3.0));
        let now = Instant::now();
        cells.ask(
            listed(&["call_wall", "put_wall"], &[AAPL]),
            &reach,
            || hub.reader(),
            200,
            now,
        );
        assert_eq!(landed(&mut cells, &reach), HashSet::from([crate::it(AAPL)]));
        let at_100 = |value| {
            Some(TableCell {
                value,
                provider: Some("toy".into()),
                at_utc: 100,
            })
        };
        let aapl = crate::it(AAPL);
        assert_eq!(
            reach.product(&wall("call_wall"), &aapl),
            at_100(5.0),
            "knowable by 200"
        );
        assert_eq!(reach.product(&wall("put_wall"), &aapl), at_100(2.0));
        assert_eq!(hub.reads(), 1, "two columns of one product, one read");
        let held = cells.rows.lock().unwrap();
        let rows = held.values().next().expect("held");
        assert_eq!(
            rows.as_of(i64::MAX).map(|row| row[2]),
            Some(7.0),
            "a later row stays"
        );
    }

    #[test]
    fn a_symbol_with_no_row_or_a_null_cell_is_null() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        hub.row(AAPL, 100, 5.0, None);
        hub.row("equity:TSLA", 300, 9.0, Some(1.0));
        let now = Instant::now();
        let symbols = [AAPL, "equity:MSFT", "equity:TSLA"];
        cells.ask(
            listed(&["call_wall", "put_wall"], &symbols),
            &reach,
            || hub.reader(),
            200,
            now,
        );
        landed(&mut cells, &reach);
        let cell = |column, symbol| {
            reach
                .product(&wall(column), &crate::it(symbol))
                .map(|c| c.value)
        };
        assert_eq!(cell("call_wall", AAPL), Some(5.0));
        assert_eq!(cell("put_wall", AAPL), None, "a null cell");
        assert_eq!(cell("call_wall", "equity:MSFT"), None, "no row");
        assert_eq!(cell("call_wall", "equity:TSLA"), None, "none knowable yet");
        // Later rows replace a cell, and a row now null holds nothing.
        hub.row(AAPL, 400, 6.0, Some(4.0));
        hub.row(AAPL, 500, 6.5, None);
        cells.ask(
            listed(&["call_wall", "put_wall"], &symbols),
            &reach,
            || hub.reader(),
            600,
            now + REREAD,
        );
        landed(&mut cells, &reach);
        assert_eq!(
            (cell("call_wall", AAPL), cell("put_wall", AAPL)),
            (Some(6.5), None)
        );
        assert_eq!(cell("call_wall", "equity:TSLA"), Some(9.0));
    }

    /// A refused read draws its refusal where no row is held, never an empty
    /// cell; a held row still draws, and a read served again clears it.
    #[test]
    fn a_refused_read_is_its_refusal_not_an_empty_cell() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        let why = "toy: not_served: serves no equity toy-k7.levels";
        hub.row(AAPL, 100, 5.0, Some(1.0));
        hub.refuse
            .lock()
            .unwrap()
            .insert("equity:MSFT".into(), why.into());
        let now = Instant::now();
        let symbols = [AAPL, "equity:MSFT"];
        let pass = |cells: &mut Cells, after| {
            cells.ask(
                listed(&["call_wall"], &symbols),
                &reach,
                || hub.reader(),
                200,
                now + after,
            );
            landed(cells, &reach);
        };
        pass(&mut cells, Duration::ZERO);
        let msft = crate::it("equity:MSFT");
        assert_eq!(reach.product(&wall("call_wall"), &msft), None);
        assert_eq!(
            reach.refused(&wall("call_wall"), &msft).as_deref(),
            Some(why)
        );
        assert_eq!(reach.refused(&wall("call_wall"), &crate::it(AAPL)), None);
        // A refusal over a held row keeps the row.
        hub.refuse.lock().unwrap().insert(AAPL.into(), why.into());
        hub.refuse.lock().unwrap().remove("equity:MSFT");
        hub.row("equity:MSFT", 150, 9.0, None);
        pass(&mut cells, REREAD);
        let aapl = crate::it(AAPL);
        assert_eq!(
            reach.product(&wall("call_wall"), &aapl).map(|c| c.value),
            Some(5.0)
        );
        assert_eq!(reach.refused(&wall("call_wall"), &aapl), None);
        assert_eq!(
            reach.product(&wall("call_wall"), &msft).map(|c| c.value),
            Some(9.0)
        );
        assert_eq!(reach.refused(&wall("call_wall"), &msft), None);
    }

    #[test]
    fn the_poll_never_waits_on_the_pass() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        hub.row(AAPL, 100, 5.0, None);
        hub.shut(true);
        let now = Instant::now();
        let polled = Instant::now();
        cells.ask(
            listed(&["call_wall"], &[AAPL]),
            &reach,
            || hub.reader(),
            200,
            now,
        );
        assert!(cells.land(&reach).is_empty(), "nothing yet");
        cells.ask(
            listed(&["call_wall"], &[AAPL, "equity:MSFT"]),
            &reach,
            || hub.reader(),
            200,
            now,
        );
        assert!(cells.land(&reach).is_empty());
        assert!(
            polled.elapsed() < Duration::from_secs(1),
            "{:?}",
            polled.elapsed()
        );
        assert_eq!(reach.product(&wall("call_wall"), &crate::it(AAPL)), None);
        hub.shut(false);
        landed(&mut cells, &reach);
        assert_eq!(hub.reads(), 1, "one pass at a time");
        assert!(
            reach
                .product(&wall("call_wall"), &crate::it(AAPL))
                .is_some()
        );
    }

    #[test]
    fn a_list_or_column_change_passes_before_the_minute() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        hub.row(AAPL, 100, 5.0, Some(1.0));
        let now = Instant::now();
        let ask = |cells: &mut Cells, columns: &[&str], symbols: &[&str], after: u64| {
            let at = Duration::from_secs(after);
            cells.ask(
                listed(columns, symbols),
                &reach,
                || hub.reader(),
                200,
                now + at,
            );
            landed(cells, &reach);
            hub.reads()
        };
        assert_eq!(ask(&mut cells, &["call_wall"], &[AAPL], 0), 1);
        assert_eq!(
            ask(&mut cells, &["call_wall"], &[AAPL], 1),
            1,
            "unchanged: the minute"
        );
        assert_eq!(
            ask(&mut cells, &["call_wall"], &[AAPL, "equity:MSFT"], 2),
            3,
            "a symbol"
        );
        assert_eq!(
            ask(
                &mut cells,
                &["call_wall", "put_wall"],
                &[AAPL, "equity:MSFT"],
                3
            ),
            5,
            "a column"
        );
        assert_eq!(
            ask(
                &mut cells,
                &["call_wall", "put_wall"],
                &[AAPL, "equity:MSFT"],
                63
            ),
            7,
            "the minute"
        );
        let froms: Vec<i64> = (hub.reads.lock().unwrap().iter())
            .filter(|(symbol, _)| symbol == AAPL)
            .map(|(_, from)| *from)
            .collect();
        assert_eq!(froms, [0, 100, 100, 100], "whole, then from the newest row");
        // A column dropped leaves the cells.
        ask(&mut cells, &["put_wall"], &[AAPL], 64);
        assert_eq!(reach.product(&wall("call_wall"), &crate::it(AAPL)), None);
        assert!(reach.product(&wall("put_wall"), &crate::it(AAPL)).is_some());
    }

    /// A product with no stream is read again every [`REREAD`]: a row that
    /// becomes knowable after one pass reaches its cell at the next.
    #[test]
    fn a_streamless_products_row_reaches_its_cell_within_one_reread() {
        let (hub, reach, mut cells) = (Hub::default(), Reach::default(), Cells::default());
        hub.row(AAPL, 100, 5.0, None);
        let now = Instant::now();
        let ask = |cells: &mut Cells, at: i64, after: Duration| {
            let symbols = listed(&["call_wall"], &[AAPL]);
            cells.ask(symbols, &reach, || hub.reader(), at, now + after);
            landed(cells, &reach);
            reach
                .product(&wall("call_wall"), &crate::it(AAPL))
                .map(|c| c.value)
        };
        assert_eq!(ask(&mut cells, 200, Duration::ZERO), Some(5.0));
        hub.row(AAPL, 230, 7.0, None);
        assert_eq!(ask(&mut cells, 260, REREAD), Some(7.0));
    }
}
