//! Studies over the wire. A run reads on a thread of its own with a script
//! lane of its own (`Lane::start()`), so a chart's step never queues behind
//! it (Speed1). [`Runs`] holds each run's progress for
//! `GET /read/desk/<id>/studies`; `studies/run` answers the card when the run
//! ends within [`ANSWER`], else its progress then. A playbook's table runs
//! the same way, held beside the studies, and so does the playbook run itself.
//! A read of one study moves a `path` card's `today` to the latest bar
//! ([`today`]). A kept card's study and a kept table stay current: each is
//! [`Runs::due`] once a close passes its last compute, and
//! [`Runs::refresh`] runs it again under its id. A tool a desk is built
//! with is stored as a run not yet begun and computed by [`Runs::first`].
//! What a desk layout read says of its studies and tables is held in memory
//! ([`Runs::shelf`]).
//! Each run's progress and end frame its read's path.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::{Get, Subject};
use taji_chart_objects::DeskId;
use taji_indicators::stream::Bar;
use taji_indicators_host::IndicatorHost;
use taji_pane_layout::Desk;
use taji_script::Lane;
use taji_trading::ModelEvent;
use taji_trading::hub::HistoryPlane;
use taji_trading::hub::reference::held_implied_move;
use taji_trading::hub::store::Store;
use taji_types::Timeframe;

use super::card::{Card, FORMAT};
use super::run::{self, Carried, Context, Lineage};
use super::shelf::{self, Shelf};
use super::stat::Assumed;
use super::{Horizon, Measure, Spec, feature, near, path};
use crate::data::SubscriptionKey;
use crate::desks_dir::{STUDIES, TABLES};
use crate::playbooks::Playing;
use crate::plugin::readiness::World;
use crate::table::{self, Reading, Table};
use crate::watches::Unread;
use crate::wire::answers::Refusal;
use crate::wire::ws::Stamper;
use crate::wire::{Code, Reply};

/// How long `studies/run` waits for the card before answering progress.
pub const ANSWER: Duration = Duration::from_secs(2);

/// A study as read: its spec, its progress, and its card once it ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StudyRun {
    /// The study's id, which its reads and `cancel` take.
    pub id: String,
    /// The study as it was posted or a playbook wrote it, every default
    /// left out: those are the card's `assumed`; `null` for one stored
    /// that no longer reads, `refused`.
    pub spec: Option<Spec>,
    /// `running`, `done`, `cancelled` or `failed`.
    pub state: RunState,
    /// Symbols read so far; a rank study's, periods ranked.
    pub done: usize,
    /// Symbols the study reads; a rank study's, periods it ranks.
    pub of: usize,
    /// `done` and `cancelled`: what it measured, a symbol a cancel left unread
    /// a gap; `null` otherwise, and for one stored that no longer reads,
    /// `refused`.
    pub card: Option<Card>,
    /// `failed`: why; a kept study whose last run again measured no symbol:
    /// when and why, `card` the one before; `null` otherwise.
    pub reason: Option<String>,
    /// When a card on it was kept, UTC seconds; `null` unkept. A kept study
    /// runs again under its id at each session close, counting since then.
    #[serde(default)]
    pub kept_utc: Option<i64>,
    /// When it runs again while kept, as its last `layout/keep` said.
    #[serde(default)]
    pub due: Due,
    /// How long the run took, milliseconds, once it ended; `null` while it
    /// runs and for a study stored before.
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
    /// 409 `stored_older` where an older Taji stored this study: every read
    /// of its card answers it, and its card's `near` is `null`, its spec or
    /// card `null` where it no longer reads (a spec's says "post it again");
    /// `null` otherwise.
    #[serde(default, skip_deserializing)]
    pub refused: Option<Refusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    Done,
    /// Ended by `cancel`, within one symbol of it.
    Cancelled,
    Failed,
}

/// A Desk's studies: those run since Taji started, then those stored before,
/// oldest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Studies(pub Vec<StudyRun>);

/// A table as its run reads it; the table itself, as far as it is read, at
/// `GET /read/desk/<id>/tables/<table>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TableRun {
    /// The table's id, which its read and `cancel` take.
    pub id: String,
    /// `running`, `done`, `cancelled` or `failed`.
    pub state: RunState,
    /// Symbols read so far.
    pub done: usize,
    /// Symbols in its universe.
    pub of: usize,
    /// `failed`: why; `null` otherwise.
    pub reason: Option<String>,
}

/// A Desk's tables as stored, oldest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Tables(pub Vec<Table>);

/// [`run::ReadBars`] another thread may hold.
pub type SendBars = dyn Fn(&SubscriptionKey, i64, i64) -> Result<super::run::Bars, Unread> + Send;

/// [`super::events::ReadRows`] another thread may hold.
pub type SendRows = dyn Fn(&Get) -> Result<Vec<super::events::Served>, Unread> + Send;

/// What a run reads: each symbol's bars, and product rows.
pub struct Reads {
    pub bars: Box<SendBars>,
    pub rows: Box<SendRows>,
}

/// What every study of one run reads with and stores under.
pub struct Setup {
    pub desk: DeskId,
    /// The desk's directory.
    pub dir: PathBuf,
    pub host: IndicatorHost,
    pub reads: Reads,
    /// What a table reads through, as a product read does.
    pub hub: Arc<dyn HistoryPlane>,
    /// The desk's watchlists by name, the active first: a table's universe.
    pub lists: Vec<(String, Vec<Subject>)>,
    /// What a gap's `would` is judged against.
    pub world: World,
    /// Where the recorder's rows are read.
    pub store: Store,
    pub now: i64,
}

/// Every run since Taji started, by id; clones share it.
#[derive(Clone)]
pub struct Runs {
    studies: Arc<Mutex<HashMap<String, Held>>>,
    tables: Arc<Mutex<HashMap<String, HeldTable>>>,
    playbooks: Arc<Mutex<Playbooks>>,
    /// Each kept view's last compute, by id, read off disk once ([`Self::due`]).
    kept: Arc<Mutex<HashMap<String, Current>>>,
    /// Each kept view's file that did not read, warned of once.
    unread: Arc<Mutex<HashSet<PathBuf>>>,
    /// What a layout read says of each desk's stored studies and tables, by
    /// its directory; empty until it is first read ([`Self::shelf`]).
    shelves: Arc<Mutex<HashMap<PathBuf, Slot>>>,
    /// The stored tables an alert reads, each dropped as it is computed again.
    reach: crate::reach::Reach,
    /// Where each run's progress and end are framed; `None` frames nothing.
    changes: Option<Stamper>,
    /// How long [`Self::answer`] waits for a run's end before answering progress.
    pub(crate) answer: Duration,
    /// What a run's `elapsed_ms` is measured on.
    clock: Arc<dyn Fn() -> Instant + Send + Sync>,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            studies: Arc::default(),
            tables: Arc::default(),
            playbooks: Arc::default(),
            kept: Arc::default(),
            unread: Arc::default(),
            shelves: Arc::default(),
            reach: crate::reach::Reach::default(),
            changes: None,
            answer: ANSWER,
            clock: Arc::new(Instant::now),
        }
    }
}

/// A docked view that stays current: a card's study, or a table, by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Study(String),
    Table(String),
}

impl Kept {
    fn id(&self) -> &str {
        match self {
            Self::Study(id) | Self::Table(id) => id,
        }
    }
}

/// When a kept view runs again, as `layout/keep` asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Due {
    /// At each close of its bars: a study's and a daily table's, each US
    /// equities session close.
    #[default]
    Close,
    /// At 09:00 New York on each US equities session day, ready at the open.
    PreOpen,
}

/// The instants a kept view is due at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closes {
    /// Each US equities session close, the recorder's
    /// ([`crate::recorder::last_close`]): a study's, a table's of daily or
    /// longer bars.
    Session,
    /// Each close of an intraday table's bars, this many seconds long.
    Bars(i64),
    /// Each session day's 09:00 New York ([`crate::recorder::last_pre_open`]).
    PreOpen,
}

impl Closes {
    /// The closes of `timeframe`'s bars.
    #[must_use]
    pub fn of(timeframe: Timeframe) -> Self {
        match timeframe.seconds() {
            secs if secs < 86_400 => Self::Bars(secs),
            _ => Self::Session,
        }
    }

    /// The latest at or before `now`, UTC seconds.
    #[must_use]
    pub fn last(self, now: i64) -> Option<i64> {
        match self {
            Self::Bars(every) => Some(now - now.rem_euclid(every)),
            Self::Session => crate::recorder::last_close(now),
            Self::PreOpen => crate::recorder::last_pre_open(now),
        }
    }
}

/// A kept view as of its last compute.
#[derive(Debug, Clone, Copy)]
struct Current {
    computed: i64,
    closes: Closes,
    /// A run of it again is under way.
    again: bool,
}

/// One desk's shelf, `None` until it is read; held while it is, so a write
/// meanwhile lands on what was read before it.
type Slot = Arc<Mutex<Option<Arc<Shelf>>>>;

/// Each playbook run since Taji started, by id, with its desk.
type Playbooks = HashMap<String, (DeskId, Arc<Mutex<Playing>>)>;

struct Held {
    desk: DeskId,
    lineage: Lineage,
    run: StudyRun,
    cancel: bool,
}

struct HeldTable {
    desk: DeskId,
    run: TableRun,
    /// The table so far, while it runs.
    read: Option<Table>,
    /// What a Keep asked before it was first stored.
    due: Option<Due>,
    cancel: bool,
}

/// What a run on a thread of its own tells the answer waiting on it.
pub enum Note {
    /// A study it runs has started, under this id.
    Started(String),
    /// Its answer as it ended, else why it never started (nothing stored).
    Ended(Result<Reply, String>),
}

impl Runs {
    /// Runs whose progress and ends are sent on `changes`.
    #[must_use]
    pub fn framing(changes: Stamper) -> Self {
        Self {
            changes: Some(changes),
            ..Self::default()
        }
    }

    /// The stored tables an alert reads.
    #[must_use]
    pub fn reach(&self) -> &crate::reach::Reach {
        &self.reach
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Held>> {
        self.studies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tables(&self) -> MutexGuard<'_, HashMap<String, HeldTable>> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn kept(&self) -> MutexGuard<'_, HashMap<String, Current>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shelves(&self) -> MutexGuard<'_, HashMap<PathBuf, Slot>> {
        self.shelves.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the studies and tables stored under `dir`, a desk's directory,
    /// say: read off disk once, then as each run stores one.
    #[must_use]
    pub fn shelf(&self, dir: &Path) -> Arc<Shelf> {
        let slot = self.shelves().entry(dir.to_owned()).or_default().clone();
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        (slot.get_or_insert_with(|| Arc::new(Shelf::load(dir)))).clone()
    }

    /// [`Self::shelf`] of each of `dirs` in turn, on a thread of its own.
    pub fn shelve(&self, dirs: Vec<PathBuf>) {
        let runs = self.clone();
        std::thread::Builder::new()
            .name("taji-shelves".into())
            .spawn(move || {
                for dir in dirs {
                    let _ = runs.shelf(&dir);
                }
            })
            .expect("spawn the shelves' read");
    }

    /// Drops the shelf of `dir`, deleted with its desk.
    pub fn unshelve(&self, dir: &Path) {
        self.shelves().remove(dir);
    }

    /// `put` on the shelf of `dir`, where it was read.
    fn reshelve(&self, dir: &Path, put: impl FnOnce(&mut Shelf)) {
        let Some(slot) = self.shelves().get(dir).cloned() else {
            return;
        };
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shelf) = slot.as_mut() {
            put(Arc::make_mut(shelf));
        }
    }

    /// The study `id` just written under `dir`, on its shelf before a frame
    /// says it moved.
    fn restudied(&self, dir: &Path, id: &str) {
        let read = shelf::study(dir, id);
        self.reshelve(dir, |shelf| shelf.put_study(id, read));
    }

    /// `changed desk/<desk>/<what>/<id>`, where runs are framed.
    fn changed(&self, desk: DeskId, what: &str, id: &str) {
        if let Some(changes) = &self.changes {
            changes.send(ModelEvent::Changed {
                path: format!("desk/{desk}/{what}/{id}"),
            });
        }
    }

    /// `desk`'s layout, badge and catalog, which read a study's verdict off
    /// its stored studies and tables: framed when a run ends or a table is
    /// stored, not as it progresses.
    fn verdict_moved(&self, desk: DeskId) {
        if let Some(changes) = &self.changes {
            for what in ["layout", "badge", "catalog"] {
                changes.send(ModelEvent::Changed {
                    path: format!("desk/{desk}/{what}"),
                });
            }
        }
    }

    /// Computes `spec` as of `setup.now` here, on `lane`, held from its first
    /// progress so reads and [`Self::cancel_table`] find it, `started` told
    /// its id then. The table as stored.
    ///
    /// # Errors
    /// Why it never started, nothing held; or why it failed, held `failed`.
    pub fn table(
        &self,
        setup: &Setup,
        lane: &Lane,
        spec: table::Spec,
        started: &dyn Fn(&str),
    ) -> Result<Table, String> {
        self.computing(setup, lane, started, |cx| {
            table::compute(spec, setup.now, cx)
        })
    }

    /// `desk`'s stored table `id` computed again as of `setup.now` under its
    /// id, as [`Self::table`] computes one.
    ///
    /// # Errors
    /// No table `id` stored, or [`Self::table`]'s.
    pub fn table_again(&self, setup: &Setup, lane: &Lane, id: &str) -> Result<Table, String> {
        let was = (uuid::Uuid::parse_str(id).ok())
            .and_then(|uuid| stored(&setup.dir, uuid))
            .ok_or_else(|| format!("no table {id} stored"))?;
        self.computing(setup, lane, &|_| {}, |cx| {
            table::kept::again(&was, setup.now, cx)
        })
    }

    /// The table `compute` answers on `setup`, held and framed as
    /// [`Self::table`] says.
    fn computing(
        &self,
        setup: &Setup,
        lane: &Lane,
        started: &dyn Fn(&str),
        compute: impl FnOnce(&table::Context) -> Result<Table, String>,
    ) -> Result<Table, String> {
        let (id, going) = (RefCell::new(None), Cell::new(true));
        let progress = |table: &Table, reading: Reading| {
            let read = Table {
                reading: Some(reading),
                ..table.clone()
            };
            if id.borrow().is_none() {
                *id.borrow_mut() = Some(table.id.clone());
                self.begun(setup, &read, reading);
                // Its view opens on the loop, which reads the runs: no lock of theirs is held here.
                started(&table.id);
            }
            {
                let mut held = self.tables();
                let held = (held.get_mut(&table.id)).expect("held from its first progress");
                held.run.done = reading.done;
                held.read = Some(read);
                going.set(!held.cancel);
            }
            self.changed(setup.desk, "tables", &table.id);
            going.get()
        };
        let cx = table::Context {
            desk: setup.desk,
            dir: &setup.dir,
            host: &setup.host,
            lane,
            hub: setup.hub.as_ref(),
            lists: &setup.lists,
            world: &setup.world,
            now: setup.now,
            progress: &progress,
        };
        let computed = compute(&cx);
        let Some(id) = id.into_inner() else {
            return computed;
        };
        // Stored and framed under the runs' lock: a read its frame wakes finds the run ended.
        let mut held = self.tables();
        let held = held.get_mut(&id).expect("held from its first progress");
        held.read = None;
        let computed = computed.and_then(|mut table| {
            table.due = held.due.unwrap_or(table.due);
            self.store(setup.desk, &setup.dir, &mut table)
                .map(|()| table)
        });
        let run = &mut held.run;
        match &computed {
            Ok(_) if going.get() => run.state = RunState::Done,
            Ok(_) => run.state = RunState::Cancelled,
            Err(why) => {
                run.state = RunState::Failed;
                run.reason = Some(why.clone());
                self.changed(setup.desk, "tables", &id);
            }
        }
        computed
    }

    /// `table`, its universe just read, held running on `setup`'s desk, and
    /// on its shelf where it was never stored: a pane on it has its title.
    fn begun(&self, setup: &Setup, table: &Table, Reading { done, of }: Reading) {
        let _ = self.shelf(&setup.dir);
        self.reshelve(&setup.dir, |shelf| {
            if shelf.table(&table.id).is_none() {
                shelf.put_table(table);
            }
        });
        let run = TableRun {
            id: table.id.clone(),
            state: RunState::Running,
            done,
            of,
            reason: None,
        };
        let held = HeldTable {
            desk: setup.desk,
            run,
            read: Some(table.clone()),
            due: None,
            cancel: false,
        };
        self.tables().insert(table.id.clone(), held);
    }

    /// `desk`'s table `id`: as stored under `dir`, else, while its first run
    /// reads, as far as it is read.
    #[must_use]
    pub fn read_table(&self, desk: DeskId, dir: &Path, id: uuid::Uuid) -> Option<Table> {
        // Held first: a run that ends in between is stored by then.
        let read = {
            let held = self.tables();
            (held.get(&id.to_string()).filter(|held| held.desk == desk))
                .and_then(|held| held.read.clone())
        };
        stored(dir, id).or(read)
    }

    /// `table` stored on `desk` under `dir`, the copy [`Self::reach`] holds
    /// dropped and its read framed, and the desk's watchlist, whose tool
    /// columns may read it: the one way a table is stored after its compute,
    /// so no reader keeps a copy its frame did not replace. It keeps the
    /// `due` stored under its id, which a keep may have set as it computed.
    fn store(&self, desk: DeskId, dir: &Path, table: &mut Table) -> Result<(), String> {
        if let Some(was) = uuid::Uuid::parse_str(&table.id)
            .ok()
            .and_then(|id| stored(dir, id))
        {
            table.due = was.due;
        }
        table.store(dir)?;
        self.reshelve(dir, |shelf| shelf.put_table(table));
        self.reach.computed(desk, &table.id);
        self.changed(desk, "tables", &table.id);
        self.verdict_moved(desk);
        if let Some(changes) = &self.changes {
            changes.send(ModelEvent::Changed {
                path: format!("desk/{desk}/watchlist"),
            });
        }
        Ok(())
    }

    /// `table`, a playbook's table computed on `desk`, ranked by `rank` and
    /// stored under `dir` again.
    ///
    /// # Errors
    /// What [`table::ranked`] refuses; the store's refusal.
    pub fn rank(
        &self,
        desk: DeskId,
        dir: &Path,
        table: &mut Table,
        rank: table::Rank,
    ) -> Result<(), String> {
        table::ranked(table, rank)?;
        self.store(desk, dir, table)
    }

    /// Stops `desk`'s running table `id` after the symbol it is reading.
    ///
    /// # Errors
    /// 404 for no table of that id run on this Desk since Taji started, 409
    /// for one no longer running.
    pub fn cancel_table(&self, desk: DeskId, id: &str) -> Result<TableRun, Reply> {
        let mut held = self.tables();
        match held.get_mut(id).filter(|held| held.desk == desk) {
            None => Err(Reply::refusal(
                Code::NotFound,
                format!("no table {id} has run on this desk since Taji started"),
            )),
            Some(held) if held.run.state != RunState::Running => Err(Reply::refusal(
                Code::NotRunning,
                format!("table {id} has ended"),
            )),
            Some(held) => {
                held.cancel = true;
                Ok(held.run.clone())
            }
        }
    }

    /// `desk`'s table run `id`, since Taji started.
    #[must_use]
    pub fn table_run(&self, desk: DeskId, id: &str) -> Option<TableRun> {
        let held = self.tables();
        (held.get(id).filter(|held| held.desk == desk)).map(|held| held.run.clone())
    }

    /// Holds playbook run `id` on `desk`, read back by [`Self::playbook`].
    pub fn hold_playbook(&self, desk: DeskId, id: &str, ran: Arc<Mutex<Playing>>) {
        let mut held = self
            .playbooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.insert(id.to_owned(), (desk, ran));
    }

    /// `desk`'s playbook run `id`, since Taji started.
    #[must_use]
    pub fn playbook(&self, desk: DeskId, id: &str) -> Option<Arc<Mutex<Playing>>> {
        let held = self
            .playbooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (held.get(id).filter(|(on, _)| *on == desk)).map(|(_, ran)| ran.clone())
    }

    /// Runs `spec` on a thread and a script lane of its own. The reply the
    /// connection thread waits on: the run within [`ANSWER`], else its
    /// progress then; a run that never started, 400.
    #[must_use]
    pub fn start(&self, setup: Setup, spec: Spec) -> Reply {
        let (notes, heard) = mpsc::channel();
        let runs = self.clone();
        std::thread::Builder::new()
            .name("taji-study".into())
            .spawn(move || {
                let lane = Lane::start();
                let started = |id: &str| drop(notes.send(Note::Started(id.to_owned())));
                let carried = Carried::default();
                let ended = runs.study(&setup, &lane, spec, &[], &carried, &started);
                let _ = notes.send(Note::Ended(ended.map(|run| Reply::of(200, &run))));
            })
            .expect("spawn a study");
        let runs = self.clone();
        self.answer(heard, move |ids| Reply::of(200, &runs.lock()[&ids[0]].run))
    }

    /// Runs `spec` here, on `lane`, held from before its first read so
    /// reads, `cancel` and other runs' lineage find it, `started` told its id
    /// then; `assumed` heads the card's, and the study carries `carried`
    /// ([`run::run_as`]). The run as it ended.
    ///
    /// # Errors
    /// Why it never started; nothing is held or stored.
    pub fn study(
        &self,
        setup: &Setup,
        lane: &Lane,
        spec: Spec,
        assumed: &[Assumed],
        carried: &Carried,
        started: &dyn Fn(&str),
    ) -> Result<StudyRun, String> {
        let id = RefCell::new(None);
        let began = (self.clock)();
        let posted = spec.clone();
        let hold = |begin: &dyn Fn(&[Lineage]) -> Result<Lineage, String>| {
            let mut held = self.lock();
            let others: Vec<Lineage> = (held.values())
                .filter(|held| held.desk == setup.desk)
                .map(|held| held.lineage.clone())
                .collect();
            let me = begin(&others)?;
            *id.borrow_mut() = Some(me.id.clone());
            started(&me.id);
            let run = StudyRun {
                id: me.id.clone(),
                spec: Some(posted.clone()),
                state: RunState::Running,
                done: 0,
                of: me.symbols.len(),
                card: None,
                reason: None,
                kept_utc: carried.kept_utc,
                due: carried.due,
                elapsed_ms: None,
                refused: None,
            };
            held.insert(
                me.id.clone(),
                Held {
                    desk: setup.desk,
                    lineage: me.clone(),
                    run,
                    cancel: false,
                },
            );
            self.changed(setup.desk, "studies", &me.id);
            Ok((me, others))
        };
        let progress = |sid: &str, done: usize, of: usize| {
            let going = {
                let mut held = self.lock();
                let held = held
                    .get_mut(sid)
                    .expect("a run is held before its first progress");
                held.run.done = done;
                held.run.of = of;
                !held.cancel
            };
            self.changed(setup.desk, "studies", sid);
            going
        };
        let implied = |symbol: &Subject, day, close, until| {
            let read = held_implied_move(setup.hub.as_ref(), symbol, day, close, until);
            crate::block_on(read).map(taji_types::px::to_f64)
        };
        let cx = Context {
            desk: setup.desk,
            dir: &setup.dir,
            host: &setup.host,
            lane,
            bars: &*setup.reads.bars,
            hold: &hold,
            rows: &*setup.reads.rows,
            progress: &progress,
            assumed,
            world: &setup.world,
            store: Some(&setup.store),
            implied: Some(&implied),
            now: setup.now,
        };
        let ended = match (run::run_as(spec, carried, &cx), id.into_inner()) {
            (Ok(study), _) => self.end(&setup.dir, &study.id, Ok((study.state, study.card)), began),
            (Err(why), Some(id)) => self.end(&setup.dir, &id, Err(why), began),
            (Err(why), None) => return Err(why),
        };
        self.restudied(&setup.dir, &ended.id);
        self.changed(setup.desk, "studies", &ended.id);
        self.verdict_moved(setup.desk);
        Ok(ended)
    }

    /// `desk`'s stored study `id` run again under its id as of
    /// `setup.now`, with the question and defaults it first ran with,
    /// counted since its Keep. A run again that measures no symbol where the
    /// card before measured one (every read failed: offline) keeps that card,
    /// its `reason` saying when and why, held and as stored.
    ///
    /// # Errors
    /// No study `id` stored, or [`Self::study`]'s.
    pub fn again(&self, setup: &Setup, lane: &Lane, id: &str) -> Result<StudyRun, String> {
        #[derive(Deserialize)]
        struct Stored {
            #[serde(default)]
            spec: StoredSpec,
            #[serde(flatten)]
            carried: Carried,
            #[serde(default)]
            played: Vec<Assumed>,
        }
        let path = setup.dir.join(STUDIES).join(format!("{id}.json"));
        let Stored {
            spec,
            mut carried,
            played,
        } = stored_file(&path).ok_or_else(|| format!("no study {id} stored"))?;
        let spec = spec.0.map_err(|refused| refused.reason)?;
        carried.id = Some(id.to_owned());
        let before: Option<serde_json::Value> = stored_file(&path);
        let ran = self.study(setup, lane, spec, &played, &carried, &|_| {})?;
        let Some(why) = (ran.card.as_ref())
            .filter(|card| ran.state == RunState::Done && card.symbols.is_empty())
            .map(|card| {
                let whys: Vec<&str> = card.gaps.iter().map(|gap| gap.why.as_str()).collect();
                whys.join("; ")
            })
        else {
            return Ok(ran);
        };
        let Some(mut before) = before.filter(|before| {
            before["card"]["symbols"]
                .as_array()
                .is_some_and(|symbols| !symbols.is_empty())
        }) else {
            return Ok(ran);
        };
        before["reason"] = format!(
            "run again on {}: measured no symbol ({why}); the card is the one before",
            super::card::date(setup.now)
        )
        .into();
        let kept = stored_run(before.clone())?;
        let body = serde_json::to_vec_pretty(&before).map_err(|e| e.to_string())?;
        taji_persist::write_atomic(&path, &body).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(held) = self.lock().get_mut(id) {
            held.run = kept.clone();
        }
        self.restudied(&setup.dir, id);
        self.changed(setup.desk, "studies", id);
        self.verdict_moved(setup.desk);
        Ok(kept)
    }

    /// Stamps `desk`'s kept `view` under `dir`, held and as stored, `due`
    /// as asked: a study kept at `at` too, unless it was kept before. A
    /// study still running is stamped as stored when it ends; a table
    /// computing takes its stored `due` as it is stored ([`Self::store`]).
    ///
    /// # Errors
    /// The stored study or table does not read or write.
    pub fn keep(
        &self,
        desk: DeskId,
        dir: &Path,
        view: &Kept,
        at: i64,
        due: Due,
    ) -> Result<(), String> {
        match view {
            Kept::Study(id) => {
                let mut held = self.lock();
                if let Some(held) = held.get_mut(id).filter(|held| held.desk == desk) {
                    held.run.kept_utc.get_or_insert(at);
                    held.run.due = due;
                }
                let path = dir.join(STUDIES).join(format!("{id}.json"));
                if path.is_file() {
                    stamp(&path, Some(at), due)?;
                }
                drop(held);
                self.changed(desk, "studies", id);
            }
            Kept::Table(id) => {
                let mut held = self.tables();
                let path = dir.join(TABLES).join(format!("{id}.json"));
                if path.is_file() {
                    stamp(&path, None, due)?;
                } else if let Some(held) = held.get_mut(id).filter(|held| held.desk == desk) {
                    held.due = Some(due);
                }
                self.changed(desk, "tables", id);
            }
        }
        if let Some(held) = self.kept().get_mut(view.id())
            && let Some(read) = current(dir, view, at, &self.unread)
        {
            held.closes = read.closes;
        }
        Ok(())
    }

    /// Whether the kept `view` stored under `dir` is due at `now`: it was
    /// computed before the latest of its closes at or before `now`, and no
    /// run of it again is under way. Read off disk once, then held, so
    /// across a restart a close is neither skipped nor run twice.
    #[must_use]
    pub fn due(&self, dir: &Path, view: &Kept, now: i64) -> bool {
        let mut kept = self.kept();
        let current = match kept.get(view.id()) {
            Some(current) => *current,
            None => {
                let Some(read) = current(dir, view, now, &self.unread) else {
                    return false;
                };
                *kept.entry(view.id().to_owned()).or_insert(read)
            }
        };
        !current.again && (current.closes.last(now)).is_some_and(|close| current.computed < close)
    }

    /// Each view `desks` keep current ([`crate::stock_panes::named`]) that is
    /// [`Self::due`] at `now`, with its desk; `dir` is a desk's directory.
    #[must_use]
    pub fn due_on(
        &self,
        desks: &[Desk],
        dir: impl Fn(DeskId) -> Option<PathBuf>,
        now: i64,
    ) -> Vec<(DeskId, Kept)> {
        let mut due = Vec::new();
        for desk in desks {
            let Some(dir) = dir(desk.id) else {
                continue;
            };
            for view in crate::stock_panes::named(desk) {
                if self.due(&dir, &view, now) {
                    due.push((desk.id, view));
                }
            }
        }
        due
    }

    /// Runs the kept `view` again, as [`Self::first`] runs one.
    pub fn refresh(&self, setup: Setup, view: Kept) {
        self.first(setup, vec![view]);
    }

    /// Runs each of `views` stored under `setup.dir` again under its id, as
    /// of `setup.now` ([`Self::again`], [`Self::table_again`]), in the order
    /// given on one thread and script lane of its own, so a table computes
    /// before the rank study on it. Each is held running from this call, not
    /// [`Self::due`] until its run ends; one that fails is logged and waits
    /// for the next close. A tool planted at build ([`run::plant`],
    /// [`table::plant`]) is computed first this way.
    pub fn first(&self, setup: Setup, views: Vec<Kept>) {
        {
            let mut kept = self.kept();
            for view in &views {
                let held = (kept.get(view.id()).copied())
                    .or_else(|| current(&setup.dir, view, setup.now, &self.unread));
                if let Some(held) = held {
                    let again = Current {
                        again: true,
                        ..held
                    };
                    kept.insert(view.id().to_owned(), again);
                }
            }
        }
        let runs = self.clone();
        std::thread::Builder::new()
            .name("taji-kept".into())
            .spawn(move || {
                let lane = Lane::start();
                for view in views {
                    let ran = match &view {
                        Kept::Study(id) => runs.again(&setup, &lane, id).map(drop),
                        Kept::Table(id) => runs.table_again(&setup, &lane, id).map(drop),
                    };
                    if let Err(why) = ran {
                        log::warn!("kept {}: not run again ({why})", view.id());
                    }
                    if let Some(current) = runs.kept().get_mut(view.id()) {
                        *current = Current {
                            computed: setup.now,
                            again: false,
                            ..*current
                        };
                    }
                }
            })
            .expect("spawn a kept run");
    }

    /// The reply to a run whose thread sends `heard`: its end within
    /// [`ANSWER`] of now, the request's arrival, else `progress` of the
    /// studies started by then, or by the first to start after it; an end
    /// before any start that is an error, 400.
    #[must_use]
    pub fn answer(
        &self,
        heard: mpsc::Receiver<Note>,
        progress: impl FnOnce(&[String]) -> Reply + Send + 'static,
    ) -> Reply {
        let (answer, pending) = mpsc::sync_channel(1);
        let deadline = Instant::now() + self.answer;
        std::thread::spawn(move || {
            let mut started: Vec<String> = Vec::new();
            let reply = loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let note = if started.is_empty() && left.is_zero() {
                    heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    heard.recv_timeout(left)
                };
                match note {
                    Ok(Note::Started(id)) => started.push(id),
                    Ok(Note::Ended(Ok(reply))) => break reply,
                    Ok(Note::Ended(Err(why))) => break Reply::refusal(Code::BadAsk, why),
                    Err(RecvTimeoutError::Timeout) if started.is_empty() => {}
                    Err(RecvTimeoutError::Timeout) => break progress(&started),
                    Err(RecvTimeoutError::Disconnected) => {
                        break Reply::refusal(Code::Panicked, "the run's thread stopped");
                    }
                }
            };
            let _ = answer.send(reply);
        });
        Reply::later(pending)
    }

    /// `id`'s run ended with its state and card, else why it failed; as
    /// stored under `dir`, stamped kept where a Keep came while it ran.
    fn end(
        &self,
        dir: &Path,
        id: &str,
        ended: Result<(RunState, Card), String>,
        began: Instant,
    ) -> StudyRun {
        let mut held = self.lock();
        let held = held
            .get_mut(id)
            .expect("a run is held from before its first read");
        match ended {
            Ok((state, card)) => {
                held.run.state = state;
                held.run.card = Some(card);
            }
            Err(why) => {
                held.run.state = RunState::Failed;
                held.run.reason = Some(why);
            }
        }
        let elapsed = (self.clock)().saturating_duration_since(began);
        held.run.elapsed_ms = Some(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
        if let Some(at) = held.run.kept_utc
            && let Err(why) = stamp(
                &dir.join(STUDIES).join(format!("{id}.json")),
                Some(at),
                held.run.due,
            )
        {
            log::warn!("studies: {id} not stamped kept ({why})");
        }
        held.run.clone()
    }

    /// Stops `desk`'s running study `id` after the symbol it is reading; the
    /// run as it stands.
    ///
    /// # Errors
    /// 404 for no run of that id on this Desk since Taji started, 409 for one
    /// no longer running.
    pub fn cancel(&self, desk: DeskId, id: &str) -> Result<StudyRun, Reply> {
        let mut held = self.lock();
        match held.get_mut(id).filter(|held| held.desk == desk) {
            None => Err(Reply::refusal(
                Code::NotFound,
                format!("no study {id} has run on this desk since Taji started"),
            )),
            Some(held) if held.run.state != RunState::Running => Err(Reply::refusal(
                Code::NotRunning,
                format!("study {id} has ended"),
            )),
            Some(held) => {
                held.cancel = true;
                Ok(held.run.clone())
            }
        }
    }

    /// `desk`'s studies, run since Taji started or stored under `dir`.
    #[must_use]
    pub fn list(&self, desk: DeskId, dir: Option<&Path>) -> Studies {
        let mut runs: Vec<StudyRun> = (self.lock().values())
            .filter(|held| held.desk == desk)
            .map(|held| held.run.clone())
            .collect();
        let stored = dir.and_then(|dir| std::fs::read_dir(dir.join(STUDIES)).ok());
        for entry in stored.into_iter().flatten().filter_map(Result::ok) {
            let path = entry.path();
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if path.extension().is_some_and(|ext| ext == "json") && !runs.iter().any(|r| r.id == id)
            {
                runs.extend(stored_at(&path));
            }
        }
        runs.sort_by(|a, b| a.id.cmp(&b.id));
        Studies(runs)
    }

    /// `desk`'s study `id`, as [`Self::list`] reads it.
    #[must_use]
    pub fn one(&self, desk: DeskId, dir: Option<&Path>, id: &str) -> Option<StudyRun> {
        let held = self.lock();
        match held.get(id).filter(|held| held.desk == desk) {
            Some(held) => Some(held.run.clone()),
            None => {
                let path = dir?.join(STUDIES).join(format!("{id}.json"));
                path.is_file().then(|| stored_at(&path)).flatten()
            }
        }
    }
}

/// The tables stored under `dir`, oldest first; one that does not read is
/// logged and skipped.
#[must_use]
pub fn tables(dir: &Path) -> Tables {
    let stored = std::fs::read_dir(dir.join(TABLES)).ok();
    let mut tables: Vec<Table> = (stored.into_iter().flatten().filter_map(Result::ok))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| stored_file(&path))
        .collect();
    tables.sort_by(|a, b| a.id.cmp(&b.id));
    Tables(tables)
}

/// The studies stored under `dir` as [`stored_run`] reads them, each with
/// when it last ran, UTC seconds; a file that is no study is logged and
/// skipped.
#[must_use]
pub fn studies(dir: &Path) -> Vec<(i64, StudyRun)> {
    let stored = std::fs::read_dir(dir.join(STUDIES)).ok();
    (stored.into_iter().flatten().filter_map(Result::ok))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| {
            (read_stored(&path).and_then(ran))
                .map_err(|e| log::warn!("runs: skipping {} ({e})", path.display()))
                .ok()
        })
        .collect()
}

/// When the study stored as `body` last ran, UTC seconds, and the study as
/// [`stored_run`] reads it.
///
/// # Errors
/// A body that is no study.
pub(super) fn ran(body: serde_json::Value) -> Result<(i64, StudyRun), String> {
    let at = body["at_utc"].as_i64().ok_or("no at_utc")?;
    Ok((at, stored_run(body)?))
}

/// The spec of the study `id` stored under `dir`. One that does not read is
/// not warned of here: [`Runs::due`] warns of a kept one once.
#[must_use]
pub fn spec(dir: &Path, id: &str) -> Option<Spec> {
    #[derive(Deserialize)]
    struct Stored {
        #[serde(default)]
        spec: StoredSpec,
    }
    let path = dir.join(STUDIES).join(format!("{id}.json"));
    read_stored::<Stored>(&path).ok()?.spec.0.ok()
}

/// A stored study's spec, read this one way wherever its file is read:
/// [`unread`] where it is missing or no longer reads.
pub struct StoredSpec(pub Result<Spec, Refusal>);

impl StoredSpec {
    pub(super) fn of(body: serde_json::Value) -> Self {
        Self(serde_json::from_value(body).map_err(|_| unread()))
    }
}

impl Default for StoredSpec {
    fn default() -> Self {
        Self(Err(unread()))
    }
}

impl<'de> Deserialize<'de> for StoredSpec {
    fn deserialize<D: serde::Deserializer<'de>>(body: D) -> Result<Self, D::Error> {
        serde_json::Value::deserialize(body).map(Self::of)
    }
}

/// The study `id` stored under `dir`.
#[must_use]
pub fn study(dir: &Path, id: uuid::Uuid) -> Option<StudyRun> {
    stored_at(&dir.join(STUDIES).join(format!("{id}.json")))
}

/// A study as stored, with what it keeps beside its card
/// ([`super::card::Kept`]) under the format it was stamped with; its spec
/// and card read apart ([`stored_run`]).
#[derive(Deserialize)]
struct StoredRun {
    #[serde(flatten)]
    run: StudyRun,
    #[serde(default)]
    format: u32,
    #[serde(flatten)]
    kept: serde_json::Map<String, serde_json::Value>,
}

/// The study stored as `body`, its card with what was kept beside it. Where
/// its spec no longer reads, [`unread`] is its `refused`; else where an older
/// Taji stored it, its card no longer reads, or what was kept does not
/// deserialize or restore, [`older`] is: the member that does not read
/// `null`, its card's `near` gone.
///
/// # Errors
/// A body that is no study, whatever its spec and card.
fn stored_run(mut body: serde_json::Value) -> Result<StudyRun, String> {
    let fields = body.as_object_mut().ok_or("no study")?;
    let spec = fields
        .remove("spec")
        .map_or_else(StoredSpec::default, StoredSpec::of);
    let card = fields
        .remove("card")
        .map(serde_json::from_value::<Option<Card>>);
    let StoredRun {
        mut run,
        format,
        kept,
    } = serde_json::from_value(body).map_err(|e| e.to_string())?;
    if matches!(card, Some(Err(_))) {
        run.refused = Some(older());
    }
    run.card = card.and_then(Result::ok).flatten();
    if let Some(card) = &mut run.card {
        let id = &run.id;
        let restored = if format == FORMAT {
            (serde_json::from_value(kept.into()).map_err(|e| e.to_string()))
                .and_then(|kept| card.restore(kept))
                .map_err(|why| log::warn!("runs: study {id} ({why})"))
        } else {
            Err(())
        };
        if restored.is_err() {
            card.near = None;
            run.refused = Some(older());
        }
    }
    match spec.0 {
        Ok(spec) => run.spec = Some(spec),
        Err(refused) => run.refused = Some(refused),
    }
    Ok(run)
}

/// [`stored_run`] read off `path`; a file that is no study is logged and
/// skipped.
fn stored_at(path: &Path) -> Option<StudyRun> {
    (read_stored(path).and_then(stored_run))
        .map_err(|e| log::warn!("runs: skipping {} ({e})", path.display()))
        .ok()
}

/// The one refusal of a read that needs what a study stored by an older
/// Taji did not keep beside its card ([`FORMAT`]).
#[must_use]
pub fn older() -> Refusal {
    Refusal {
        error: Code::StoredOlder,
        reason: OLDER.to_owned(),
    }
}

/// [`older`]'s words.
pub const OLDER: &str = "stored by an older Taji: run it again";

/// The one refusal of a stored study whose spec no longer reads.
#[must_use]
pub fn unread() -> Refusal {
    Refusal {
        error: Code::StoredOlder,
        reason: UNREAD.to_owned(),
    }
}

/// [`unread`]'s words.
pub const UNREAD: &str = "stored by an older Taji, its spec no longer reads: post it again";

/// The table `id` stored under `dir`.
#[must_use]
pub fn stored(dir: &Path, id: uuid::Uuid) -> Option<Table> {
    let path = dir.join(TABLES).join(format!("{id}.json"));
    path.is_file().then(|| stored_file(&path)).flatten()
}

/// `view`'s last compute as stored under `dir`, and the closes it is due at.
/// `None` for one not stored (yet), and for one a run again could not take up:
/// a file that does not read, or a study [`run::plan`] refuses at `now`. That
/// is warned of once per path in `unread`, since the poll asks every 500 ms.
fn current(dir: &Path, view: &Kept, now: i64, unread: &Mutex<HashSet<PathBuf>>) -> Option<Current> {
    #[derive(Deserialize)]
    struct Study {
        at_utc: i64,
        spec: Spec,
        #[serde(default)]
        due: Due,
    }
    let (computed, closes, due) = match view {
        Kept::Study(id) => {
            let path = dir.join(STUDIES).join(format!("{id}.json"));
            let planned = |study: &Study| run::plan(&study.spec, now).map(drop);
            let study = path
                .is_file()
                .then(|| stored_once(&path, unread, planned))
                .flatten()?;
            (study.at_utc, Closes::Session, study.due)
        }
        Kept::Table(id) => {
            let path = dir.join(TABLES).join(format!("{id}.json"));
            let table: Table = path
                .is_file()
                .then(|| stored_once(&path, unread, |_| Ok(())))
                .flatten()?;
            let word = table.spec.timeframe.as_deref().unwrap_or("D");
            let closes = Closes::of(Timeframe::from_word(word)?);
            (table.computed_utc, closes, table.due)
        }
    };
    Some(Current {
        computed,
        closes: match due {
            Due::Close => closes,
            Due::PreOpen => Closes::PreOpen,
        },
        again: false,
    })
}

/// The study or table stored at `path` stamped `due`, and a study kept at
/// `kept`, unless it was before; written only where that changes it.
fn stamp(path: &Path, kept: Option<i64>, due: Due) -> Result<(), String> {
    let body = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut view: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let was = view.clone();
    if let Some(at) = kept
        && view["kept_utc"].is_null()
    {
        view["kept_utc"] = at.into();
    }
    view["due"] = serde_json::to_value(due).map_err(|e| e.to_string())?;
    if view == was {
        return Ok(());
    }
    let body = serde_json::to_vec_pretty(&view).map_err(|e| e.to_string())?;
    taji_persist::write_atomic(path, &body).map_err(|e| format!("{}: {e}", path.display()))
}

/// A study or table stored by an earlier run of Taji, as it ended; one that
/// does not read is logged and skipped.
pub(super) fn stored_file<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    read_stored(path)
        .map_err(|e| log::warn!("runs: skipping {} ({e})", path.display()))
        .ok()
}

/// [`stored_file`] of one `check` passes, warning once per path in `unread`.
fn stored_once<T: serde::de::DeserializeOwned>(
    path: &Path,
    unread: &Mutex<HashSet<PathBuf>>,
    check: impl FnOnce(&T) -> Result<(), String>,
) -> Option<T> {
    read_stored(path)
        .and_then(|read| check(&read).map(|()| read))
        .map_err(|e| {
            let mut unread = unread.lock().unwrap_or_else(PoisonError::into_inner);
            if unread.insert(path.to_owned()) {
                log::warn!("runs: skipping {} ({e})", path.display());
            }
        })
        .ok()
}

fn read_stored<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let body = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

/// Whether `run`'s card has a `today` a read moves ([`today`]): a path's,
/// or `near`'s; a refused one's none does.
#[must_use]
pub fn forming(run: &StudyRun) -> bool {
    run.refused.is_none()
        && run.card.as_ref().is_some_and(|card| {
            card.rows.iter().any(|row| {
                row.paths
                    .as_ref()
                    .is_some_and(|paths| paths.today.is_some())
            }) || card.near.is_some()
        })
}

/// `run`'s `today` moved to the latest closed bar `reads` reads at its
/// `now`, never past the study's own end: a path's never past its span's
/// `after` or, under the `session` horizon, its session's last bar, and
/// placed among each row's periods (C1), and each `by_symbol` entry's off
/// its own symbol's bars among its own rows'; `near`'s features and line
/// read again there and its candidates ranked against them. A read that
/// fails leaves each where it was, as its `through_utc` says.
pub fn today(run: &mut StudyRun, reads: &feature::Reads) {
    let (Some(spec), Some(card)) = (&run.spec, &mut run.card) else {
        return;
    };
    let Ok(plan) = run::plan(spec, reads.now) else {
        return;
    };
    if let Err(why) = path_today(&plan, card, reads) {
        log::warn!("studies: {}'s path today stays: {why}", run.id);
    }
    if let Err(why) = near_today(&plan, spec, card, reads) {
        log::warn!("studies: {}'s near today stays: {why}", run.id);
    }
}

/// `symbol`'s closed bars from `from` to `to`, never past the study's end,
/// with their ends, as of `reads.now`.
fn closed(
    plan: &run::Plan,
    symbol: &str,
    [from, to]: [i64; 2],
    reads: &feature::Reads,
) -> Result<(SubscriptionKey, Vec<Bar>, Vec<i64>), String> {
    let symbol = symbol.parse::<Subject>().map_err(|e| e.to_string())?;
    let key = plan.key(symbol);
    let ohlcv = (reads.bars)(&key, from, to.min(plan.to)).map_err(|unread| unread.why)?;
    let (mut held, mut ends) = crate::indicators::classified_on(&key, &ohlcv.ohlcv);
    let closed = ends.partition_point(|&end| end <= reads.now);
    held.truncate(closed);
    ends.truncate(closed);
    Ok((key, held, ends))
}

fn path_today(plan: &run::Plan, card: &mut Card, reads: &feature::Reads) -> Result<(), String> {
    let Measure::Path { span } = plan.measure else {
        return Ok(());
    };
    let pooled = rows_today(plan, span, &mut card.rows, reads);
    let each = (card.by_symbol.iter_mut())
        .map(|one| rows_today(plan, span, &mut one.rows, reads))
        .fold(Ok(()), Result::and);
    pooled.and(each)
}

/// [`path_today`] over `rows`, a card's or one symbol's.
fn rows_today(
    plan: &run::Plan,
    span: [usize; 2],
    rows: &mut [crate::study::card::Row],
    reads: &feature::Reads,
) -> Result<(), String> {
    let Some(was) = (rows.iter()).find_map(|row| row.paths.as_ref()?.today.clone()) else {
        return Ok(());
    };
    let (_, mut held, _) = closed(plan, &was.symbol, [was.at, plan.to], reads)?;
    let Some(e) = held.iter().position(|bar| bar.time == was.at) else {
        return Ok(());
    };
    if plan.horizons[0] == Horizon::Session {
        held.truncate(path::session_end(&held, e) + 1);
    }
    let Some(moved) = path::forming(&was.symbol, &held, e, span) else {
        return Ok(());
    };
    for row in rows {
        if let Some(paths) = &mut row.paths
            && paths.today.is_some()
        {
            paths.today = Some(path::placed(&moved, &paths.lines, span[0]));
        }
    }
    Ok(())
}

fn near_today(
    plan: &run::Plan,
    spec: &Spec,
    card: &mut Card,
    reads: &feature::Reads,
) -> Result<(), String> {
    let (Some(near), [symbol]) = (&mut card.near, &card.symbols[..]) else {
        return Ok(());
    };
    let pool = &near.pool;
    let (key, held, ends) = closed(plan, symbol, [pool.from_utc, plan.to], reads)?;
    let Some(last) = held.len().checked_sub(1) else {
        return Ok(());
    };
    let latest = (plan.near.iter())
        .map(|f| feature::series(&f.of, plan, &key, &held, &ends, reads).map(|series| series[last]))
        .collect::<Result<Vec<f64>, String>>()?;
    let levels = run::level_column(plan, spec, &key, &held, &ends, reads.rows)?;
    let line = run::line(plan, &held, levels.as_deref());
    let first = (0..=last)
        .rev()
        .find(|&e| path::opens(&held, e))
        .unwrap_or(0);
    let starts: Vec<i64> = held.iter().map(|bar| bar.time).collect();
    let today = near::now(&starts, first, &line, &latest);
    let days = near::days(pool, &today, |open| {
        match near.days.iter().find(|day| day.open_utc == open) {
            Some(day) => Ok(day.line.clone()),
            None => drawn(plan, spec, symbol, open, reads),
        }
    })?;
    (near.today, near.days) = (today, days);
    Ok(())
}

/// The line of `symbol`'s session opening at `open`, drawn again off its
/// bars as the run drew it. Read from four days before, so the level rows a
/// session's bars take as of their close are read as the run read them.
fn drawn(
    plan: &run::Plan,
    spec: &Spec,
    symbol: &str,
    open: i64,
    reads: &feature::Reads,
) -> Result<Vec<[f64; 2]>, String> {
    let (key, held, ends) = closed(plan, symbol, [open - 4 * 86_400, open + 86_400], reads)?;
    let levels = run::level_column(plan, spec, &key, &held, &ends, reads.rows)?;
    let line = run::line(plan, &held, levels.as_deref());
    let first = held.partition_point(|bar| bar.time < open);
    let end = (first + 1..held.len())
        .find(|&e| path::opens(&held, e))
        .unwrap_or(held.len());
    let starts: Vec<i64> = held.iter().map(|bar| bar.time).collect();
    Ok(near::line(&starts, &line, first, end))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use taji_indicators::defs;
    use taji_trading::hub::fake::HANG;
    use taji_types::testing::until;
    use taji_types::{OHLCV, px};

    use super::*;

    /// 460 weekday bars: a 5% jump every tenth bar.
    fn daily() -> Vec<OHLCV> {
        let mut close = 100.0;
        (0..460_i64)
            .map(|i| {
                let open = close;
                close *= if i % 10 == 0 { 1.05 } else { 1.0 - 0.05 / 9.0 };
                let d = |v: f64| px::from_f64(v).expect("a price");
                OHLCV {
                    time: 1_704_067_200 + (i / 5 * 7 + i % 5) * 86_400,
                    open: d(open),
                    high: d(open.max(close)),
                    low: d(open.min(close)),
                    close: d(close),
                    volume: d(1_000.0),
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    fn setup(desk: DeskId, dir: &Path, now: i64, bars: Box<SendBars>) -> Setup {
        Setup {
            desk,
            dir: dir.to_owned(),
            host: IndicatorHost::of(defs::DEFS),
            reads: Reads {
                bars,
                rows: Box::new(|_: &Get| Ok(Vec::new())),
            },
            hub: Arc::new(taji_trading::hub::Local),
            lists: Vec::new(),
            world: World::default(),
            store: taji_trading::hub::store::Store::own_memory(),
            now,
        }
    }

    /// `id`'s run once it has ended.
    fn ended(runs: &Runs, desk: DeskId, id: &str) -> StudyRun {
        let mut run = None;
        until("the run ends", || {
            let now = runs.one(desk, None, id).expect("held");
            let ended = now.state != RunState::Running;
            run = Some(now);
            ended
        });
        run.unwrap()
    }

    #[test]
    fn a_slow_first_read_still_answers_its_progress_and_cancels_before_any_symbol() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let now = bars[459].time + 86_400;
        let spec = serde_json::from_value(json!({
            "events": {"list": [
                {"symbol": "equity:SIMA", "at_utc": bars[100].time},
                {"symbol": "equity:SIMB", "at_utc": bars[100].time},
            ]},
            "benchmark": "equity:SIMX",
        }))
        .expect("a spec");
        let (open, gate) = mpsc::channel::<()>();
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        let read = move |key: &SubscriptionKey, _, _| {
            if key.symbol == crate::it("equity:SIMX") {
                let _ = gate.recv_timeout(HANG);
            } else {
                counted.fetch_add(1, SeqCst);
            }
            Ok(bars.clone().into())
        };
        let runs = Runs {
            answer: Duration::from_millis(1),
            ..Runs::default()
        };
        let reply = runs.start(setup(desk, dir.path(), now, Box::new(read)), spec);
        let answered = reply.settled();
        let run: StudyRun = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!((run.state, run.done, run.of), (RunState::Running, 0, 2));
        runs.cancel(desk, &run.id).expect("running");
        open.send(()).expect("the read waits");
        let ended = ended(&runs, desk, &run.id);
        assert_eq!(ended.state, RunState::Cancelled);
        let card = ended.card.expect("a card");
        assert!(card.symbols.is_empty());
        assert!(card.gaps.iter().all(|gap| gap.why == run::CANCELLED));
        assert_eq!(reads.load(SeqCst), 0, "no symbol read after the cancel");
    }

    #[test]
    fn a_gated_study_advances_done_one_symbol_at_a_time_and_cancels_mid_run() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let now = bars[459].time + 86_400;
        let symbols = [
            "equity:SIMA",
            "equity:SIMB",
            "equity:SIMC",
            "equity:SIMD",
            "equity:SIME",
        ];
        let list: Vec<Value> = symbols
            .iter()
            .map(|symbol| json!({"symbol": symbol, "at_utc": bars[100].time}))
            .collect();
        let spec: Spec = serde_json::from_value(json!({"events": {"list": list}, "horizons": [1]}))
            .expect("a spec");
        let runs = Runs {
            answer: Duration::from_millis(1),
            ..Runs::default()
        };

        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let read_bars = bars.clone();
        let read = move |_: &SubscriptionKey, _, _| {
            let _ = gate.lock().unwrap().recv_timeout(HANG);
            Ok(read_bars.clone().into())
        };
        let reply = runs.start(setup(desk, dir.path(), now, Box::new(read)), spec.clone());
        let answered = reply.settled();
        let first: StudyRun = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(
            (first.state, first.done, first.of),
            (RunState::Running, 0, 5)
        );
        let wait_done = |target: usize, id: &str| {
            let mut run = None;
            until(&format!("done reached {target}"), || {
                let now = runs.one(desk, None, id).expect("held");
                let reached = now.done >= target;
                run = Some(now);
                reached
            });
            let run = run.unwrap();
            assert_eq!(run.done, target);
            run
        };
        for step in 1..=5 {
            open.send(()).expect("the read waits");
            wait_done(step, &first.id);
        }
        let done = ended(&runs, desk, &first.id);
        assert_eq!(done.state, RunState::Done);
        assert_eq!(done.card.expect("a card").symbols.len(), 5);

        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let read = move |_: &SubscriptionKey, _, _| {
            let _ = gate.lock().unwrap().recv_timeout(HANG);
            Ok(bars.clone().into())
        };
        let reply = runs.start(setup(desk, dir.path(), now, Box::new(read)), spec);
        let answered = reply.settled();
        let second: StudyRun = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(
            (second.state, second.done, second.of),
            (RunState::Running, 0, 5)
        );
        for step in 1..=2 {
            open.send(()).expect("the read waits");
            wait_done(step, &second.id);
        }
        let cancelled = runs.cancel(desk, &second.id).expect("running");
        assert_eq!(cancelled.done, 2);
        drop(open);
        let ended = ended(&runs, desk, &second.id);
        assert_eq!(ended.state, RunState::Cancelled);
        let card = ended.card.expect("a card");
        let unread = (card.gaps.iter())
            .filter(|gap| gap.why == run::CANCELLED)
            .count();
        let read = 5 - unread;
        assert!(
            unread > 0 && read <= cancelled.done + 1,
            "{} done at cancel, {read} read",
            cancelled.done
        );
    }

    /// A parameter a trigger's indicator does not take, in the events or in a
    /// feature, is 400 naming those it takes: nothing is read or held.
    #[test]
    fn a_study_of_an_unknown_parameter_never_starts() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let sma = |params: Value| {
            json!({"symbol": "equity:SIMA", "when": "crosses_up", "session": "regular",
                   "of": "price", "price": {"indicator": {"name": "sma", "params": params, "plot": "sma"}}})
        };
        let typo = sma(json!({"length": 200}));
        let events = json!({"trigger": sma(json!({"period": 200}))});
        for body in [
            json!({"events": {"trigger": typo}, "horizons": [1]}),
            json!({"events": events, "horizons": [1], "only": [{"of": {"trigger": typo}, "above": 0}]}),
        ] {
            let spec: Spec = serde_json::from_value(body).expect("a spec");
            let runs = Runs::default();
            let read = |_: &SubscriptionKey, _, _| Err(Unread::from("read".to_owned()));
            let reply = runs.start(setup(desk, dir.path(), 1_765_000_000, Box::new(read)), spec);
            let reply = reply.settled();
            let said: Value = serde_json::from_slice(&reply.body).expect("json");
            assert_eq!(
                (reply.status, &said["error"]),
                (400, &json!("bad_ask")),
                "{said}"
            );
            let why = said["reason"].as_str().expect("a reason");
            assert!(
                why.contains("unknown field `length`") && why.contains("`period`"),
                "{why}"
            );
            assert!(runs.list(desk, None).0.is_empty());
        }
    }

    /// A one-symbol study revising `revises`.
    fn listed(at: i64, revises: Option<&str>) -> Spec {
        serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:SIMA", "at_utc": at}]},
            "horizons": [1],
            "revises": revises,
        }))
        .expect("a spec")
    }

    fn card_of(reply: Reply) -> Card {
        let reply = reply.settled();
        let run: StudyRun = serde_json::from_slice(&reply.body)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&reply.body)));
        assert_eq!(run.state, RunState::Done, "{:?}", run.reason);
        run.card.expect("a card")
    }

    #[test]
    fn a_done_run_carries_its_elapsed_milliseconds_and_a_running_one_none() {
        use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let now = bars[459].time + 86_400;
        let (base, read_ms) = (Instant::now(), Arc::new(AtomicU64::new(0)));
        let read = {
            let read_ms = read_ms.clone();
            move |_: &SubscriptionKey, _, _| {
                read_ms.fetch_add(20, SeqCst);
                Ok(bars.clone().into())
            }
        };
        let runs = Runs {
            clock: Arc::new(move || base + Duration::from_millis(read_ms.load(SeqCst))),
            ..Runs::default()
        };
        let at = daily()[100].time;
        let reply = runs.start(
            setup(desk, dir.path(), now, Box::new(read)),
            listed(at, None),
        );
        let run: StudyRun = serde_json::from_slice(&reply.settled().body).expect("a run");
        let ended = ended(&runs, desk, &run.id);
        assert_eq!(ended.state, RunState::Done, "{:?}", ended.reason);
        assert_eq!(ended.elapsed_ms, Some(20));
    }

    #[test]
    fn lineage_counts_the_studies_still_running() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let (at, now) = (bars[100].time, bars[459].time + 86_400);
        let runs = Runs::default();
        let reads = |bars: Vec<OHLCV>| -> Box<SendBars> {
            Box::new(move |_: &SubscriptionKey, _, _| Ok(bars.clone().into()))
        };

        // B revises A while A waits in its read.
        let (open, gate) = mpsc::channel::<()>();
        let waits = bars.clone();
        let a = runs.start(
            setup(
                desk,
                dir.path(),
                now,
                Box::new(move |_: &SubscriptionKey, _, _| {
                    let _ = gate.recv_timeout(HANG);
                    Ok(waits.clone().into())
                }),
            ),
            listed(at, None),
        );
        let start = Instant::now();
        let a_id = loop {
            if let Some(run) = runs.list(desk, None).0.pop() {
                break run.id;
            }
            assert!(start.elapsed() < HANG, "A is held");
        };
        let b = card_of(runs.start(
            setup(desk, dir.path(), now, reads(bars.clone())),
            listed(at, Some(&a_id)),
        ));
        assert_eq!((b.variant, b.variants), (2, 2));
        open.send(()).expect("A waits");
        assert_eq!(card_of(a).variant, 1);

        // Three revisions of R, on other symbols than A's, at once each count those held before it.
        let mut other = listed(at, None);
        other.events = serde_json::from_value(json!({"list": [
            {"symbol": "equity:SIMA", "at_utc": at}, {"symbol": "equity:SIMB", "at_utc": at},
        ]}))
        .expect("events");
        let r = card_of(runs.start(setup(desk, dir.path(), now, reads(bars.clone())), other));
        assert_eq!(r.variant, 1);
        let r_id = runs
            .list(desk, None)
            .0
            .into_iter()
            .find(|run| run.card.as_ref() == Some(&r))
            .expect("R")
            .id;
        let together = Arc::new(std::sync::Barrier::new(3));
        let replies: Vec<Reply> = (0..3)
            .map(|_| {
                let (together, bars) = (together.clone(), bars.clone());
                let read = move |_: &SubscriptionKey, _, _| {
                    together.wait();
                    Ok(bars.clone().into())
                };
                runs.start(
                    setup(desk, dir.path(), now, Box::new(read)),
                    listed(at, Some(&r_id)),
                )
            })
            .collect();
        let mut variants: Vec<u32> = replies
            .into_iter()
            .map(|reply| card_of(reply).variant)
            .collect();
        variants.sort_unstable();
        assert_eq!(variants, [2, 3, 4]);
    }

    /// A plane whose every read tells `reading`, waits on its gate, then is refused.
    struct Gated {
        gate: Mutex<mpsc::Receiver<()>>,
        reading: mpsc::Sender<()>,
    }

    /// A [`Gated`] plane, what opens it a read at a time, and what hears each begin.
    fn gated() -> (Arc<Gated>, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let ((open, gate), (reading, begun)) = (mpsc::channel(), mpsc::channel());
        let gate = Mutex::new(gate);
        (Arc::new(Gated { gate, reading }), open, begun)
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Gated {
        async fn get(
            &self,
            _: &Get,
            _: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let _ = self.reading.send(());
            let _ = (self.gate.lock().unwrap()).recv_timeout(HANG);
            Err(taji_brokerage::ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_alpaca::provider(),
                reason: "vendor down".into(),
            })
        }
    }

    #[test]
    fn a_table_counts_its_symbols_and_a_cancel_leaves_the_rest_unread() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let (plane, open, begun) = gated();
        let mut setup = setup(
            desk,
            dir.path(),
            1_765_000_000,
            Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
        );
        setup.hub = plane;
        let spec: table::Spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
            "columns": ["last"],
        }))
        .expect("a table spec");
        let (runs, (told, heard)) = (Runs::default(), mpsc::channel());
        let running = runs.clone();
        let computing = std::thread::spawn(move || {
            let told = |id: &str| drop(told.send(id.to_owned()));
            running.table(&setup, &Lane::start(), spec, &told)
        });
        let id = heard.recv_timeout(HANG).expect("started");
        // Cancelled before its first read begins, a table reads none.
        begun.recv_timeout(HANG).expect("the first read");
        let run = runs.cancel_table(desk, &id).expect("running");
        assert_eq!((run.state, run.done, run.of), (RunState::Running, 0, 2));
        open.send(()).expect("the first read waits");
        let table = computing.join().unwrap().expect("computed");
        let ended = runs.table_run(desk, &id).expect("held");
        assert_eq!(
            (ended.state, ended.done, ended.of),
            (RunState::Cancelled, 1, 2)
        );
        let whys: Vec<&str> = table.gaps.iter().map(|g| g.why.as_str()).collect();
        assert_eq!(whys.last(), Some(&run::CANCELLED), "{whys:?}");
        assert_eq!(stored(dir.path(), id.parse().unwrap()), Some(table));
        let again = runs.cancel_table(desk, &id).expect_err("ended");
        assert_eq!(again.status, 409);
    }

    /// While it runs a table reads as far as it is read, each symbol framed; a
    /// Keep before it is stored holds once it is.
    #[test]
    fn a_running_table_reads_its_rows_so_far() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:SIMA");
        let row = desks.active().expect("a Desk");
        let (desk, dir) = (row.id, tempfile::tempdir().unwrap());
        let (plane, open, _begun) = gated();
        let mut setup = setup(
            desk,
            dir.path(),
            1_765_000_000,
            Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
        );
        setup.hub = plane;
        let spec: table::Spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:SIMA", "equity:SIMB", "equity:SIMC"]},
            "columns": ["last"],
        }))
        .expect("a table spec");
        let changes = Stamper::booted();
        let mut frames = changes.subscribe();
        let (runs, (told, heard)) = (Runs::framing(changes), mpsc::channel());
        let tree = crate::tree::Tree::from_desk(row)
            .with_studies(runs.clone())
            .with_path(Some(dir.path().to_path_buf()));
        let running = runs.clone();
        let computing = std::thread::spawn(move || {
            let told = |id: &str| drop(told.send(id.to_owned()));
            running.table(&setup, &Lane::start(), spec, &told)
        });
        let id = heard.recv_timeout(HANG).expect("started");
        let path = format!("desk/{desk}/tables/{id}");
        let read = || tree.read(&path).expect("read as it runs");
        let symbols = |table: &Value| -> Vec<Value> {
            let rows = table["rows"].as_array().expect("rows").iter();
            rows.map(|row| row["symbol"].clone()).collect()
        };
        assert_eq!(read()["reading"], json!({"done": 0, "of": 3}));
        let title = (runs.shelf(dir.path()).table(&id)).and_then(|held| held.title.clone());
        assert_eq!(title.as_deref(), Some("3 symbols: Last"));
        let kept = Kept::Table(id.clone());
        runs.keep(desk, dir.path(), &kept, 1_765_000_000, Due::PreOpen)
            .expect("kept as it runs");
        for done in 1..=2 {
            open.send(()).expect("the read waits");
            until("the symbol is read", || {
                read()["reading"]["done"] == json!(done)
            });
            let so_far = &["equity:SIMA", "equity:SIMB"][..done];
            assert_eq!(symbols(&read()), so_far);
        }
        open.send(()).expect("the last read waits");
        let table = computing.join().unwrap().expect("computed");
        let whole = read();
        assert_eq!(whole["reading"], Value::Null);
        assert_eq!(whole["due"], "pre_open");
        assert_eq!(symbols(&whole).len(), 3);
        assert_eq!(whole, crate::wire::to_wire(table));
        // Its start, the Keep, each symbol, its store.
        let framed = drained(&mut frames).into_iter().filter(|at| *at == path);
        assert_eq!(framed.count(), 6);
    }

    /// A table computed for the first time frames the layout, badge and
    /// catalog its badge is read off, as a study's end does.
    #[test]
    fn a_tables_first_compute_frames_the_layout_badge_and_catalog() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let changes = Stamper::booted();
        let mut frames = changes.subscribe();
        let runs = Runs::framing(changes);
        let setup = setup(
            desk,
            dir.path(),
            1_765_000_000,
            Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
        );
        let spec: table::Spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:SIMA"]},
            "columns": ["last"],
        }))
        .expect("a table spec");
        runs.table(&setup, &Lane::start(), spec, &|_| {})
            .expect("computed");
        let paths = drained(&mut frames);
        for what in ["layout", "badge", "catalog"] {
            let want = format!("desk/{desk}/{what}");
            assert!(paths.contains(&want), "{what} not framed: {paths:?}");
        }
    }

    /// `runs`' run of the kept `view` again, as the kernel's poll asks it at
    /// `now`, once it has ended.
    fn refreshed(runs: &Runs, dir: &Path, desk: DeskId, view: &Kept, now: i64) {
        let bars = daily();
        let read = move |_: &SubscriptionKey, _, _| Ok(bars.clone().into());
        runs.refresh(setup(desk, dir, now, Box::new(read)), view.clone());
        settled(runs, std::slice::from_ref(view));
    }

    /// Once `runs`' runs of `views` have ended.
    fn settled(runs: &Runs, views: &[Kept]) {
        until("the runs end", || {
            !views.iter().any(|view| runs.kept()[view.id()].again)
        });
    }

    /// Evidence7, amendment 10: a kept card's study runs again under its id
    /// once a session close, a restart neither skipping nor repeating one,
    /// counting the periods entering after Keep afresh each run.
    #[test]
    fn a_kept_study_runs_again_once_a_close_and_counts_since_keep() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        // Each bar's day at 22:00 UTC, after that day's 21:00 UTC close.
        let evening = |i: usize| bars[i].time + 22 * 3_600;
        let list: Vec<Value> = ([100, 200, 300, 400].iter())
            .map(|&i| json!({"symbol": "equity:SIMA", "at_utc": bars[i].time}))
            .collect();
        let spec = serde_json::from_value(json!({"events": {"list": list}, "horizons": [1]}))
            .expect("a spec");
        let changes = Stamper::booted();
        let mut frames = changes.subscribe();
        let runs = Runs::framing(changes);
        let kept = evening(250);
        let read = |bars: Vec<OHLCV>| -> Box<SendBars> {
            Box::new(move |_: &SubscriptionKey, _, _| Ok(bars.clone().into()))
        };
        let lane = Lane::start();
        let first = (runs.study(
            &setup(desk, dir.path(), kept, read(bars.clone())),
            &lane,
            spec,
            &[],
            &Carried::default(),
            &|_| {},
        ))
        .expect("runs");
        assert_eq!(first.card.as_ref().expect("a card").since_kept, None);
        runs.keep(
            desk,
            dir.path(),
            &Kept::Study(first.id.clone()),
            kept,
            Due::Close,
        )
        .expect("stamped");
        runs.keep(
            desk,
            dir.path(),
            &Kept::Study(first.id.clone()),
            kept + 60,
            Due::Close,
        )
        .expect("stamped once");
        let view = Kept::Study(first.id.clone());

        assert!(!runs.due(dir.path(), &view, kept + 3_600), "no close since");
        assert!(runs.due(dir.path(), &view, evening(251)), "a close since");
        refreshed(&runs, dir.path(), desk, &view, evening(251));
        assert!(
            !runs.due(dir.path(), &view, evening(251)),
            "not twice a close"
        );
        let path = format!("desk/{desk}/studies/{}", first.id);
        let mut paths = Vec::new();
        while let Ok(stamped) = frames.try_recv() {
            let ModelEvent::Changed { path } = stamped.1 else {
                continue;
            };
            paths.push(path);
        }
        let studies = paths.iter().filter(|p| **p == path).count();
        assert!(studies > 2, "{paths:?}");
        assert!(
            paths.iter().all(|p| *p == path || !p.contains("/studies/")),
            "{paths:?}"
        );

        // A restart reads when it last ran off disk.
        let runs = Runs::default();
        assert!(!runs.due(dir.path(), &view, evening(251) + 3_600));
        assert!(
            runs.due(dir.path(), &view, evening(420)),
            "a close missed while down"
        );
        refreshed(&runs, dir.path(), desk, &view, evening(420));
        let again = Runs::default().one(desk, Some(dir.path()), &first.id);
        let again = again.expect("stored under its id");
        assert_eq!((again.kept_utc, again.state), (Some(kept), RunState::Done));
        let card = again.card.expect("a card");
        // Of the four events, 300 and 400 entered after Keep; neither rose a day on.
        let since = card.since_kept.clone().expect("kept");
        assert_eq!((since.n, since.hits), (2, 0));
        assert!(
            card.text()
                .starts_with("Since kept on 2024-12-16: up 0 of 2 times.\n"),
            "{}",
            card.text()
        );
        assert_eq!(card.variant, 1, "a run again is no variant of itself");

        refreshed(&runs, dir.path(), desk, &view, evening(430));
        let since =
            (runs.one(desk, Some(dir.path()), &first.id)).and_then(|run| run.card?.since_kept);
        assert_eq!(
            since.map(|s| (s.n, s.hits)),
            Some((2, 0)),
            "never incremented"
        );
    }

    /// A study run on `bars` and stored under `dir`, its stored body edited by `change`.
    fn stored_edited(dir: &Path, desk: DeskId, bars: &[OHLCV], change: fn(&mut Value)) -> String {
        let list: Vec<Value> = ([100, 200].iter())
            .map(|&i| json!({"symbol": "equity:SIMA", "at_utc": bars[i].time}))
            .collect();
        let spec = serde_json::from_value(json!({"events": {"list": list}, "horizons": [1]}))
            .expect("a spec");
        let good = bars.to_vec();
        let id = (Runs::default().study(
            &setup(
                desk,
                dir,
                bars[250].time,
                Box::new(move |_: &SubscriptionKey, _, _| Ok(good.clone().into())),
            ),
            &Lane::start(),
            spec,
            &[],
            &Carried::default(),
            &|_| {},
        ))
        .expect("runs")
        .id;
        let path = dir.join(STUDIES).join(format!("{id}.json"));
        let mut body: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        change(&mut body);
        std::fs::write(&path, body.to_string()).unwrap();
        id
    }

    /// A stored study whose spec no longer reads is refused "post it again",
    /// and a run of it again answers that refusal.
    #[test]
    fn a_stored_study_whose_spec_no_longer_reads_is_refused_post_it_again() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let id = stored_edited(dir.path(), desk, &bars, |body| {
            body["spec"]["split"] = json!({"column": "iv", "above": 0});
        });
        let read = study(dir.path(), id.parse().unwrap()).expect("listed, never skipped");
        assert_eq!((read.spec, read.refused), (None, Some(unread())));
        let again = Runs::default().again(
            &setup(
                desk,
                dir.path(),
                bars[251].time,
                Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
            ),
            &Lane::start(),
            &id,
        );
        assert_eq!(again.map(|run| run.id), Err(UNREAD.to_owned()));
    }

    /// Kept data that does not deserialize is refused as kept data that does
    /// not restore: the study is read, its card's `near` gone.
    #[test]
    fn a_stored_study_whose_kept_data_does_not_deserialize_is_refused() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let id = stored_edited(dir.path(), desk, &daily(), |body| {
            body["reach"] = json!("not a reach");
        });
        let read = study(dir.path(), id.parse().unwrap()).expect("read, never skipped");
        assert!(read.card.is_some_and(|card| card.near.is_none()));
        assert_eq!(read.refused, Some(older()));
    }

    /// The shelf `runs` hold of `dir` is what its files say.
    fn shelved(runs: &Runs, dir: &Path) {
        assert_eq!(
            format!("{:?}", runs.shelf(dir)),
            format!("{:?}", Shelf::load(dir))
        );
    }

    /// A kept study run again whose reads all fail (offline) keeps the card
    /// it had, says when and why the run again measured nothing, and is due
    /// again at the next close. The desk's shelf follows each write.
    #[test]
    fn a_kept_run_again_that_measures_nothing_keeps_the_card_before() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let evening = |i: usize| bars[i].time + 22 * 3_600;
        let list: Vec<Value> = ([100, 200].iter())
            .map(|&i| json!({"symbol": "equity:SIMA", "at_utc": bars[i].time}))
            .collect();
        let spec = serde_json::from_value(json!({"events": {"list": list}, "horizons": [1]}))
            .expect("a spec");
        let runs = Runs::default();
        shelved(&runs, dir.path());
        let good = bars.clone();
        let first = (runs.study(
            &setup(
                desk,
                dir.path(),
                evening(250),
                Box::new(move |_: &SubscriptionKey, _, _| Ok(good.clone().into())),
            ),
            &Lane::start(),
            spec,
            &[],
            &Carried::default(),
            &|_| {},
        ))
        .expect("runs");
        let card = first.card.clone().expect("a card");
        assert_eq!(card.symbols, ["equity:SIMA"]);
        assert!(runs.shelf(dir.path()).study(&first.id).is_some());
        shelved(&runs, dir.path());
        runs.keep(
            desk,
            dir.path(),
            &Kept::Study(first.id.clone()),
            evening(250),
            Due::Close,
        )
        .expect("stamped");
        let view = Kept::Study(first.id.clone());
        assert!(runs.due(dir.path(), &view, evening(251)));
        let offline = |_: &SubscriptionKey, _, _| {
            Err(Unread {
                why: "offline".into(),
                tried: Vec::new(),
                unserved: false,
            })
        };
        runs.refresh(
            setup(desk, dir.path(), evening(251), Box::new(offline)),
            view.clone(),
        );
        settled(&runs, std::slice::from_ref(&view));
        for again in [
            runs.one(desk, Some(dir.path()), &first.id),
            Runs::default().one(desk, Some(dir.path()), &first.id),
        ] {
            let again = again.expect("held and stored");
            assert_eq!(again.card.as_ref(), Some(&card), "{again:?}");
            let reason = again.reason.unwrap_or_default();
            assert!(
                reason.contains("measured no symbol") && reason.contains("offline"),
                "{reason}"
            );
        }
        shelved(&runs, dir.path());
        assert!(!runs.due(dir.path(), &view, evening(251) + 3_600));
        assert!(
            runs.due(dir.path(), &view, evening(252)),
            "due at the next close"
        );
    }

    /// Every `changed` path `frames` holds now.
    fn drained(
        frames: &mut tokio::sync::broadcast::Receiver<crate::wire::ws::Stamped>,
    ) -> Vec<String> {
        let mut paths = Vec::new();
        while let Ok(stamped) = frames.try_recv() {
            if let ModelEvent::Changed { path } = stamped.1 {
                paths.push(path);
            }
        }
        paths
    }

    /// A study's end frames what it moved: the layout, badge and catalog,
    /// once each after its last `studies` frame, and again after a run again
    /// restores the card before.
    #[test]
    fn a_study_end_frames_the_layout_badge_and_catalog() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let list: Vec<Value> = ([100, 200].iter())
            .map(|&i| json!({"symbol": "equity:SIMA", "at_utc": bars[i].time}))
            .collect();
        let spec = serde_json::from_value(json!({"events": {"list": list}, "horizons": [1]}))
            .expect("a spec");
        let changes = Stamper::booted();
        let mut frames = changes.subscribe();
        let runs = Runs::framing(changes);
        let now = bars[250].time + 22 * 3_600;
        let good = bars.clone();
        let first = (runs.study(
            &setup(
                desk,
                dir.path(),
                now,
                Box::new(move |_: &SubscriptionKey, _, _| Ok(good.clone().into())),
            ),
            &Lane::start(),
            spec,
            &[],
            &Carried::default(),
            &|_| {},
        ))
        .expect("runs");
        let verdict: Vec<String> = ["layout", "badge", "catalog"]
            .iter()
            .map(|what| format!("desk/{desk}/{what}"))
            .collect();
        let paths = drained(&mut frames);
        let tail = paths.len() - verdict.len();
        let mut moved = paths[tail..].to_vec();
        moved.sort();
        let mut want = verdict.clone();
        want.sort();
        assert_eq!(moved, want, "{paths:?}");
        let study = format!("desk/{desk}/studies/{}", first.id);
        assert!(paths[..tail].iter().all(|p| *p == study), "{paths:?}");

        let offline = |_: &SubscriptionKey, _, _| {
            Err(Unread {
                why: "offline".into(),
                tried: Vec::new(),
                unserved: false,
            })
        };
        let view = Kept::Study(first.id.clone());
        runs.keep(
            desk,
            dir.path(),
            &Kept::Study(first.id.clone()),
            now,
            Due::Close,
        )
        .expect("stamped");
        drained(&mut frames);
        runs.refresh(
            setup(desk, dir.path(), now + 86_400, Box::new(offline)),
            view.clone(),
        );
        settled(&runs, std::slice::from_ref(&view));
        let paths = drained(&mut frames);
        for what in &verdict {
            let n = paths.iter().filter(|p| *p == what).count();
            assert_eq!(
                n, 2,
                "the end and the restored card each frame {what}: {paths:?}"
            );
        }
        let last = paths
            .iter()
            .rposition(|p| *p == study)
            .expect("a study frame");
        assert!(
            paths[last..].iter().filter(|p| verdict.contains(p)).count() >= verdict.len(),
            "{paths:?}"
        );
    }

    /// Fri 2026-11-13, 16:00 ET.
    const CLOSE: i64 = 1_794_603_600;

    /// A daily table stored under `dir`, last computed an hour before
    /// [`CLOSE`]; its id.
    fn daily_table(dir: &Path) -> String {
        let id = taji_types::ids::mint("table").to_string();
        std::fs::create_dir_all(dir.join(TABLES)).unwrap();
        let spec = json!({"universe": {"list": ["equity:SIMA"]}, "columns": []});
        let spec = serde_json::from_value(spec).expect("a spec");
        let mut body = table::planned(&id, spec, None, CLOSE).expect("plans");
        body.computed_utc = CLOSE - 3_600;
        std::fs::write(
            dir.join(TABLES).join(format!("{id}.json")),
            serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
        id
    }

    /// What `desk` has due just before [`CLOSE`] and just after, its tables
    /// stored under `dir`.
    fn due_around(desk: &Desk, dir: &Path) -> [Vec<(DeskId, Kept)>; 2] {
        let dirs = |_: DeskId| Some(dir.to_owned());
        let desks = std::slice::from_ref(desk);
        [CLOSE - 60, CLOSE + 60].map(|now| Runs::default().due_on(desks, dirs, now))
    }

    /// Decision 12: a table docked in a layout that is not showing still
    /// recomputes at its close.
    #[test]
    fn a_kept_table_in_a_shelved_layout_recomputes_at_its_close() {
        let dir = tempfile::tempdir().unwrap();
        let id = daily_table(dir.path());
        let mut grid = taji_pane_layout::PaneLayout::create();
        let props = json!({"source": {"table": id}});
        grid.insert_pane_with(1, |id| {
            Box::new(taji_pane_layout::KindPane {
                id,
                kind: taji_pane_layout::PaneKindRecord::Plugin(crate::stock_panes::TABLE.into()),
                props,
                unread: None,
            })
        });
        grid.set_workspace_layout(taji_pane_layout::Tree::single(1))
            .unwrap();
        let mut desk = Desk::new(grid);
        desk.shelve();
        desk.open_layout(None);
        assert_eq!(
            due_around(&desk, dir.path()),
            [vec![], vec![(desk.id, Kept::Table(id))]]
        );
    }

    /// Decision 12: a table no pane shows recomputes at its close while an
    /// alert or a watchlist column reads it.
    #[test]
    fn a_table_an_alert_or_a_column_reads_recomputes_with_no_pane() {
        let dir = tempfile::tempdir().unwrap();
        let (alerted, columned) = (daily_table(dir.path()), daily_table(dir.path()));
        let mut desk = Desk::new(taji_pane_layout::PaneLayout::create());
        let trigger = serde_json::from_value(json!({
            "symbol": "equity:SIMA", "when": "above", "session": "regular",
            "of": {"tool": {"table": alerted, "column": "rank"}}, "price": 3.0,
        }))
        .expect("a trigger");
        let alert = taji_pane_layout::Alert::default();
        desk.watches.push(crate::watches::new(trigger, alert, 0));
        let column = json!({"tool": {"table": columned, "column": "score"}});
        (desk.watchlists.columns).push(serde_json::from_value(column).expect("a column"));
        let [before, after] = due_around(&desk, dir.path());
        assert_eq!(before, []);
        assert_eq!(
            after,
            [
                (desk.id, Kept::Table(alerted)),
                (desk.id, Kept::Table(columned))
            ]
        );
    }

    /// A table kept `pre_open` is due at 09:00 New York on a session day, not
    /// a minute before, nor at a close, a weekend or a holiday; one stored
    /// with no `due` stays due at each close.
    #[test]
    fn a_view_kept_pre_open_is_due_at_nine_new_york_on_a_session_day() {
        const MON_NINE: i64 = CLOSE + 3 * 86_400 - 7 * 3_600;
        const WED_CLOSE: i64 = CLOSE + 12 * 86_400;
        const THANKSGIVING_NINE: i64 = WED_CLOSE + 17 * 3_600;
        let dir = tempfile::tempdir().unwrap();
        let id = daily_table(dir.path());
        let view = Kept::Table(id.clone());
        let path = dir.path().join(TABLES).join(format!("{id}.json"));
        let mut body: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        body.as_object_mut().unwrap().remove("due");
        std::fs::write(&path, body.to_string()).unwrap();
        let runs = Runs::default();
        assert!(
            !runs.due(dir.path(), &view, CLOSE - 60),
            "no due: not before"
        );
        assert!(runs.due(dir.path(), &view, CLOSE + 60), "no due: its close");

        runs.keep(DeskId::new(), dir.path(), &view, CLOSE, Due::PreOpen)
            .expect("stamped");
        let stored = stored(dir.path(), id.parse().unwrap()).expect("stored");
        assert_eq!(stored.due, Due::PreOpen);
        for runs in [runs, Runs::default()] {
            assert!(!runs.due(dir.path(), &view, CLOSE + 60), "a close");
            assert!(
                !runs.due(dir.path(), &view, MON_NINE - 3_600),
                "the weekend"
            );
            assert!(!runs.due(dir.path(), &view, MON_NINE - 60), "08:59");
            assert!(runs.due(dir.path(), &view, MON_NINE), "09:00");
        }

        let mut body: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        body["computed_utc"] = (WED_CLOSE + 3_600).into();
        std::fs::write(&path, body.to_string()).unwrap();
        let runs = Runs::default();
        assert!(
            !runs.due(dir.path(), &view, THANKSGIVING_NINE + 60),
            "a holiday"
        );
        assert!(
            runs.due(dir.path(), &view, THANKSGIVING_NINE + 86_400),
            "the day after"
        );
    }

    /// A stored table nothing shows or reads is not recomputed.
    #[test]
    fn a_table_nothing_names_is_not_recomputed() {
        let dir = tempfile::tempdir().unwrap();
        daily_table(dir.path());
        let desk = Desk::new(taji_pane_layout::PaneLayout::create());
        assert_eq!(due_around(&desk, dir.path()), [vec![], vec![]]);
    }

    /// A kept view whose stored file is corrupt warns once per run of Taji,
    /// not at every poll.
    #[test]
    fn a_corrupt_kept_file_warns_once() {
        let logged = crate::logged();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(STUDIES)).unwrap();
        let id = "study-corrupt-k11";
        std::fs::write(dir.path().join(STUDIES).join(format!("{id}.json")), "{").unwrap();
        let (runs, view) = (Runs::default(), Kept::Study(id.to_owned()));
        for _ in 0..3 {
            assert!(!runs.due(dir.path(), &view, 1_765_000_000));
        }
        let warned = (logged.lock().unwrap().iter())
            .filter(|line| line.contains(id))
            .count();
        assert_eq!(warned, 1);
    }

    /// `view`, stored under `dir`, is not due at any of three polls, which
    /// warn of it once.
    fn assert_dead(dir: &Path, view: &Kept) {
        let logged = crate::logged();
        let runs = Runs::default();
        for _ in 0..3 {
            assert!(!runs.due(dir, view, CLOSE + 60), "{view:?}");
        }
        let warned = (logged.lock().unwrap().iter())
            .filter(|line| line.contains(view.id()))
            .count();
        assert_eq!(warned, 1, "{view:?}");
    }

    #[test]
    fn a_kept_study_whose_spec_does_not_read_or_plan_is_not_due_and_warns_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(STUDIES)).unwrap();
        let refused = json!({
            "events": {"list": [{"symbol": "equity:SIMA", "at_utc": 1}]},
            "measure": "excursion",
            "benchmark": "equity:SIMX",
        });
        for (id, spec) in [
            ("study-unread-k12", json!({"gone": 1})),
            ("study-refused-k12", refused),
        ] {
            let body = json!({"at_utc": 1, "spec": spec});
            let path = dir.path().join(STUDIES).join(format!("{id}.json"));
            std::fs::write(path, body.to_string()).unwrap();
            assert_dead(dir.path(), &Kept::Study(id.to_owned()));
        }
    }

    #[test]
    fn a_kept_table_whose_spec_does_not_read_is_not_due_and_warns_once() {
        let dir = tempfile::tempdir().unwrap();
        let id = daily_table(dir.path());
        let path = dir.path().join(TABLES).join(format!("{id}.json"));
        let mut body: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        body["spec"]["gone"] = 1.into();
        std::fs::write(path, body.to_string()).unwrap();
        assert_dead(dir.path(), &Kept::Table(id));
    }

    /// A planted study was computed at 0, where its spec's span is empty: it
    /// is planned as of the poll, as its run will be.
    #[test]
    fn a_planted_study_is_due_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let spec = json!({"events": {"list": [{"symbol": "equity:SIMA", "at_utc": 1}]}});
        let spec = serde_json::from_value(spec).expect("a spec");
        run::plant(dir.path(), "study-planted-k12", spec, None, &[]).unwrap();
        let view = Kept::Study("study-planted-k12".to_owned());
        assert!(Runs::default().due(dir.path(), &view, CLOSE + 60));
    }

    #[test]
    fn a_cancelled_study_reads_cancelled_once_reloaded_from_disk() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let bars = daily();
        let now = bars[459].time + 86_400;
        let spec = serde_json::from_value(json!({
            "events": {"list": [
                {"symbol": "equity:SIMA", "at_utc": bars[100].time},
                {"symbol": "equity:SIMB", "at_utc": bars[100].time},
            ]},
        }))
        .expect("a spec");
        let (open, gate) = mpsc::channel::<()>();
        let read = move |key: &SubscriptionKey, _, _| {
            if key.symbol == crate::it("equity:SIMA") {
                let _ = gate.recv_timeout(HANG);
            }
            Ok(bars.clone().into())
        };
        let runs = Runs::default();
        let _reply = runs.start(setup(desk, dir.path(), now, Box::new(read)), spec);
        let start = Instant::now();
        let id = loop {
            if let Some(run) = runs.list(desk, None).0.pop() {
                break run.id;
            }
            assert!(start.elapsed() < HANG, "the run is held");
        };
        runs.cancel(desk, &id).expect("running");
        // A cancel before the first read leaves no read waiting.
        let _ = open.send(());
        let cancelled = ended(&runs, desk, &id);
        assert_eq!(cancelled.state, RunState::Cancelled);
        drop(runs);
        let reloaded = (Runs::default().one(desk, Some(dir.path()), &id)).expect("stored");
        assert!(cancelled.elapsed_ms.is_some() && reloaded.elapsed_ms.is_none());
        assert_eq!(
            StudyRun {
                elapsed_ms: None,
                refused: None,
                ..cancelled
            },
            reloaded
        );
    }

    /// A playbook's rank step stores its table again: the held copy an alert
    /// reads is dropped with it, so a rank alert reads the ranked cell, and the
    /// desk's shelf holds the table ranked.
    #[test]
    fn a_playbooks_rank_drops_the_table_an_alert_holds() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let id = taji_types::ids::mint("table").to_string();
        let cell = |value: f64| json!([{"value": value, "provider": null, "at_utc": 5}]);
        let mut table: Table = serde_json::from_value(json!({"id": id, "title": "Movers",
            "computed_utc": 5, "spec": {"universe": {"list": []}, "columns": []},
            "columns": [{"name": "gap", "label": "Gap", "unit": null, "how": ""}],
            "rows": [{"symbol": "equity:S1", "cells": cell(1.0)},
                     {"symbol": "equity:AAPL", "cells": cell(2.0)}],
            "gaps": [], "assumed": []}))
        .expect("a table");
        std::fs::create_dir_all(dir.path().join(TABLES)).unwrap();
        std::fs::write(
            dir.path().join(TABLES).join(format!("{id}.json")),
            serde_json::to_vec(&table).unwrap(),
        )
        .unwrap();
        let runs = Runs::default();
        let rank_of = |runs: &Runs| {
            let held = runs.reach().table(desk, dir.path(), &id).expect("stored");
            crate::reach::cell(&held, crate::reach::RANK, "equity:AAPL").map(|cell| cell.value)
        };
        assert_eq!(rank_of(&runs), None, "unranked as computed");
        shelved(&runs, dir.path());
        let by = serde_json::from_value(json!({"of": "t", "weights": {"gap": 1}})).unwrap();
        runs.rank(desk, dir.path(), &mut table, by).expect("ranks");
        assert_eq!(rank_of(&runs), Some(1.0));
        shelved(&runs, dir.path());
    }

    /// A plane serving [`daily`]'s bars for every symbol.
    struct Served;

    #[async_trait::async_trait]
    impl HistoryPlane for Served {
        async fn get(
            &self,
            ask: &Get,
            _: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let bars: Vec<OHLCV> = (daily().into_iter())
                .filter(|bar| ask.from.is_none_or(|from| bar.time >= from) && bar.time < ask.to)
                .collect();
            Ok(Ok(taji_trading::hub::bars_answer(ask, None, &bars)))
        }
    }

    /// Decision 3, amendment 10: a study planted at build reads as a run not
    /// yet begun, is no test until it runs, and its first run takes the
    /// playbook's question and defaults it was planted with.
    #[test]
    fn a_planted_study_reads_running_with_its_spec_and_runs_with_its_playbooks_defaults() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let id = taji_types::ids::mint("study").to_string();
        let events = crate::badge::tests::trigger(crate::badge::tests::rsi("rsi"));
        let spec: Spec =
            serde_json::from_value(json!({"events": events, "horizons": [1]})).expect("a spec");
        let played = [Assumed {
            param: "symbol".into(),
            value: crate::study::stat::AssumedValue::Word("equity:SIMA".into()),
        }];
        let question = "Does SIMA rise after RSI crosses 30?";
        run::plant(dir.path(), &id, spec.clone(), Some(question), &played).expect("planted");

        let read = Runs::default().one(desk, Some(dir.path()), &id);
        let read = read.expect("stored");
        assert_eq!(
            (read.state, read.done, read.of, &read.card, &read.reason),
            (RunState::Running, 0, 1, &None, &None)
        );
        assert_eq!(read.spec.as_ref(), Some(&spec));
        assert_eq!(super::spec(dir.path(), &id), Some(spec));
        let scanned = studies(dir.path());
        assert_eq!(scanned.len(), 1, "the badge scan reads it");
        let rsi = crate::badge::Signal::Indicator("rsi".into());
        assert!(
            !crate::badge::badge(&scanned, &rsi).tested,
            "and counts no test"
        );

        let bars = daily();
        let now = bars[459].time + 86_400;
        let read = move |_: &SubscriptionKey, _, _| Ok(bars.clone().into());
        let runs = Runs::default();
        let view = Kept::Study(id.clone());
        runs.first(
            setup(desk, dir.path(), now, Box::new(read)),
            vec![view.clone()],
        );
        settled(&runs, &[view]);
        let ran = runs.one(desk, Some(dir.path()), &id).expect("held");
        assert_eq!(ran.state, RunState::Done, "{:?}", ran.reason);
        assert_eq!(ran.card.expect("a card").assumed[0], played[0]);
        let path = dir.path().join(STUDIES).join(format!("{id}.json"));
        let stored: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            (stored["question"].as_str(), stored["at_utc"].as_i64()),
            (Some(question), Some(now))
        );
    }

    /// Decision 3, amendment 10: `first` computes a planted table, then the
    /// rank study on it, one after the other; each is held running from the
    /// call, so the poll does not start it twice, and a restart before it
    /// finds each due at once.
    #[test]
    fn first_computes_a_table_then_the_rank_study_on_it_neither_due_while_it_runs() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let now = CLOSE + 3_600;
        let t = taji_types::ids::mint("table").to_string();
        let s = taji_types::ids::mint("study").to_string();
        let spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
            "columns": ["last"],
        }))
        .expect("a table spec");
        let rank = serde_json::from_value(json!({"of": "t", "weights": {"last": 1}})).unwrap();
        table::plant(dir.path(), &t, spec, Some(rank), now).expect("planted");
        let planted = stored(dir.path(), t.parse().unwrap()).expect("stored");
        assert_eq!((planted.computed_utc, planted.rows.len()), (0, 0));
        assert!(planted.rank.is_some(), "a rank study replays its rank");
        let ranks: Spec = serde_json::from_value(json!({
            "events": {"rank": t, "top": 1, "each": "week"},
            "from_utc": now - 28 * 86_400,
            "horizons": [1],
        }))
        .expect("a rank study");
        run::plant(dir.path(), &s, ranks, None, &[]).expect("planted");
        let views = [Kept::Table(t.clone()), Kept::Study(s.clone())];
        for view in &views {
            assert!(
                Runs::default().due(dir.path(), view, now),
                "{view:?} due at once"
            );
        }

        let changes = Stamper::booted();
        let mut frames = changes.subscribe();
        let runs = Runs::framing(changes);
        let (plane, open, _begun) = gated();
        let mut setup = setup(
            desk,
            dir.path(),
            now,
            Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
        );
        setup.hub = plane;
        runs.first(setup, views.to_vec());
        until("the table runs", || {
            runs.table_run(desk, &t)
                .is_some_and(|run| run.state == RunState::Running)
        });
        for view in &views {
            assert!(!runs.due(dir.path(), view, now), "{view:?} held running");
        }
        drop(open);
        settled(&runs, &views);

        let table = stored(dir.path(), t.parse().unwrap()).expect("stored");
        assert_eq!((table.computed_utc, table.rank.is_some()), (now, true));
        let study = runs.one(desk, Some(dir.path()), &s).expect("held");
        assert_eq!(study.state, RunState::Done, "{:?}", study.reason);
        assert!(study.card.is_some());
        let mut paths = Vec::new();
        while let Ok(stamped) = frames.try_recv() {
            if let ModelEvent::Changed { path } = stamped.1 {
                paths.push(path);
            }
        }
        let computed = (paths.iter()).rposition(|p| *p == format!("desk/{desk}/tables/{t}"));
        let ranked = (paths.iter()).position(|p| *p == format!("desk/{desk}/studies/{s}"));
        assert!(
            computed
                .zip(ranked)
                .is_some_and(|(computed, ranked)| computed < ranked),
            "{paths:?}"
        );
        for view in &views {
            assert!(!runs.due(dir.path(), view, now), "{view:?} computed");
        }
    }

    /// Amendment 1 (M4 K4's path), across a build: a `{tool}` alert added on a planted
    /// table seeds nothing, and the table's first compute seeds it without
    /// firing, though its condition holds.
    #[test]
    fn a_tool_alert_on_a_planted_table_does_not_fire_on_its_first_compute() {
        let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
        let now = daily()[459].time + 86_400;
        let id = taji_types::ids::mint("table").to_string();
        let spec = serde_json::from_value(json!({
            "universe": {"list": ["equity:SIMA"]},
            "columns": ["last"],
        }))
        .expect("a table spec");
        table::plant(dir.path(), &id, spec, None, now).expect("planted");
        let body = json!({"symbol": "equity:SIMA", "when": "above", "price": 1,
            "of": {"tool": {"table": id, "column": "last"}}});
        let body = serde_json::from_value(body).expect("an alert");
        let (trigger, alert) = crate::watches::adding(&body, 0).expect("adds");
        let mut watch = crate::watches::new(trigger, alert, 0);
        let planted = stored(dir.path(), id.parse().unwrap());
        crate::watches::tooled(&mut watch, planted.as_ref()).expect("its column is planted");
        assert_eq!(watch.tool, None, "a table never computed seeds nothing");

        let mut setup = setup(
            desk,
            dir.path(),
            now,
            Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
        );
        setup.hub = Arc::new(Served);
        let (runs, view) = (Runs::default(), Kept::Table(id.clone()));
        runs.first(setup, vec![view.clone()]);
        settled(&runs, &[view]);
        let table = stored(dir.path(), id.parse().unwrap()).expect("computed");
        assert_eq!(table.computed_utc, now);
        let zone = jiff::tz::TimeZone::UTC;
        let fired = crate::watches::tool_trip(&mut watch, Some(&table), None, now, &zone);
        assert!(fired.is_none(), "seeded, not fired");
        let seeded = taji_pane_layout::ToolJudged {
            computed_utc: now,
            held: true,
        };
        assert_eq!(watch.tool, Some(seeded), "{table:?}");
    }
}
