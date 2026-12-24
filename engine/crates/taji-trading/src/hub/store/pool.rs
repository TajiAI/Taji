//! A root's read workers: threads each owning a clone of the root's
//! connection, taking jobs off three lane queues. The live worker serves
//! [`Lane::Live`] alone, the interactive workers Live first and then
//! [`Lane::Interactive`], the bulk workers [`Lane::Bulk`] alone: a `fetch`'s
//! scans never hold the threads a seat's or an exit's read needs. The lane is
//! the read's the calling task serves ([`READ`]).

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use duckdb::Connection;
use taji_brokerage::Lane;

use super::db::{Entry, Open};
use crate::hub::gate::READ;

type Job = Box<dyn FnOnce(&Connection) + Send>;

const LIVE: usize = 0;
const INTERACTIVE: usize = 1;
const BULK: usize = 2;

pub(super) struct Pool {
    queues: Mutex<Queues>,
    ready: Condvar,
}

#[derive(Default)]
struct Queues {
    lanes: [VecDeque<Job>; 3],
    /// Set by [`Pool::close`]: each worker ends once its lanes are empty.
    closed: bool,
}

thread_local! {
    static ON_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// The lane of the read this task serves: [`Lane::Interactive`] outside one.
pub(super) fn current() -> Lane {
    READ.try_with(|read| read.lane).unwrap_or(Lane::Interactive)
}

/// Whether this thread is a store worker or the writer.
pub(super) fn on_worker() -> bool {
    ON_WORKER.with(Cell::get)
}

/// This thread a store worker or the writer: a read it makes runs inline.
pub(super) fn mark_worker() {
    ON_WORKER.with(|on| on.set(true));
}

/// `rx`'s answer, the caller blocked until it lands. On a worker of a
/// multi-threaded runtime the wait gives the worker's other tasks away
/// first, so a store read never stalls them.
pub(super) fn wait<T>(rx: &mpsc::Receiver<T>) -> Result<T, mpsc::RecvError> {
    let threaded = tokio::runtime::Handle::try_current()
        .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread);
    if threaded {
        tokio::task::block_in_place(|| rx.recv())
    } else {
        rx.recv()
    }
}

/// `payload` of a panicked store job, worded.
pub(super) fn panicked(payload: &(dyn std::any::Any + Send)) -> String {
    let words = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    format!("store worker: {words}")
}

impl Pool {
    /// `sizes` workers for the live, interactive and bulk queues, each on its
    /// own clone of `conn`, holding `entry` until it is closed.
    ///
    /// # Errors
    /// A clone or a thread that will not start.
    pub(super) fn start(
        conn: &Connection,
        sizes: [usize; 3],
        entry: &Arc<Entry>,
    ) -> Result<(Arc<Self>, Vec<JoinHandle<()>>), Open> {
        let pool = Arc::new(Self {
            queues: Mutex::default(),
            ready: Condvar::new(),
        });
        let serves: [&'static [usize]; 3] = [&[LIVE], &[LIVE, INTERACTIVE], &[BULK]];
        let mut threads = Vec::new();
        for (kind, name) in ["live", "interactive", "bulk"].into_iter().enumerate() {
            for n in 0..sizes[kind] {
                let c = super::db::clone(conn).map_err(|e| Open::Failed(e.to_string()))?;
                let (pool, entry) = (pool.clone(), entry.clone());
                let thread = std::thread::Builder::new()
                    .name(format!("store-{name}-{n}"))
                    .spawn(move || {
                        pool.work(&c, serves[kind]);
                        drop(c);
                        drop(entry);
                    })
                    .map_err(|e| Open::Failed(e.to_string()))?;
                threads.push(thread);
            }
        }
        Ok((pool, threads))
    }

    /// No job queued from here on; each worker ends once its lanes are empty.
    pub(super) fn close(&self) {
        self.queues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
        self.ready.notify_all();
    }

    fn work(&self, c: &Connection, lanes: &[usize]) {
        mark_worker();
        loop {
            let job = {
                let mut queues = self.queues.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if let Some(job) = lanes.iter().find_map(|&k| queues.lanes[k].pop_front()) {
                        break job;
                    }
                    if queues.closed {
                        return;
                    }
                    queues = self
                        .ready
                        .wait(queues)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            job(c);
        }
    }

    /// `job`'s answer off a worker serving `lane`, the caller blocked until
    /// it lands. A dropped caller's job still runs.
    ///
    /// # Errors
    /// `store worker: <payload>` where the job panicked; `store worker: gone`
    /// where the pool is closed.
    pub(super) fn run<T: Send + 'static>(
        &self,
        lane: Lane,
        job: impl FnOnce(&Connection) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let queued = Instant::now();
        let job: Job = Box::new(move |c| {
            let wait = queued.elapsed();
            let started = Instant::now();
            let out = catch_unwind(AssertUnwindSafe(|| job(c))).map_err(|p| panicked(&*p));
            log::debug!(
                target: "taji::store::lane",
                "{lane:?} wait_us={} run_us={}",
                wait.as_micros(),
                started.elapsed().as_micros()
            );
            let _ = tx.send(out);
        });
        let k = match lane {
            Lane::Live => LIVE,
            Lane::Interactive | Lane::Run => INTERACTIVE,
            Lane::Bulk => BULK,
        };
        {
            let mut queues = self.queues.lock().unwrap_or_else(PoisonError::into_inner);
            if queues.closed {
                return Err("store worker: gone".into());
            }
            queues.lanes[k].push_back(job);
        }
        self.ready.notify_all();
        wait(&rx).map_err(|_| "store worker: gone".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use super::*;

    use crate::hub::fake::HANG as GUARD;

    /// A pool that closes and joins its workers on drop, as a root's does.
    struct Started {
        pool: Arc<Pool>,
        threads: Vec<JoinHandle<()>>,
    }

    impl std::ops::Deref for Started {
        type Target = Arc<Pool>;
        fn deref(&self) -> &Arc<Pool> {
            &self.pool
        }
    }

    impl Drop for Started {
        fn drop(&mut self) {
            self.pool.close();
            for thread in self.threads.drain(..) {
                thread.join().unwrap();
            }
        }
    }

    fn pool() -> Started {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(&format!(
            "ATTACH ':memory:' AS {}",
            super::super::db::CATALOG
        ))
        .unwrap();
        let (pool, threads) = Pool::start(&c, [1, 1, 1], &Arc::default()).unwrap();
        Started { pool, threads }
    }

    fn thread_name() -> String {
        std::thread::current()
            .name()
            .unwrap_or_default()
            .to_string()
    }

    /// `job` run on `lane` from a thread of its own; its answer on the receiver.
    fn submit<T: Send + 'static>(
        pool: &Arc<Pool>,
        lane: Lane,
        job: impl FnOnce(&Connection) -> T + Send + 'static,
    ) -> Receiver<Result<T, String>> {
        let (tx, rx) = channel();
        let pool = pool.clone();
        std::thread::spawn(move || tx.send(pool.run(lane, job)));
        rx
    }

    /// A job on `lane` that reports its worker's name, then parks until released.
    fn park(
        pool: &Arc<Pool>,
        lane: Lane,
    ) -> (Receiver<String>, Sender<()>, Receiver<Result<(), String>>) {
        let (named, name) = channel();
        let (release, parked) = channel::<()>();
        let done = submit(pool, lane, move |_| {
            named.send(thread_name()).unwrap();
            parked.recv().unwrap();
        });
        (name, release, done)
    }

    /// A bulk job holding the bulk worker queues the next bulk one and lets live
    /// and interactive ones pass; an interactive one leaves the live worker free.
    #[test]
    fn a_held_bulk_or_interactive_worker_leaves_the_live_one_free() {
        let pool = pool();
        let (name, release, first) = park(&pool, Lane::Bulk);
        name.recv_timeout(GUARD).expect("the bulk worker parked");
        let second = submit(&pool, Lane::Bulk, |_| ());
        let live = submit(&pool, Lane::Live, |_| ());
        let interactive = submit(&pool, Lane::Interactive, |_| ());
        live.recv_timeout(GUARD).unwrap().unwrap();
        interactive.recv_timeout(GUARD).unwrap().unwrap();
        assert!(second.try_recv().is_err(), "the second bulk job queues");
        release.send(()).unwrap();
        first.recv_timeout(GUARD).unwrap().unwrap();
        second.recv_timeout(GUARD).unwrap().unwrap();

        let pool = self::pool();
        let (name, release, _done) = park(&pool, Lane::Interactive);
        assert_eq!(name.recv_timeout(GUARD).unwrap(), "store-interactive-0");
        let live = submit(&pool, Lane::Live, |_| thread_name());
        assert_eq!(live.recv_timeout(GUARD).unwrap().unwrap(), "store-live-0");
        release.send(()).unwrap();
    }

    #[test]
    fn live_before_interactive() {
        let pool = pool();
        let parked = [park(&pool, Lane::Live), park(&pool, Lane::Live)];
        let names = parked
            .each_ref()
            .map(|(name, _, _)| name.recv_timeout(GUARD).unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let logged = |word: &'static str| {
            let log = log.clone();
            move |_: &Connection| log.lock().unwrap().push(word)
        };
        let x = submit(&pool, Lane::Interactive, logged("X"));
        // X queues first, so only the lane order puts Y ahead of it.
        queued(&pool, INTERACTIVE);
        let y = submit(&pool, Lane::Live, logged("Y"));
        queued(&pool, LIVE);
        let interactive = names
            .iter()
            .position(|n| n == "store-interactive-0")
            .expect("the interactive worker parked");
        parked[interactive].1.send(()).unwrap();
        x.recv_timeout(GUARD).unwrap().unwrap();
        y.recv_timeout(GUARD).unwrap().unwrap();
        assert_eq!(*log.lock().unwrap(), ["Y", "X"]);
        parked[1 - interactive].1.send(()).unwrap();
    }

    /// Returns once a job waits on lane `k`: its workers are all parked.
    fn queued(pool: &Pool, k: usize) {
        taji_types::testing::until(&format!("a job queued on lane {k}"), || {
            !pool.queues.lock().unwrap().lanes[k].is_empty()
        });
    }

    /// `f` run serving a read on `lane`.
    fn on<T>(lane: Lane, f: impl FnOnce() -> T) -> T {
        let read = crate::hub::gate::Read {
            lane,
            wanted: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        READ.sync_scope(read, f)
    }

    #[test]
    fn nested_read_inline() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        // Held open: a root reached by path alone closes after each call.
        let _store = super::super::Store::new(root.clone());
        let pool = super::super::db::pool(&root).unwrap();
        let (name, release, _done) = park(&pool, Lane::Interactive);
        name.recv_timeout(GUARD).unwrap();
        let (tx, rx) = channel();
        let reading = std::thread::spawn(move || {
            let inner = root.clone();
            let out = on(Lane::Live, || {
                super::super::db::read(&root, move |_| {
                    super::super::db::read(&inner, |c| {
                        c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0))
                            .map_err(|e| e.to_string())
                    })
                })
            });
            tx.send(out).unwrap();
        });
        assert_eq!(rx.recv_timeout(GUARD).expect("no deadlock"), Ok(1));
        release.send(()).unwrap();
        reading.join().unwrap();
    }

    #[test]
    fn panic_survives() {
        let pool = pool();
        let failed = pool.run(Lane::Bulk, |_| -> () { panic!("boom") });
        assert_eq!(failed, Err("store worker: boom".to_string()));
        let next = submit(&pool, Lane::Bulk, |_| 7);
        assert_eq!(next.recv_timeout(GUARD).unwrap(), Ok(7));
    }

    #[test]
    fn run_is_inline() {
        let root = super::super::db::memory_root();
        let named = || super::super::db::read(&root, |_| Ok(thread_name())).unwrap();
        on(Lane::Live, || {
            on(Lane::Run, || {
                assert_eq!(named(), thread_name());
                on(Lane::Bulk, || {
                    assert!(named().starts_with("store-bulk"), "{}", named());
                });
                assert_eq!(current(), Lane::Run);
            });
            assert_eq!(current(), Lane::Live);
        });
    }

    /// A hub read's lane reaches the vendor gate and the store pool: a live
    /// `get` answers while the interactive and bulk workers are held.
    #[test]
    fn lane_reaches_gate_and_pool() {
        use crate::hub::tests::{D0, DAY, Slow, alpaca, daily_get, slow_hub, store};
        let (_tmp, store) = store();
        let pool = super::super::db::pool(&store.root).unwrap();
        let held = [park(&pool, Lane::Interactive), park(&pool, Lane::Bulk)];
        for (name, _, _) in &held {
            name.recv_timeout(GUARD).expect("a worker parked");
        }
        let vendor = Arc::new(Slow::new(Duration::ZERO));
        let (tx, rx) = channel();
        let seen = vendor.clone();
        let hub = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let got = runtime.block_on(async {
                let hub = slow_hub(&store, seen);
                let live = taji_brokerage::Policy {
                    lane: Lane::Live,
                    ..alpaca()
                };
                hub.got(&daily_get(D0, D0 + 10 * DAY), &live).await.is_ok()
            });
            tx.send(got).unwrap();
        });
        assert_eq!(rx.recv_timeout(GUARD), Ok(true), "the live get answered");
        assert_eq!(vendor.lanes(), [Some(Lane::Live)]);
        for (_, release, _) in held {
            release.send(()).unwrap();
        }
        // The store drops on that thread, closing DuckDB: an exit before it ends crashes.
        hub.join().unwrap();
    }
}
