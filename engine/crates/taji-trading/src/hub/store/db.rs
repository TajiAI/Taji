//! The store's files under one root and their connections in this process.
//! DuckDB's file lock is the process's: a second kernel on the root is refused,
//! but a second open inside this process would not be, so every caller clones
//! the connection to `<root>/taji.duckdb` kept here. Reads of rows go through
//! [`read`], on the root's workers ([`super::pool`]), and of the catalog through
//! [`catalog`]; writes on the root's one writer thread, so two writes never
//! conflict, and those queued together commit as one transaction per file, rows
//! first ([`writer`]). [`write`] queues; [`write_sync`] blocks until it commits.
//! A read made meanwhile sees what stood before and may fetch again. Each write
//! takes the next seq as it is queued, marked on the datasets it declares
//! ([`Touches`], [`Writes`]), and the writer raises `ended` past it once it has
//! ended: a [`super::Window`] tells a read whether a write raced it. The last
//! [`super::Store`] at a root waits out the writes queued at it as it drops; the
//! root's connections, workers and writer close with their last hold. An open
//! that finds the rows' file or the catalog damaged sets that one aside
//! ([`set_aside`]) and refills it from the log; a damaged log, and a file the
//! disk will not give, are refused and left ([`failed`]).

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock, PoisonError, Weak, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use arrow::array::{Decimal128Array, RecordBatch};
use duckdb::{Config, Connection};
use rust_decimal::Decimal;
use taji_brokerage::Lane;
use taji_brokerage::read::dec_at;
use tokio::sync::watch;

use super::catalog::{self as catalog_db, Catalog};
use super::dump;
use super::pool::{self, Pool};
use super::pulls::Pulls;

/// The store's file under its root.
pub const FILE: &str = "taji.duckdb";

const SCHEMA_SQL: &str = include_str!("schema.sql");

/// `meta.schema`: bumped by a change to `schema.sql` that alters or drops a
/// table or column, so a file of an older layout is set aside and what the log
/// holds is rebuilt, and one of a newer layout is refused.
/// A new table is not: `schema.sql` runs on every open and creates it.
pub(super) const SCHEMA: i64 = 16;

/// A price's, an IV's or a greek's column, `DECIMAL(18,9)`: an `i64` in
/// DuckDB, a 1e-9 price grid exact.
pub(in crate::hub) const PRICE: (u8, i8) = (18, 9);
/// A whole count's column (`trade_count`, a chain's `volume`,
/// `open_interest` and sizes), `DECIMAL(18,6)`.
pub(super) const COUNT: (u8, i8) = (18, 6);

/// `value` at [`PRICE`]'s places, half to even: how a model output or a
/// derived average (an IV, a greek, a vwap) enters the hub, so what it serves
/// fresh is what the store holds.
pub(in crate::hub) fn price_places(value: Decimal) -> Decimal {
    let places = u32::try_from(PRICE.1).expect("a store scale");
    value.round_dp_with_strategy(places, rust_decimal::RoundingStrategy::MidpointNearestEven)
}

/// `value`'s mantissa in a `DECIMAL(precision, scale)` column; `None` for
/// one it cannot carry exactly: more places than `scale`, or past `precision`.
pub(in crate::hub) fn mantissa(value: Decimal, (precision, scale): (u8, i8)) -> Option<i128> {
    let value = value.normalize();
    let shift = u32::try_from(i64::from(scale) - i64::from(value.scale())).ok()?;
    let m = value.mantissa().checked_mul(10i128.checked_pow(shift)?)?;
    (m.unsigned_abs() < 10u128.pow(u32::from(precision))).then_some(m)
}

/// `values` as a `width` column; one it cannot carry is null ([`mantissa`]).
pub(in crate::hub) fn column(
    values: impl IntoIterator<Item = Option<Decimal>>,
    (precision, scale): (u8, i8),
) -> Decimal128Array {
    values
        .into_iter()
        .map(|v| v.and_then(|v| mantissa(v, (precision, scale))))
        .collect::<Decimal128Array>()
        .with_precision_and_scale(precision, scale)
        .expect("a store width is a valid decimal")
}

/// A wider decimal column at `width`; else the first row it cannot carry
/// exactly.
pub(super) fn narrow(wide: &Decimal128Array, width: (u8, i8)) -> Result<Decimal128Array, usize> {
    let values: Vec<Option<Decimal>> = (0..wide.len()).map(|i| dec_at(wide, i)).collect();
    match values
        .iter()
        .position(|v| v.is_some_and(|v| mantissa(v, width).is_none()))
    {
        Some(i) => Err(i),
        None => Ok(column(values, width)),
    }
}

/// Rows per row group of the store's tables, given at every attach (DuckDB
/// keeps no size in the file): at 200 M bars the one size whose 17.5k-row
/// read held 10 ms and whose piece delete held 50 ms.
const ROW_GROUP_SIZE: u32 = 30_720;

/// The catalog the store's file is attached as, every connection's default.
pub(super) const CATALOG: &str = "store";

/// Why a store would not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// Another process holds the file: DuckDB's own words.
    Held(String),
    Failed(String),
}

impl std::fmt::Display for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Held(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The root [`super::Store::memory`] names: never created, its database in memory.
pub(super) fn memory_root() -> PathBuf {
    std::env::temp_dir().join(format!("taji-memory-store-{}", std::process::id()))
}

/// Whether `root` is in memory: [`memory_root`], or a store of its own under it
/// (`Store::own_memory`).
pub(super) fn in_memory(root: &Path) -> bool {
    let process = memory_root();
    root == process || root.parent() == Some(process.as_path())
}

/// The memdb name of the in-memory root `root`'s `file`: memdb shares a database
/// across connections only under a name starting with `/`, which a Windows path is not.
pub(super) fn memdb(root: &Path, file: &str) -> String {
    match root.strip_prefix(memory_root()).ok().and_then(Path::to_str) {
        Some(own) if !own.is_empty() => format!("file:/{own}-{file}?vfs=memdb"),
        _ => format!("file:/{file}?vfs=memdb"),
    }
}

/// Live, interactive and bulk workers per root. Tests hold many roots open at
/// once: one each there.
#[cfg(not(any(test, feature = "test-support")))]
const WORKERS: [usize; 3] = [1, 2, 2];
#[cfg(any(test, feature = "test-support"))]
const WORKERS: [usize; 3] = [1, 1, 1];

/// A write queued for the writer: its rows run inside a transaction on the
/// rows' file, then its catalog half inside one on the catalog, either run again
/// where the batch it was in rolled back, then ended once.
trait Job: Send {
    /// Whether its rows ran clean: one that did not rolls its batch back.
    fn rows(&mut self, c: &Connection) -> bool;
    /// Whether its catalog half ran clean, its pulls marked applied with it.
    fn catalog(&mut self, c: &rusqlite::Connection) -> bool;
    /// Its pulls marked applied with `why` they hold nothing: alone, its own
    /// transactions having failed.
    fn refused(&mut self, c: &rusqlite::Connection, why: &str);
    /// Its answer, else its own error or the commit's.
    fn end(self: Box<Self>, committed: Result<(), String>);
    /// The seq it was queued as ([`Writes`]); none for one no read waits on.
    fn seq(&self) -> Option<u64>;
}

type WriteJob = Box<dyn Job>;

/// The pulls a write takes in, each a row of `applied` under `dataset`.
#[derive(Debug, Default)]
pub(in crate::hub) struct Applying {
    pub dataset: i64,
    pub pulls: Vec<i64>,
}

/// The datasets a write declares as it is queued. A site naming datasets names
/// every one whose rows, coverage or `applied` rows it changes; one that cannot
/// is `All`, so an undeclared write moves every [`super::Window`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::hub) enum Touches {
    /// It changes no dataset's rows, coverage or pulls.
    None,
    Some(Vec<i64>),
    All,
}

/// The writes queued at one open, in the writer's order: the last seq taken,
/// the newest that touched each dataset, and the newest undeclared one.
#[derive(Debug, Default)]
pub(in crate::hub) struct Writes {
    next: u64,
    pub(super) touched: HashMap<i64, u64>,
    pub(super) all: u64,
}

struct Write<A, T, R, C, E> {
    held: Arc<Held>,
    seq: u64,
    applying: Applying,
    rows: R,
    catalog: C,
    done: Option<A>,
    out: Option<Result<T, String>>,
    end: E,
}

impl<A, T, R, C, E> Job for Write<A, T, R, C, E>
where
    A: Send,
    T: Send,
    R: FnMut(&Connection) -> Result<A, String> + Send,
    C: FnMut(&rusqlite::Connection, &A) -> Result<T, String> + Send,
    E: FnOnce(Result<T, String>) + Send,
{
    fn rows(&mut self, c: &Connection) -> bool {
        let rows = catch_unwind(AssertUnwindSafe(|| (self.rows)(c)))
            .unwrap_or_else(|p| Err(pool::panicked(&*p)));
        match rows {
            Ok(done) => {
                self.done = Some(done);
                self.out = None;
                true
            }
            Err(why) => {
                self.done = None;
                self.out = Some(Err(why));
                false
            }
        }
    }

    fn catalog(&mut self, c: &rusqlite::Connection) -> bool {
        let Some(done) = &self.done else {
            return false;
        };
        let out = catch_unwind(AssertUnwindSafe(|| {
            let out = (self.catalog)(c, done)?;
            for pull in &self.applying.pulls {
                catalog_db::mark_applied(c, *pull, self.applying.dataset, None)?;
            }
            Ok(out)
        }))
        .unwrap_or_else(|p| Err(pool::panicked(&*p)));
        let clean = out.is_ok();
        self.out = Some(out);
        clean
    }

    fn refused(&mut self, c: &rusqlite::Connection, why: &str) {
        let why = match &self.out {
            Some(Err(own)) => own.as_str(),
            _ => why,
        };
        for pull in &self.applying.pulls {
            if let Err(e) = catalog_db::mark_applied(c, *pull, self.applying.dataset, Some(why)) {
                log::warn!("store: pull {pull} not marked ({e})");
            }
        }
    }

    fn end(self: Box<Self>, committed: Result<(), String>) {
        let Self { held, out, end, .. } = *self;
        let out = match (out, committed) {
            (Some(Ok(out)), Ok(())) => Ok(out),
            (Some(Err(why)), _) | (_, Err(why)) => Err(why),
            (None, Ok(())) => Err("store writer: the write never ran".into()),
        };
        end(out);
        // After the end: it may reach the root by path.
        drop(held);
    }

    fn seq(&self) -> Option<u64> {
        Some(self.seq)
    }
}

/// Ends its [`Held::drain`] once every job queued before it has ended. It holds
/// no [`Held`]: the last one may then drop on the drain's thread, which joins
/// the writer.
struct Drained(mpsc::SyncSender<()>);

impl Job for Drained {
    fn rows(&mut self, _: &Connection) -> bool {
        true
    }

    fn catalog(&mut self, _: &rusqlite::Connection) -> bool {
        true
    }

    fn refused(&mut self, _: &rusqlite::Connection, _: &str) {}

    fn end(self: Box<Self>, _: Result<(), String>) {
        let _ = self.0.send(());
    }

    fn seq(&self) -> Option<u64> {
        None
    }
}

/// `rows` then `catalog` queued on `root`'s writer as the next seq, marked on
/// `touches`, `end` given the answer.
fn queue<A, T>(
    root: &Path,
    touches: Touches,
    applying: Applying,
    rows: impl FnMut(&Connection) -> Result<A, String> + Send + 'static,
    catalog: impl FnMut(&rusqlite::Connection, &A) -> Result<T, String> + Send + 'static,
    end: impl FnOnce(Result<T, String>) + Send + 'static,
) -> Result<(), String>
where
    A: Send + 'static,
    T: Send + 'static,
{
    let held = held(root).map_err(|e| e.to_string())?;
    let writer = (held.writer.as_ref()).ok_or_else(|| "store writer: gone".to_string())?;
    let mut writes = held.writes.lock().unwrap_or_else(PoisonError::into_inner);
    writes.next += 1;
    let seq = writes.next;
    match touches {
        Touches::None => {}
        Touches::Some(ids) => {
            for id in ids {
                writes.touched.insert(id, seq);
            }
        }
        Touches::All => writes.all = seq,
    }
    let job: WriteJob = Box::new(Write {
        held: held.clone(),
        seq,
        applying,
        rows,
        catalog,
        done: None,
        out: None,
        end,
    });
    // Sent under the lock, so the writer runs the jobs in seq order: safe while the
    // channel is unbounded; a bounded send would block here holding the lock.
    writer
        .send(job)
        .map_err(|_| "store writer: gone".to_string())
}

/// `root`'s pull log, opened with its database, under its lock.
///
/// # Errors
/// As [`conn`].
pub(super) fn pulls(root: &Path) -> Result<Arc<Pulls>, Open> {
    Ok(held(root)?.pulls.clone())
}

/// `root`'s catalog, the readers' connection, opened with its database, under
/// its lock.
///
/// # Errors
/// As [`conn`].
pub(super) fn catalog(root: &Path) -> Result<Arc<Catalog>, Open> {
    Ok(held(root)?.catalog.clone())
}

/// A connection to `root`'s database, opened (and its schema run) on first
/// use: a nested read's, and a test's.
///
/// # Errors
/// [`Open::Held`] where another process holds the file, else [`Open::Failed`].
pub(super) fn conn(root: &Path) -> Result<Connection, Open> {
    held(root)?
        .conn()
        .map_err(|e| Open::Failed(format!("{}: {e}", root.display())))
}

/// Another connection to `c`'s database, its default the store's catalog
/// (`USE` is a connection's own).
pub(super) fn clone(c: &Connection) -> duckdb::Result<Connection> {
    let c = c.try_clone()?;
    c.execute_batch(&format!("USE {CATALOG}"))?;
    Ok(c)
}

/// `root`'s workers, started with its connection: closed at once unless a
/// store at `root` holds it open.
#[cfg(test)]
pub(super) fn pool(root: &Path) -> Result<Arc<Pool>, Open> {
    Ok(held(root)?.pool.clone())
}

/// `rows` on `root`'s writer thread inside a transaction on the rows' file, then
/// `catalog` given their answer inside one on the catalog, marking `applying`'s
/// pulls applied. Queued after every write before it; the caller never waits:
/// `end` gets the commit's answer. A read made meanwhile sees what stood before
/// and may fetch again. Either half may run more than once ([`writer`]), so it
/// writes nothing but through its connection.
///
/// # Errors
/// The open's words, or the writer gone (the job dropped unrun).
pub(in crate::hub) fn write<A: Send + 'static>(
    root: &Path,
    applying: Applying,
    rows: impl FnMut(&Connection) -> Result<A, String> + Send + 'static,
    catalog: impl FnMut(&rusqlite::Connection, &A) -> Result<(), String> + Send + 'static,
    end: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    write_touching(root, Touches::All, applying, rows, catalog, end)
}

/// [`write`] declaring the datasets it `touches`.
///
/// # Errors
/// As [`write`].
pub(in crate::hub) fn write_touching<A: Send + 'static>(
    root: &Path,
    touches: Touches,
    applying: Applying,
    rows: impl FnMut(&Connection) -> Result<A, String> + Send + 'static,
    catalog: impl FnMut(&rusqlite::Connection, &A) -> Result<(), String> + Send + 'static,
    end: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    queue(root, touches, applying, rows, catalog, move |out| {
        if let Err(p) = catch_unwind(AssertUnwindSafe(|| end(out))) {
            log::warn!("{}", pool::panicked(&*p));
        }
    })
}

/// The same, the caller blocked until it commits ([`pool::wait`]): a user
/// command confirming its outcome, or store open.
///
/// # Errors
/// The open's words, a panicked job's, the job's own, or the commit's; the
/// pulls marked with the words.
pub(in crate::hub) fn write_sync<A: Send + 'static, T: Send + 'static>(
    root: &Path,
    applying: Applying,
    rows: impl FnMut(&Connection) -> Result<A, String> + Send + 'static,
    catalog: impl FnMut(&rusqlite::Connection, &A) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    write_sync_touching(root, Touches::All, applying, rows, catalog)
}

/// [`write_sync`] declaring the datasets it `touches`.
///
/// # Errors
/// As [`write_sync`].
pub(in crate::hub) fn write_sync_touching<A: Send + 'static, T: Send + 'static>(
    root: &Path,
    touches: Touches,
    applying: Applying,
    rows: impl FnMut(&Connection) -> Result<A, String> + Send + 'static,
    catalog: impl FnMut(&rusqlite::Connection, &A) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    queue(root, touches, applying, rows, catalog, move |out| {
        let _ = tx.send(out);
    })?;
    pool::wait(&rx).map_err(|_| "store writer: gone".to_string())?
}

/// The writer thread of the root `c` is a connection to: each job it receives
/// and every one queued behind it, run in one transaction per file with one
/// commit each, rows first, so coverage never names a row not committed. Where
/// the rows fail the batch rolls back and each job runs again alone, in order,
/// so one write's error costs no other its write (DuckDB has no savepoints, and
/// an error aborts the whole transaction); where only the catalog fails, each
/// job's catalog half does. A job that fails alone has its pulls marked with why.
/// `ended` rises to the newest seq of the jobs whose halves are done, before
/// their ends, so a caller its write answered reads a watermark past it.
fn writer(
    mut c: Connection,
    mut catalog: rusqlite::Connection,
    root: &Path,
    entry: Arc<Entry>,
    ended: watch::Sender<u64>,
) -> Result<(mpsc::Sender<WriteJob>, JoinHandle<()>), Open> {
    let (tx, rx) = mpsc::channel::<WriteJob>();
    #[cfg(test)]
    let root_of = root.to_path_buf();
    let thread = std::thread::Builder::new()
        .name("store-writer".into())
        .spawn(move || {
            pool::mark_worker();
            let mut rows = |jobs: &mut [WriteJob]| {
                let committed = commit_rows(&mut c, jobs);
                #[cfg(test)]
                if committed.is_ok() {
                    count_commit(&COMMITS, &root_of);
                }
                committed
            };
            let coverage = |c: &mut rusqlite::Connection, jobs: &mut [WriteJob]| {
                let committed = commit_catalog(c, jobs);
                #[cfg(test)]
                if committed.is_ok() {
                    count_commit(&CATALOG_COMMITS, &root_of);
                }
                committed
            };
            let done = |jobs: &[WriteJob]| {
                if let Some(seq) = jobs.iter().filter_map(|job| job.seq()).max() {
                    ended.send_replace(seq);
                }
            };
            while let Ok(first) = rx.recv() {
                let mut batch: Vec<WriteJob> =
                    std::iter::once(first).chain(rx.try_iter()).collect();
                if batch.len() > 1 && rows(&mut batch).is_ok() {
                    if coverage(&mut catalog, &mut batch).is_ok() {
                        done(&batch);
                        for job in batch {
                            job.end(Ok(()));
                        }
                    } else {
                        for mut job in batch {
                            let committed = coverage(&mut catalog, std::slice::from_mut(&mut job));
                            if let Err(why) = &committed {
                                job.refused(&catalog, why);
                            }
                            done(std::slice::from_ref(&job));
                            job.end(committed);
                        }
                    }
                    continue;
                }
                for mut job in batch {
                    let committed = rows(std::slice::from_mut(&mut job))
                        .and_then(|()| coverage(&mut catalog, std::slice::from_mut(&mut job)));
                    if let Err(why) = &committed {
                        job.refused(&catalog, why);
                    }
                    done(std::slice::from_ref(&job));
                    job.end(committed);
                }
            }
            drop(c);
            drop(catalog);
            drop(entry);
        })
        .map_err(|e| Open::Failed(format!("{}: {e}", root.display())))?;
    Ok((tx, thread))
}

/// `jobs`' rows in one transaction, committed only where each ran clean.
fn commit_rows(c: &mut Connection, jobs: &mut [WriteJob]) -> Result<(), String> {
    let tx = c.transaction().map_err(|e| e.to_string())?;
    if !jobs.iter_mut().all(|job| job.rows(&tx)) {
        return Err("rolled back".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

/// `jobs`' catalog halves in one transaction, committed only where each ran clean.
fn commit_catalog(c: &mut rusqlite::Connection, jobs: &mut [WriteJob]) -> Result<(), String> {
    let tx = c.transaction().map_err(|e| e.to_string())?;
    if !jobs.iter_mut().all(|job| job.catalog(&tx)) {
        return Err("rolled back".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
type Commits = LazyLock<Mutex<HashMap<PathBuf, usize>>>;

/// Commits per root's writer: a test counts a batch's.
#[cfg(test)]
static COMMITS: Commits = LazyLock::new(Mutex::default);
#[cfg(test)]
static CATALOG_COMMITS: Commits = LazyLock::new(Mutex::default);

#[cfg(test)]
fn count_commit(commits: &Commits, root: &Path) {
    *commits
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(root.to_path_buf())
        .or_default() += 1;
}

/// The commits `root`'s writer has made, per file: rows, then catalog.
#[cfg(test)]
pub(super) fn commits(root: &Path) -> (usize, usize) {
    let key = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let of = |commits: &Commits| {
        commits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .copied()
            .unwrap_or_default()
    };
    (of(&COMMITS), of(&CATALOG_COMMITS))
}

/// `job` on a connection to `root`'s database: on a worker of the read's
/// lane ([`pool::current`]); inline under [`Lane::Run`], or on a worker or
/// the writer already, where a nested read would wait on the thread it holds.
///
/// # Errors
/// The open's words, a panicked job's, or the job's own.
pub(in crate::hub) fn read<T: Send + 'static>(
    root: &Path,
    job: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let held = held(root).map_err(|e| e.to_string())?;
    let lane = pool::current();
    if pool::on_worker() || lane == Lane::Run {
        let c = held
            .conn()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        return job(&c);
    }
    held.pool.run(lane, job)?
}

/// The root one spelling of a path names, shared by every [`super::Store`] at
/// it: it pins the root's [`Held`] once used, until the last store drops.
pub(super) struct Root {
    held: Mutex<Option<Arc<Held>>>,
    /// A test root's directory, removed once nothing holds the root.
    #[cfg(any(test, feature = "test-support"))]
    temp: Option<PathBuf>,
}

impl std::fmt::Debug for Root {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Root")
    }
}

/// An opened root's queued writes end here, before its [`Held`] drops: each job
/// holds one through its end, so else the last could drop on the writer, which
/// nothing joins, and a query run on into the process's exit as DuckDB's static
/// tables are destroyed. A test root never opened removes its directory here; an
/// opened one's last [`Entry`] does, once its files are closed.
impl Drop for Root {
    fn drop(&mut self) {
        let held = self
            .held
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        #[cfg(any(test, feature = "test-support"))]
        if let Some(dir) = self.temp.as_ref().filter(|_| held.is_none()) {
            let _ = std::fs::remove_dir_all(dir);
        }
        // On a store thread the drain would wait on itself.
        if let Some(held) = held
            && !pool::on_worker()
        {
            held.drain();
        }
    }
}

static ROOTS: LazyLock<Mutex<HashMap<PathBuf, Weak<Root>>>> = LazyLock::new(Mutex::default);

/// The [`Root`] spelled `path`, a live one shared. Opens nothing.
pub(super) fn root(
    path: &Path,
    #[cfg(any(test, feature = "test-support"))] temp: Option<PathBuf>,
) -> Arc<Root> {
    let mut roots = ROOTS.lock().unwrap_or_else(PoisonError::into_inner);
    roots.retain(|_, w| w.strong_count() > 0);
    if let Some(root) = roots.get(path).and_then(Weak::upgrade) {
        return root;
    }
    let root = Arc::new(Root {
        held: Mutex::new(None),
        #[cfg(any(test, feature = "test-support"))]
        temp,
    });
    roots.insert(path.to_path_buf(), Arc::downgrade(&root));
    root
}

/// One open of a root's files: its [`Held`], its writer and each worker hold
/// one, each dropping it after its connections, so the files are closed once
/// the last is gone.
#[derive(Default)]
pub(super) struct Entry {
    #[cfg(any(test, feature = "test-support"))]
    removes: Mutex<Option<PathBuf>>,
}

impl Drop for Entry {
    // Takes no lock: it may drop on an open's failure path, under `FILES`.
    fn drop(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(dir) = self
            .removes
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = std::fs::remove_dir_all(dir);
        }
        CLOSED.notify_all();
    }
}

/// Each root's open, by its canonical path: one file, one open, however spelled.
type Files = HashMap<PathBuf, (Weak<Held>, Weak<Entry>)>;
static FILES: LazyLock<Mutex<Files>> = LazyLock::new(Mutex::default);
/// Notified as an [`Entry`] drops: a reopen waits for the last open's to.
static CLOSED: Condvar = Condvar::new();
/// The in-memory database's, held for the process: a later
/// [`super::Store::memory`] reads what an earlier one wrote.
static MEMORY: OnceLock<Arc<Held>> = OnceLock::new();

/// A root's connections, its read workers and its writer, and the ledger of
/// the writes queued at it: in memory, from 0, for as long as this open lives.
pub(super) struct Held {
    conn: Mutex<Connection>,
    pool: Arc<Pool>,
    writer: Option<mpsc::Sender<WriteJob>>,
    pub(super) writes: Mutex<Writes>,
    /// The newest seq ended, and every one before it.
    pub(super) ended: watch::Receiver<u64>,
    threads: Vec<JoinHandle<()>>,
    pulls: Arc<Pulls>,
    catalog: Arc<Catalog>,
    /// Last: it drops after `conn`.
    entry: Arc<Entry>,
}

impl Held {
    fn conn(&self) -> duckdb::Result<Connection> {
        clone(&self.conn.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Back once every write queued before this call has ended and dropped
    /// its hold on this.
    fn drain(&self) {
        let (tx, rx) = mpsc::sync_channel(1);
        if let Some(writer) = &self.writer
            && writer.send(Box::new(Drained(tx))).is_ok()
        {
            // A writer that died answers nothing: nothing of it is left to wait for.
            let _ = pool::wait(&rx);
        }
    }
}

impl Drop for Held {
    /// Off a store thread the threads are joined, so the files are closed when
    /// this returns; on one (the writer, or a worker) they end by themselves
    /// after their job.
    fn drop(&mut self) {
        drop(self.writer.take());
        self.pool.close();
        if !pool::on_worker() {
            for thread in self.threads.drain(..) {
                let _ = thread.join();
            }
        }
    }
}

/// `root`'s connections, workers and writer, opened on first use; pinned by
/// its [`Root`] while a store at it lives.
pub(super) fn held(root: &Path) -> Result<Arc<Held>, Open> {
    let pinned = (ROOTS.lock().unwrap_or_else(PoisonError::into_inner))
        .get(root)
        .and_then(Weak::upgrade);
    let slot = |r: &Root| {
        r.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    if let Some(held) = pinned.as_deref().and_then(slot) {
        return Ok(held);
    }
    let held = open_shared(root)?;
    let Some(pinned) = pinned else {
        return Ok(held);
    };
    #[cfg(any(test, feature = "test-support"))]
    if let Some(dir) = &pinned.temp {
        *held
            .entry
            .removes
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(dir.clone());
    }
    let held = (pinned.held.lock().unwrap_or_else(PoisonError::into_inner))
        .get_or_insert(held)
        .clone();
    Ok(held)
}

/// Whether `words`, SQLite's or DuckDB's, are of a disk with no room left.
fn is_full(words: &str) -> bool {
    full(words, system(112).as_deref())
}

/// [`is_full`] where Windows' own words for a full disk are `system`.
fn full(words: &str, system: Option<&str>) -> bool {
    let known = [
        "No space left",
        "not enough space",
        "database or disk is full",
    ];
    says(words, &known, system)
}

/// Whether `words`, SQLite's or DuckDB's, are of a file that is no database or
/// a damaged one: a read past its end and a WAL of another file among them, any
/// other failed read not.
pub(super) fn is_damage(words: &str) -> bool {
    damage(words, system(38).as_deref())
}

/// [`is_damage`] where Windows' own words for a read past a file's end are `system`.
fn damage(words: &str, system: Option<&str>) -> bool {
    let known = [
        "file is not a database",
        "database disk image is malformed",
        "malformed database schema",
        "not a valid DuckDB database file",
        "Data Corruption Error",
        "data may be corrupt",
        "does not match",
        "Could not read enough bytes",
        "Could not read all bytes",
        // Windows', of a read that starts past the end.
        "Reached the end of the file",
    ];
    says(words, &known, system)
}

/// Whether `words` hold any of `known`, or `system` where it is not empty.
fn says(words: &str, known: &[&str], system: Option<&str>) -> bool {
    let system = system.filter(|said| !said.is_empty());
    (known.iter().copied().chain(system)).any(|said| words.contains(said))
}

/// On Windows, its words for error `code`, which DuckDB's hold in the user's language.
fn system(code: i32) -> Option<String> {
    cfg!(windows).then(|| os_words(code))
}

/// The operating system's words for error `code`: Rust's, less its ` (os error N)`.
fn os_words(code: i32) -> String {
    let said = std::io::Error::from_raw_os_error(code).to_string();
    let bare = said.strip_suffix(&format!(" (os error {code})"));
    bare.unwrap_or(&said).to_string()
}

/// What a start ends with where `path`'s disk is full.
#[must_use]
pub fn disk_full(path: &Path) -> String {
    format!(
        "{} could not be written because the disk is full: free some space and start Taji again",
        path.display()
    )
}

/// The refusal to open `root`'s store over `words`, SQLite's or DuckDB's: one
/// sentence naming the file and what to do where its disk is full, it will not
/// open, or it is the log and damaged.
fn failed(root: &Path, words: &dyn std::fmt::Display) -> Open {
    let words = words.to_string();
    let file = [super::pulls::FILE, catalog_db::FILE, FILE]
        .into_iter()
        .find(|file| words.contains(file));
    let path = file.map_or_else(|| root.to_path_buf(), |file| root.join(file));
    let says = |any: &[&str]| any.iter().any(|said| words.contains(said));
    Open::Failed(if is_full(&words) {
        disk_full(&path)
    } else if says(&[
        // SQLite's only words where the disk has no room for a file it must make.
        "unable to open database file",
        "disk I/O error",
        "readonly database",
        "Cannot open file",
        "Could not read from file",
        "Could not read file",
        "Could not write",
    ]) {
        format!(
            "{} could not be read or written: check that its disk is connected and has room and \
                 that you may write to it and its folder, then start Taji again",
            path.display()
        )
    } else if file == Some(super::pulls::FILE) && is_damage(&words) {
        format!(
            "{} is damaged, and it is the only record of the data you paid for: restore it \
                 from a backup, or rename it and any pulls.db-wal beside it to start a new one",
            path.display()
        )
    } else {
        format!("{}: {words}", root.display())
    })
}

/// A database's file and its logs, by their suffix. The file last: DuckDB
/// deletes a WAL it finds beside no file.
const WHOLE: [&str; 4] = [".wal", "-wal", "-shm", ""];

/// `root`'s `file` with each of `suffixes`, which `why` says are of no use,
/// renamed to the first of `<file>.bad`, `<file>.bad-2`, … not taken, once the
/// log it is refilled from opens.
fn set_aside(root: &Path, file: &str, suffixes: &[&str], why: &str) -> Result<(), Open> {
    Pulls::open(root, false).map_err(|e| failed(root, &e))?;
    let aside = (1..)
        .map(|n| match n {
            1 => format!("{file}.bad"),
            n => format!("{file}.bad-{n}"),
        })
        .find(|aside| {
            WHOLE
                .iter()
                .all(|end| !root.join(format!("{aside}{end}")).exists())
        })
        .expect("a free name");
    for end in suffixes {
        let to = root.join(format!("{aside}{end}"));
        match std::fs::rename(root.join(format!("{file}{end}")), to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(root, &e)),
            _ => {}
        }
    }
    log::warn!(
        "store: {} {why}: it is kept as {aside}, and what pulls.db holds of it is rebuilt",
        root.join(file).display()
    );
    Ok(())
}

/// The [`Held`] of `root`'s files, the open one where there is one, else
/// opened once the last open's threads are gone.
fn open_shared(root: &Path) -> Result<Arc<Held>, Open> {
    let failed = |e: &dyn std::fmt::Display| failed(root, e);
    let memory = in_memory(root);
    let key = if memory {
        root.to_path_buf()
    } else {
        taji_persist::private_dir(root).map_err(|e| failed(&e))?;
        dunce::canonicalize(root).map_err(|e| failed(&e))?
    };
    let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    while let Some((held, entry)) = files.get(&key) {
        if let Some(held) = held.upgrade() {
            return Ok(held);
        }
        if entry.strong_count() == 0 {
            break;
        }
        // Timed: an `Entry` drops without the lock, so its notify may come first.
        files = CLOSED
            .wait_timeout(files, Duration::from_millis(50))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    // First: its lock is what says no other Taji writes the log below.
    let conn = open(&key, memory)?;
    let pulls = Pulls::open(&key, memory).map_err(|e| failed(&e))?;
    let mut writing = catalog_db::connect(&key, memory).map_err(|e| failed(&e))?;
    (pulls.newest())
        .and_then(|newest| catalog_db::unapply_past(&writing, newest))
        .map_err(|e| failed(&e))?;
    let dumped = pulls
        .dumped()
        .map_err(|e| failed(&format!("{}: {e}", super::pulls::FILE)))?;
    dump::redo(&conn, &mut writing, &dumped).map_err(|e| failed(&e))?;
    let mut replaying = clone(&conn).map_err(|e| failed(&e))?;
    catalog_db::replay(&mut writing, &mut replaying, &pulls, &dumped).map_err(|e| failed(&e))?;
    let catalog = catalog_db::connect(&key, memory).map_err(|e| failed(&e))?;
    let entry = Arc::new(Entry::default());
    let (pool, mut threads) = Pool::start(&conn, WORKERS, &entry)?;
    let (ending, ended) = watch::channel(0);
    let started = clone(&conn)
        .map_err(|e| failed(&e))
        .and_then(|c| writer(c, writing, &key, entry.clone(), ending));
    let (writer, thread) = match started {
        Ok(started) => started,
        Err(e) => {
            pool.close();
            return Err(e);
        }
    };
    threads.push(thread);
    let held = Arc::new(Held {
        conn: Mutex::new(conn),
        pool,
        writer: Some(writer),
        writes: Mutex::default(),
        ended,
        threads,
        pulls: Arc::new(pulls),
        catalog: Arc::new(Catalog::new(catalog)),
        entry,
    });
    files.retain(|_, (_, entry)| entry.strong_count() > 0);
    if key == memory_root() {
        let _ = MEMORY.set(held.clone());
    }
    files.insert(key, (Arc::downgrade(&held), Arc::downgrade(&held.entry)));
    Ok(held)
}

/// Whether `root`'s files are open in this process.
#[cfg(test)]
pub(super) fn opened(root: &Path) -> bool {
    let key = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    (FILES.lock().unwrap_or_else(PoisonError::into_inner))
        .get(&key)
        .is_some_and(|(_, entry)| entry.strong_count() > 0)
}

fn open(root: &Path, memory: bool) -> Result<Connection, Open> {
    let failed = |e: &dyn std::fmt::Display| failed(root, e);
    let config = Config::default()
        .with("autoinstall_known_extensions", "false")
        .and_then(|c| c.with("autoload_known_extensions", "false"));
    // Every test's store is its own database: one thread each, not one per core
    // (and one async I/O thread, not DuckDB 2.0's four per core).
    #[cfg(any(test, feature = "test-support"))]
    let config = config.and_then(|c| c.threads(1)?.with("async_threads", "1"));
    let config = config.map_err(|e| failed(&e))?;
    let c = Connection::open_in_memory_with_flags(config).map_err(|e| failed(&e))?;
    // The row group size is an attach option only.
    let file = if memory {
        ":memory:".to_string()
    } else {
        root.join(FILE).display().to_string().replace('\'', "''")
    };
    if let Err(e) = c.execute_batch(&format!(
        "ATTACH '{file}' AS {CATALOG} (ROW_GROUP_SIZE {ROW_GROUP_SIZE}); USE {CATALOG}"
    )) {
        let words = e.to_string();
        // DuckDB's words for a file another process holds: POSIX's lock, Windows' sharing refusal.
        if words.contains("Could not set lock on file") || words.contains("File is already open in")
        {
            return Err(Open::Held(words));
        }
        if !memory && is_damage(&words) {
            drop(c);
            if words.contains("replaying WAL") {
                // The file is sound: its catalog names the rows the WAL loses.
                Pulls::open(root, false).map_err(|e| failed(&e))?;
                catalog_db::remove(root).map_err(|e| failed(&e))?;
                set_aside(root, FILE, &[".wal"], "has a damaged WAL")?;
            } else {
                set_aside(root, FILE, &WHOLE, "is damaged")?;
            }
            return open(root, memory);
        }
        return Err(failed(&words));
    }
    c.execute_batch("CREATE TABLE IF NOT EXISTS meta(schema BIGINT NOT NULL)")
        .map_err(|e| failed(&e))?;
    let held: Option<i64> = c
        .query_row("SELECT max(schema) FROM meta", [], |r| r.get(0))
        .map_err(|e| failed(&e))?;
    if let Some(held) = held.filter(|held| *held > SCHEMA) {
        return Err(Open::Failed(format!(
            "{} is store schema {held}, newer than this kernel's {SCHEMA}: run the Taji that wrote it, \
             or rename the file and what pulls.db holds is rebuilt",
            root.join(FILE).display()
        )));
    }
    if !memory && catalog_db::damaged(root) {
        set_aside(root, catalog_db::FILE, &WHOLE, "is damaged")?;
    }
    if held.is_some_and(|held| held < SCHEMA) {
        drop(c);
        set_aside(root, FILE, &WHOLE, "is of an older layout")?;
        return open(root, memory);
    }
    c.execute_batch(SCHEMA_SQL).map_err(|e| failed(&e))?;
    if held.is_none() {
        // A catalog beside new rows names rows that are gone. Before the stamp: a
        // crash between the two still reads as a new file on the next open.
        if !memory {
            catalog_db::remove(root).map_err(|e| failed(&e))?;
        }
        c.execute("INSERT INTO meta VALUES (?)", [SCHEMA])
            .map_err(|e| failed(&e))?;
    }
    Ok(c)
}

/// `sql`'s answer under `params`.
///
/// # Errors
/// DuckDB's words.
pub(super) fn query(
    c: &Connection,
    sql: &str,
    params: impl duckdb::Params,
) -> Result<Vec<RecordBatch>, String> {
    let mut statement = c.prepare(sql).map_err(|e| e.to_string())?;
    Ok(statement
        .query_arrow(params)
        .map_err(|e| e.to_string())?
        .collect())
}

/// `batch` appended to `table`, its columns the table's in order.
///
/// # Errors
/// DuckDB's words.
pub(in crate::hub) fn append(
    c: &Connection,
    table: &str,
    batch: RecordBatch,
) -> Result<(), String> {
    if batch.num_rows() == 0 {
        return Ok(());
    }
    let mut appender = c.appender(table).map_err(|e| e.to_string())?;
    appender
        .append_record_batch(batch)
        .map_err(|e| e.to_string())?;
    appender.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_store_root_is_the_users_alone_made_or_found() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |dir: &Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let made = tmp.path().join("share/taji/store");
        let _made = open_shared(&made).expect("opened");
        assert_eq!(mode(&made), 0o700);
        let found = tmp.path().join("found");
        std::fs::create_dir(&found).unwrap();
        std::fs::set_permissions(&found, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _found = open_shared(&found).expect("opened");
        assert_eq!(mode(&found), 0o700);
    }

    /// A full disk, in either database's words, and a file that will not open or
    /// read, SQLite's only words where the disk has no room to make one, each end
    /// a start in one sentence naming the file.
    #[test]
    fn a_file_the_disk_will_not_take_is_named_with_what_to_do() {
        let root = Path::new("/store");
        for (words, file) in [
            (
                "IO Error: Could not write file \"/store/taji.duckdb\": No space left on device",
                "taji.duckdb",
            ),
            ("/store/pulls.db: database or disk is full", "pulls.db"),
        ] {
            assert!(!is_damage(words), "{words}");
            assert_eq!(
                failed(root, &words),
                Open::Failed(format!(
                    "{} could not be written because the disk is full: free some space and \
                     start Taji again",
                    root.join(file).display()
                ))
            );
        }
        let tmp = tempfile::tempdir().expect("a temp dir");
        let log = tmp.path().join(super::super::pulls::FILE);
        std::fs::create_dir(&log).expect("a dir in the log's place");
        assert_eq!(
            open_shared(tmp.path()).err(),
            Some(Open::Failed(format!(
                "{} could not be read or written: check that its disk is connected and has room \
                 and that you may write to it and its folder, then start Taji again",
                log.display()
            )))
        );
    }

    /// Windows words both errors in the user's language, and DuckDB repeats its words.
    #[test]
    fn windows_words_are_matched_in_its_language() {
        let read = |why| {
            format!(
                "IO Error: Could not read file \"C:\\store\\taji.duckdb\" (error in \
                 ReadFile(location: 274432, nr_bytes: 262144)): {why}\r\n"
            )
        };
        let write = |why| {
            format!(
                "IO Error: Could not write file \"C:\\store\\taji.duckdb\" (error in \
                 WriteFile): {why}\r\n"
            )
        };
        let end = "Das Dateiende wurde erreicht.";
        let no_room = "Es steht nicht genug Speicherplatz auf dem Datenträger zur Verfügung.";
        assert!(damage(&read(end), Some(end)));
        assert!(full(&write(no_room), Some(no_room)));
        assert!(!damage(&write(no_room), Some(end)));
        assert!(!full(&read(end), Some(no_room)));
        assert!(!damage(&read("Zugriff verweigert"), Some("")));
        let bare = os_words(2);
        assert!(!bare.contains("os error"), "{bare}");
        let whole = std::io::Error::from_raw_os_error(2).to_string();
        assert_eq!(format!("{bare} (os error 2)"), whole);
        if cfg!(windows) {
            assert!(is_damage(&read(&os_words(38))));
            assert!(is_full(&write(&os_words(112))));
        }
    }

    /// What the databases themselves say of a file that is damaged is damage; of
    /// one that will not be read is not: the start ends in one sentence naming
    /// it, and no file moves.
    #[test]
    fn only_damage_is_damage() {
        type Spoil = fn(&Path);
        const WAL: &str = "taji.duckdb.wal";
        fn cut(path: PathBuf, to: u64) {
            let file = std::fs::File::options().write(true).open(path);
            file.and_then(|f| f.set_len(to)).expect("cut");
        }
        fn over(path: PathBuf, at: usize) {
            let mut bytes = std::fs::read(&path).expect("the file");
            bytes[at..].fill(0xA5);
            std::fs::write(path, bytes).expect("overwritten");
        }
        fn shut(path: PathBuf) {
            std::fs::remove_file(&path).expect("removed");
            std::fs::create_dir(path).expect("a dir in its place");
        }
        let ways: [(&str, bool, Spoil); 8] = [
            ("junk", true, |root| {
                std::fs::write(root.join(FILE), "not a database\n".repeat(1_000)).expect("junk");
            }),
            ("overwritten", true, |root| over(root.join(FILE), 12_288)),
            ("cut short", true, |root| cut(root.join(FILE), 20_000)),
            ("a WAL's head", true, |root| over(root.join(WAL), 16)),
            ("a WAL's entry", true, |root| over(root.join(WAL), 100)),
            ("another file's WAL", true, |root| {
                std::fs::remove_file(root.join(FILE)).expect("removed");
                let c = Connection::open(root.join(FILE)).expect("another file");
                c.execute_batch("CREATE TABLE meta(schema BIGINT); CHECKPOINT")
                    .expect("made");
                drop(c);
                std::fs::copy(root.join("kept.wal"), root.join(WAL)).expect("the WAL");
            }),
            ("not to be read", false, |root| shut(root.join(FILE))),
            ("a WAL not to be read", false, |root| shut(root.join(WAL))),
        ];
        // Windows' words for a read that starts past the end.
        assert!(is_damage(
            "IO Error: Could not read file \"C:\\store\\taji.duckdb\" (error in \
             ReadFile(location: 274432, nr_bytes: 262144)): Reached the end of the file.\r\n"
        ));
        for (how, damage, spoil) in ways {
            let tmp = tempfile::tempdir().expect("a temp dir");
            let root = dunce::canonicalize(tmp.path()).expect("a root");
            let live = open_shared(&root).expect("opened");
            let fill = "INSERT INTO products SELECT 1, 0, range, 'a row ' || range \
                        FROM range(200000)";
            // As a crash leaves it: a close would fold the WAL.
            (live.conn.lock().expect("the rows"))
                .execute_batch(&format!(
                    "{fill}; CHECKPOINT; {fill}; PRAGMA disable_checkpoint_on_shutdown"
                ))
                .expect("filled");
            drop(live);
            std::fs::copy(root.join(WAL), root.join("kept.wal")).expect("the WAL");
            spoil(&root);
            let words = Connection::open_in_memory()
                .and_then(|c| {
                    c.execute_batch(&format!("ATTACH '{}' AS x", root.join(FILE).display()))
                })
                .expect_err(how)
                .to_string();
            assert_eq!(is_damage(&words), damage, "{how}: {words}");
            if damage {
                continue;
            }
            assert_eq!(
                open_shared(&root).err(),
                Some(Open::Failed(format!(
                    "{} could not be read or written: check that its disk is connected and has \
                     room and that you may write to it and its folder, then start Taji again",
                    root.join(FILE).display()
                ))),
                "{how}"
            );
            assert!(!root.join(format!("{FILE}.bad")).exists(), "{how}");
        }
    }

    /// A writer that died ends the wait of a read on a write it never ran.
    #[tokio::test]
    async fn a_gone_writer_ends_the_wait() {
        let tmp = tempfile::tempdir().expect("a temp dir");
        let store = super::super::Store::new(tmp.path().join("store"));
        let window = store.window().expect("a window");
        let (began, begun) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        queue(
            &store.root,
            Touches::None,
            Applying::default(),
            move |_| {
                let _ = began.send(());
                let _ = held.recv();
                Ok(())
            },
            |_, ()| Ok(()),
            |_: Result<(), String>| panic!("the writer killed by a test"),
        )
        .expect("queued");
        begun.recv().expect("the writer held");
        write_touching(
            &store.root,
            Touches::Some(vec![7]),
            Applying::default(),
            |_| Ok(()),
            |_, ()| Ok(()),
            |_| {},
        )
        .expect("queued");
        let moved = window.untouched(&[7]).expect_err("moved");
        drop(release);
        let waited = tokio::time::timeout(Duration::from_secs(60), window.wait_out(&moved))
            .await
            .expect("the wait ended");
        assert_eq!(waited, Err("store writer: gone".to_string()));
    }
}
