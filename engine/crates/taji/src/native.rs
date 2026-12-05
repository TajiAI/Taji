//! The compiled-in tier's door: what a plugin built into this kernel reaches
//! of it, through [`taji_plugin::Build::native`] downcast to [`Native`]. No
//! stability promise (`docs/architecture/plugins.md` § What separates the two
//! tiers?): a kernel change that breaks a caller is fixed in the same commit.
//!
//! The seats: the kernel's trading root asks one [`SeatSource`] for the gate
//! rows of its next build, asks it to park before it drops a root, and tells
//! it what the seats see ([`Seated`]) whenever that moves.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use taji_trading::{ModelEvent, SeatGate, TradingModel, TradingRoot};
use taji_types::DeskId;

use crate::data::{UserEvent, Wake};
use crate::entitlements::link::Bound;
pub use crate::wire::events::PluginEvent;

/// Where a node's own change frames go: the app's `/ws/live` broadcast.
pub type Sink = Arc<dyn Fn(ModelEvent) + Send + Sync>;

/// The longest a seat may take to park: one turn, the most a turn may take.
pub const PARK_DEADLINE: Duration = Duration::from_secs(30);

/// A Desk the kernel made, restored at boot or deleted, by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeskEvent {
    Made(String),
    Restored(String),
    Deleted(String),
}

/// What runs on the trading root as a source of its own orders.
pub trait SeatSource: Send + Sync {
    /// Each running seat's gate row, read at every root build.
    fn gates(&self) -> Vec<SeatGate>;
    /// Hold every seat before a reboot or a credential change drops the root
    /// they trade through; each [`Parked`] is waited on off the loop.
    fn park(&self) -> Vec<Parked>;
    /// What the seats see now; `None`: no root, stop every seat.
    fn seat(&self, seated: Option<&Seated>);
}

/// What the seats see, told whenever it moves: after each landing, and as a
/// flight or a probe moves the rows between landings.
pub struct Seated {
    /// The root a landing seated, or the one still seated; `None` through a
    /// flight or after a landing that brought none up, the seats as parked or
    /// stopped.
    pub root: Option<Arc<TradingRoot>>,
    /// One per bound account, in row order.
    pub models: Vec<TradingModel>,
    /// The rows the root brought up, and through a flight each row it keeps
    /// bound, each with the classes it trades.
    pub bound: Bound,
    /// Every other row, with why.
    pub unbound: BTreeMap<String, String>,
    /// A flight's landing, once per boot, root or none: where the seats it
    /// seats send their nodes' frames. `None` between landings: the rows
    /// moved, the seats as they are.
    pub sink: Option<Sink>,
}

/// One seat asked to park: its ack, and the stop a hung one is sent.
pub struct Parked {
    name: String,
    acked: mpsc::Receiver<()>,
    stop: Box<dyn FnOnce() + Send>,
}

impl Parked {
    #[must_use]
    pub fn new(
        name: String,
        acked: mpsc::Receiver<()>,
        stop: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self {
            name,
            acked,
            stop: Box::new(stop),
        }
    }

    /// Whether the seat let go of its root within `deadline`, parked or, if
    /// stopped, exited; one still mid-turn past it is stopped, which it takes
    /// once its turn ends. A seat already gone holds nothing.
    pub fn wait(self, deadline: Duration) -> bool {
        match self.acked.recv_timeout(deadline) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                log::warn!("seats: {}'s thread did not park: it is gone", self.name);
                true
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                log::warn!(
                    "seats: {}'s thread held its root past {} ms: stopped",
                    self.name,
                    deadline.as_millis()
                );
                (self.stop)();
                false
            }
        }
    }
}

type DeskHook = Box<dyn Fn(&DeskEvent) + Send + Sync>;

/// Every Desk directory this run holds.
#[derive(Default)]
struct DeskIndex {
    /// Each Desk's directory, made at its first persist pass or at once by a
    /// new Desk. A rename never moves it.
    dirs: HashMap<DeskId, PathBuf>,
    /// Each Desk read off the desks directory at boot that is not a Desk of
    /// this run (it would not restore, or the boot is a snapshot's,
    /// `boot::unseated_desks`): its seats' capital still counts.
    unrestored: Vec<(DeskId, PathBuf)>,
}
/// A plugin's `busy` read, and which of its frames move it.
type Busy = (
    Box<dyn Fn() -> Vec<String> + Send + Sync>,
    Box<dyn Fn(&str) -> bool + Send + Sync>,
);

/// A plugin's capital allocated per account handle over the Desks it is
/// handed, and which of its frames move it.
type Allocated = (AllocatedRead, Box<dyn Fn(&str) -> bool + Send + Sync>);

type EventSink = Box<dyn Fn(PluginEvent) + Send + Sync>;

type AllocatedRead = Box<dyn Fn(&[(DeskId, PathBuf)]) -> HashMap<String, u64> + Send + Sync>;

/// What a plugin scores of a Desk's directory in `desks?q=`: texts, each
/// scored on its own, and a key with the words the Desk's row then carries.
type Search = Box<dyn Fn(&Path) -> (Vec<String>, Option<(&'static str, String)>) + Send + Sync>;

/// The kernel as a compiled-in plugin reaches it. One, shared by every
/// plugin's [`taji_plugin::Build`].
pub struct Native {
    wake: Wake,
    desks: Option<PathBuf>,
    plane: Mutex<Option<Arc<crate::trading::Plane>>>,
    seats: Mutex<Option<Arc<dyn SeatSource>>>,
    index: Mutex<DeskIndex>,
    on_desk: Mutex<Vec<DeskHook>>,
    busy: Mutex<Vec<Busy>>,
    allocated: OnceLock<Allocated>,
    search: Mutex<Vec<Search>>,
    on_account: OnceLock<Box<dyn Fn() -> Vec<String> + Send + Sync>>,
    events: OnceLock<EventSink>,
}

impl Native {
    #[must_use]
    pub fn new(wake: Wake, desks: Option<PathBuf>) -> Self {
        Self {
            wake,
            desks,
            plane: Mutex::default(),
            seats: Mutex::default(),
            index: Mutex::default(),
            on_desk: Mutex::default(),
            busy: Mutex::default(),
            allocated: OnceLock::new(),
            search: Mutex::default(),
            on_account: OnceLock::new(),
            events: OnceLock::new(),
        }
    }

    /// The history plane every read goes through: the seated root's hub, else
    /// the dataset cache. From a verb, a worker or a seat, never from `build`:
    /// the trading root boots after every plugin is built.
    ///
    /// # Panics
    /// Before the trading root's first boot.
    #[must_use]
    pub fn hub(&self) -> Arc<dyn taji_trading::hub::HistoryPlane> {
        lock(&self.plane)
            .clone()
            .expect("the trading root boots before any verb runs")
    }

    /// The kernel's Desks root, `None` on a stateless or snapshot boot; its
    /// files through `crate::desks_dir`'s pub fns.
    #[must_use]
    pub fn desks(&self) -> Option<PathBuf> {
        self.desks.clone()
    }

    /// `desk`'s directory, once it has one this run.
    #[must_use]
    pub fn desk_dir(&self, desk: DeskId) -> Option<PathBuf> {
        lock(&self.index).dirs.get(&desk).cloned()
    }

    /// Every Desk directory this run holds, the ones that would not restore
    /// and a snapshot's included: a seat on one still runs
    /// or did, so its capital still counts.
    #[must_use]
    pub fn desk_dirs(&self) -> Vec<(DeskId, PathBuf)> {
        let index = lock(&self.index);
        index
            .dirs
            .iter()
            .map(|(id, path)| (*id, path.clone()))
            .chain(index.unrestored.iter().cloned())
            .collect()
    }

    /// The source of the trading root's seats, one per kernel; in `build`.
    ///
    /// # Panics
    /// On a second source: two would answer one root's park for each other.
    pub fn seats(&self, source: Arc<dyn SeatSource>) {
        let mut seats = lock(&self.seats);
        assert!(seats.is_none(), "a second seat source");
        *seats = Some(source);
    }

    /// The seats changed, so the root boots again over them
    /// (`Trigger::Seats`), on the kernel loop. A held verb that changes the
    /// seats calls this before it returns; a later call is outside the held
    /// order.
    pub fn reseat(&self) {
        let _ = self.wake.send_event(UserEvent::Reseat);
    }

    /// `f` hears each Desk the kernel makes, restores and deletes; in `build`.
    pub fn on_desk(&self, f: Box<dyn Fn(&DeskEvent) + Send + Sync>) {
        lock(&self.on_desk).push(f);
    }

    /// `read` names what Quit would stop, read into the root's `busy`, which
    /// is framed after any frame on a path `moved_by` takes; in `build`.
    pub fn busy(
        &self,
        read: Box<dyn Fn() -> Vec<String> + Send + Sync>,
        moved_by: Box<dyn Fn(&str) -> bool + Send + Sync>,
    ) {
        lock(&self.busy).push((read, moved_by));
    }

    /// `read` sums, per account handle, the capital allocated against it over
    /// the Desks it is handed ([`Self::desk_dirs`]): each `link` row's
    /// `allocated_usd`, which a frame on a path `moved_by` takes moves;
    /// in `build`.
    ///
    /// # Panics
    /// On a second source: `link` sums one.
    pub fn allocated(
        &self,
        read: AllocatedRead,
        moved_by: Box<dyn Fn(&str) -> bool + Send + Sync>,
    ) {
        assert!(
            self.allocated.set((read, moved_by)).is_ok(),
            "a second allocation source"
        );
    }

    /// `f` scores a Desk's directory beside its own words in `desks?q=`; in
    /// `build`.
    pub fn search(&self, f: Search) {
        lock(&self.search).push(f);
    }

    /// `f` names the nodes an account's move moved, which the loop frames
    /// after it frames the account; in `build`.
    ///
    /// # Panics
    /// On a second.
    pub fn on_account(&self, f: Box<dyn Fn() -> Vec<String> + Send + Sync>) {
        assert!(self.on_account.set(f).is_ok(), "a second account hook");
    }

    /// A row in the events log, which the kernel makes beside this door,
    /// before any plugin is built.
    pub fn event(&self, event: PluginEvent) {
        if let Some(sink) = self.events.get() {
            sink(event);
        }
    }

    /// Where [`Self::event`] appends; the kernel sets it as it makes the door.
    pub(crate) fn events_sink(&self, sink: EventSink) {
        assert!(self.events.set(sink).is_ok(), "a second events sink");
    }

    /// What [`Self::on_account`]'s hook names, none without one.
    pub(crate) fn account_moved(&self) -> Vec<String> {
        self.on_account.get().map(|f| f()).unwrap_or_default()
    }

    /// The plane [`Self::hub`] answers with from now on.
    pub(crate) fn seat_plane(&self, plane: Arc<crate::trading::Plane>) {
        *lock(&self.plane) = Some(plane);
    }

    pub(crate) fn seat_source(&self) -> Option<Arc<dyn SeatSource>> {
        lock(&self.seats).clone()
    }

    /// `desk` made its directory at `path`; the hooks hear it after the index
    /// holds it.
    pub(crate) fn desk_made(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).dirs.insert(desk, path);
        self.desk_event(&DeskEvent::Made(desk.to_string()));
    }

    /// `desk` restored at boot from `path`.
    pub fn desk_restored(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).dirs.insert(desk, path);
        self.desk_event(&DeskEvent::Restored(desk.to_string()));
    }

    /// `path` is a Desk's directory this run does not seat.
    pub(crate) fn desk_unrestored(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).unrestored.push((desk, path));
    }

    /// `desk` was deleted: its directory, where it had one this run.
    pub(crate) fn desk_deleted(&self, desk: DeskId) -> Option<PathBuf> {
        let path = lock(&self.index).dirs.remove(&desk);
        self.desk_event(&DeskEvent::Deleted(desk.to_string()));
        path
    }

    fn desk_event(&self, event: &DeskEvent) {
        for f in lock(&self.on_desk).iter() {
            f(event);
        }
    }

    /// The root's `busy`: every name each plugin's read gives, in order.
    pub(crate) fn busy_names(&self) -> Vec<String> {
        lock(&self.busy)
            .iter()
            .flat_map(|(read, _)| read())
            .collect()
    }

    /// What each account handle has allocated against it; none without a
    /// source.
    pub(crate) fn allocations(&self) -> HashMap<String, u64> {
        self.allocated
            .get()
            .map_or_else(HashMap::new, |(read, _)| read(&self.desk_dirs()))
    }

    /// Whether a frame on `path` moves [`Self::allocations`].
    pub(crate) fn moves_allocated(&self, path: &str) -> bool {
        self.allocated
            .get()
            .is_some_and(|(_, moved_by)| moved_by(path))
    }

    /// What every plugin's search gives for the Desk at `dir`, in order.
    pub(crate) fn searched(&self, dir: &Path) -> (Vec<String>, Vec<(&'static str, String)>) {
        let mut found = (Vec::new(), Vec::new());
        for f in lock(&self.search).iter() {
            let (texts, keyed) = f(dir);
            found.0.extend(texts);
            found.1.extend(keyed);
        }
        found
    }

    /// Whether a frame on `path` moves what some plugin names busy.
    pub(crate) fn moves_busy(&self, path: &str) -> bool {
        lock(&self.busy).iter().any(|(_, moved_by)| moved_by(path))
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    enum Cmd {
        Park(mpsc::Sender<()>),
        Stop,
    }

    struct Stub {
        name: String,
        tx: mpsc::Sender<Cmd>,
        stopped: Arc<AtomicBool>,
        /// Set as a park is asked, cleared once that turn ends.
        turning: Arc<AtomicBool>,
    }

    /// A stand-in [`SeatSource`]: seats that each hold a
    /// root as a seat's thread does and spend a turn on each park, and
    /// every [`Seated`] they were told.
    #[derive(Default)]
    pub(crate) struct StubSeats {
        seats: Mutex<Vec<Stub>>,
        bound: Mutex<Bound>,
    }

    impl StubSeats {
        /// A seat that holds `root` and, on each park, spends its turn until
        /// `turn` opens (a send, or every sender gone) before it lets go and
        /// acks; its flag is set once the thread has ended.
        pub(crate) fn hold(
            &self,
            name: &str,
            root: Arc<TradingRoot>,
            turn: mpsc::Receiver<()>,
        ) -> Arc<AtomicBool> {
            let (tx, rx) = mpsc::channel();
            let ended = Arc::new(AtomicBool::new(false));
            let done = ended.clone();
            let turning = Arc::new(AtomicBool::new(false));
            let turned = turning.clone();
            std::thread::spawn(move || {
                let mut root = Some(root);
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        Cmd::Park(ack) => {
                            // A hang guard: a test opens every turn it holds.
                            let _ = turn.recv_timeout(Duration::from_secs(60));
                            turned.store(false, Ordering::SeqCst);
                            root = None;
                            let _ = ack.send(());
                        }
                        Cmd::Stop => break,
                    }
                }
                drop(root);
                done.store(true, Ordering::SeqCst);
            });
            lock(&self.seats).push(Stub {
                name: name.to_string(),
                tx,
                stopped: Arc::default(),
                turning,
            });
            ended
        }

        /// Whether `name`'s seat is mid-turn: a park asked and its turn not ended.
        pub(crate) fn turning(&self, name: &str) -> bool {
            lock(&self.seats)
                .iter()
                .any(|seat| seat.name == name && seat.turning.load(Ordering::SeqCst))
        }

        /// Every seat still held.
        pub(crate) fn names(&self) -> Vec<String> {
            lock(&self.seats).iter().map(|s| s.name.clone()).collect()
        }

        /// The rows bound as last told, empty before any.
        pub(crate) fn bound(&self) -> Bound {
            lock(&self.bound).clone()
        }
    }

    impl SeatSource for StubSeats {
        fn gates(&self) -> Vec<SeatGate> {
            Vec::new()
        }

        fn park(&self) -> Vec<Parked> {
            lock(&self.seats)
                .iter()
                .map(|seat| {
                    let (ack, acked) = mpsc::channel();
                    seat.turning.store(true, Ordering::SeqCst);
                    let _ = seat.tx.send(Cmd::Park(ack));
                    let (tx, stopped) = (seat.tx.clone(), seat.stopped.clone());
                    Parked::new(seat.name.clone(), acked, move || {
                        stopped.store(true, Ordering::SeqCst);
                        let _ = tx.send(Cmd::Stop);
                    })
                })
                .collect()
        }

        fn seat(&self, seated: Option<&Seated>) {
            if let Some(seated) = seated {
                lock(&self.bound).clone_from(&seated.bound);
            }
            let mut seats = lock(&self.seats);
            match seated {
                Some(Seated { sink: None, .. }) => {}
                // A landing keeps only the seats its gates name, and a stub's
                // name none.
                _ => {
                    for seat in seats.drain(..) {
                        let _ = seat.tx.send(Cmd::Stop);
                    }
                }
            }
        }
    }

    #[test]
    fn a_park_acks_once_the_turn_ends_and_a_late_one_is_stopped() {
        let stub = StubSeats::default();
        let (tx, rx) = mpsc::channel();
        drop(tx);
        assert!(Parked::new("gone".into(), rx, || {}).wait(Duration::from_millis(1)));
        let (_tx, rx) = mpsc::channel::<()>();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let late = Parked::new("late".into(), rx, move || {
            flag.store(true, Ordering::SeqCst)
        });
        assert!(!late.wait(Duration::from_millis(1)));
        assert!(stopped.load(Ordering::SeqCst));
        assert!(stub.park().is_empty());
    }

    #[test]
    fn the_door_holds_one_source_and_hears_every_hook() {
        let (wake, lanes) = crate::data::wake_lanes();
        let native = Native::new(wake, None);
        assert!(native.seat_source().is_none());
        native.seats(Arc::new(StubSeats::default()));
        assert!(native.seat_source().is_some());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        native.on_desk(Box::new(move |e| lock(&into).push(e.clone())));
        native.desk_event(&DeskEvent::Made("d".into()));
        assert_eq!(*lock(&heard), vec![DeskEvent::Made("d".into())]);
        native.busy(
            Box::new(|| vec!["breakout on Paper".into()]),
            Box::new(|path| path == "breakout"),
        );
        native.busy(Box::new(Vec::new), Box::new(|_| false));
        assert_eq!(native.busy_names(), vec!["breakout on Paper".to_string()]);
        assert!(native.moves_busy("breakout") && !native.moves_busy("link"));
        native.reseat();
        assert!(matches!(lanes.events.try_recv(), Ok(UserEvent::Reseat)));
        assert!(native.desks().is_none());
    }

    #[test]
    #[should_panic(expected = "a second seat source")]
    fn a_second_seat_source_is_a_boot_error() {
        let (wake, _) = crate::data::wake_lanes();
        let native = Native::new(wake, None);
        native.seats(Arc::new(StubSeats::default()));
        native.seats(Arc::new(StubSeats::default()));
    }
}
