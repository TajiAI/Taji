//! The armed children (decision 11). A row in force whose runner is `child`
//! runs its [`ArmedRun`], built from the row's snapshot, digests and state
//! directory under the sandbox gate the kernel keeps, and wired to its lane
//! ([`Lanes::child`]). It is started once a root is seated, never at a call,
//! and keeps running through a park. Each start hashes the snapshot again;
//! an exit restarts it after the delay its slot owes while it is wanted, and
//! its fifth exit in ten minutes turns it off ([`Off::Exits`]), which holds
//! the row `crashed`. A snapshot not as armed holds it `ProgramChanged`, and
//! a sandbox that will not start it `Sandbox`; neither starts anything. A row
//! that leaves force has its child stopped and its lane let go; one back in
//! force (a `resume`) is made anew and started again. Starts and stops run
//! as tasks, each run's after its last, and nothing on the kernel's loop
//! waits on one.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use taji_host::child::{ArmedRun, ArmedStart, Laid, Off, armed};
use taji_host::{Ceiling, Spec};
use tokio::runtime::Handle;

use super::lane::Lanes;
use super::registry::{self, Key, Row};

/// The sandbox gate an armed child starts under, asked as its run is built.
pub type Gate = Arc<dyn Fn() -> taji_host::Gate + Send + Sync>;

/// Wakes the kernel's loop once a child's lane has turned off.
pub type Told = Arc<dyn Fn() + Send + Sync>;

/// A plugin's health, by its id, told what one of its armed children did
/// ([`taji_host::Told::Program`], named `strategy:<desk>/<name>`).
pub type Health = Arc<dyn Fn(&str, taji_host::Told) + Send + Sync>;

/// Each row's armed child, by seat.
#[derive(Default)]
pub struct Children {
    /// `None` starts no child: a recording's, or a test's that runs none;
    /// else the gate, and where their starts and stops run.
    under: Option<(Gate, Handle)>,
    runs: BTreeMap<String, Run>,
    /// Each turn off told and not yet read: its seat, its row's MAC.
    offs: Offs,
    /// Where each run tells its plugin's health, from its next build on.
    health: Option<Health>,
}

impl Children {
    /// Started under `gate` from now on, from tasks on `tokio`.
    pub fn under(&mut self, gate: Gate, tokio: Handle) {
        self.under = Some((gate, tokio));
    }

    /// Each run built from now on told into its plugin's `health`.
    pub fn heard_by(&mut self, health: Health) {
        self.health = Some(health);
    }

    /// Each row's child as `rows` say, `(key, row, in force)` for each row
    /// run by a child that is not disarmed: one in force started where a
    /// root is `seated` or it runs already, one out of force stopped, and
    /// one no longer listed, or armed again, stopped and let go. A start
    /// waits on `after`, the rows' put on the root. Each turn off, a run that
    /// could not be built's included, is told by `told`.
    pub fn sync(
        &mut self,
        state_dir: &Path,
        rows: Vec<(Key, Row, bool)>,
        lanes: &Lanes,
        seated: bool,
        after: Option<&Step>,
        told: Option<&Told>,
    ) {
        let Some((gate, tokio)) = self.under.clone() else {
            return;
        };
        let listed: BTreeMap<String, &str> = (rows.iter())
            .map(|(key, row, _)| (key.seat(), row.mac.as_str()))
            .collect();
        let gone: Vec<String> = (self.runs.iter())
            .filter(|(seat, run)| listed.get(*seat) != Some(&run.mac.as_str()))
            .map(|(seat, _)| seat.clone())
            .collect();
        for seat in gone {
            if let Some(mut run) = self.runs.remove(&seat) {
                run.off(lanes, &tokio);
            }
        }
        for (key, row, in_force) in rows {
            let seat = key.seat();
            if !in_force {
                if let Some(run) = self.runs.get_mut(&seat) {
                    run.off(lanes, &tokio);
                }
                continue;
            }
            if !(seated || self.runs.get(&seat).is_some_and(|run| run.on)) {
                continue;
            }
            let (offs, health) = (self.offs.clone(), self.health.clone());
            let told = told.cloned();
            let run = (self.runs.entry(seat)).or_insert_with(|| Run {
                mac: row.mac.clone(),
                built: Arc::new(OnceLock::new()),
                wanted: Arc::new(AtomicBool::new(false)),
                on: false,
                last: None,
                make: Arc::new(Make {
                    state_dir: state_dir.to_path_buf(),
                    key,
                    row,
                    gate: gate.clone(),
                    offs,
                    told,
                    health,
                }),
            });
            run.start(lanes, &tokio, after.cloned());
        }
    }

    /// Each turn off told since the last read: its seat, its row's MAC and why.
    pub fn offs(&self) -> Vec<(String, String, Off)> {
        std::mem::take(&mut *self.offs.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Every child stopped and its lane let go: what is done once each has ended.
    pub fn stop(&mut self, lanes: &Lanes) -> impl Future<Output = ()> + use<> {
        let Some((_, tokio)) = self.under.clone() else {
            return futures_util::future::join_all(Vec::new()).map(drop);
        };
        let stopped: Vec<_> = (self.runs.values_mut())
            .filter_map(|run| {
                run.off(lanes, &tokio);
                run.last.clone()
            })
            .collect();
        futures_util::future::join_all(stopped).map(drop)
    }
}

/// What a row's run is built from, at its first start.
struct Make {
    state_dir: PathBuf,
    key: Key,
    row: Row,
    gate: Gate,
    offs: Offs,
    told: Option<Told>,
    health: Option<Health>,
}

type Offs = Arc<Mutex<Vec<(String, String, Off)>>>;

impl Make {
    /// Its row's program in its plugin's health: `strategy:<desk>/<name>`.
    fn named(&self) -> String {
        format!("strategy:{}/{}", self.row.desk, self.row.name)
    }

    /// `told` of this row's child into its plugin's health.
    fn tell(&self, told: taji_host::Told) {
        if let Some(health) = &self.health {
            health(&self.row.plugin, program(&self.named(), told));
        }
    }

    /// `off` of a run never built told for this row, and to its health as a start that failed.
    fn off(&self, off: Off) {
        let (Off::Exits(why) | Off::Changed(why) | Off::Unstarted(why)) = &off;
        self.tell(taji_host::Told::Unstarted {
            why: format!("not started: {why}"),
            unlaid: None,
        });
        told(
            &self.offs,
            self.told.as_ref(),
            self.key.seat(),
            self.row.mac.clone(),
            off,
        );
    }

    /// The row's run, its turns off told and its restarts while `wanted`;
    /// else the turn off that holds its row, told. The gate is asked here,
    /// off the kernel's loop: its first answer runs the sandbox's canary.
    fn built(&self, wanted: &Arc<AtomicBool>) -> Option<ArmedRun> {
        let dir = self.key.dir(&self.state_dir);
        let snapshot = dir.join(registry::SNAPSHOT);
        let Some(program_digest) = self.row.program_digest.clone() else {
            self.off(Off::Changed("its row names no program digest".into()));
            return None;
        };
        let start = ArmedStart {
            key: self.key.source(),
            program: Laid::Copy(snapshot.join(registry::PROGRAM)),
            program_digest,
            params: snapshot.join(registry::PARAMS),
            params_digest: self.row.params_digest.clone(),
            state: dir.join(registry::STATE),
            ceiling: Ceiling::SIDECAR,
        };
        let plugin = plugin(&self.state_dir, dir, &self.row.plugin);
        let armed = match armed(&plugin, &(self.gate)(), start) {
            Ok(armed) => armed,
            Err(refused) => {
                self.off(Off::Unstarted(format!(
                    "{} {}",
                    refused.error, refused.reason
                )));
                return None;
            }
        };
        let (plugin, named) = (self.row.plugin.clone(), self.named());
        if let Some(health) = self.health.clone() {
            let (plugin, named) = (plugin.clone(), named.clone());
            (armed.process()).on_health(move |told| health(&plugin, program(&named, told)));
        }
        let (offs, told_by, health) = (self.offs.clone(), self.told.clone(), self.health.clone());
        let (seat, mac) = (self.key.seat(), self.row.mac.clone());
        armed.on_off(move |off| {
            // A start that failed told its health already; a fifth exit is told here.
            if let (Off::Exits(why), Some(health)) = (&off, &health) {
                health(&plugin, program(&named, taji_host::Told::Off(why.clone())));
            }
            told(&offs, told_by.as_ref(), seat.clone(), mac.clone(), off);
        });
        let wanted = wanted.clone();
        (armed.process()).restart_while(move || wanted.load(Ordering::SeqCst));
        Some(armed)
    }
}

/// `told` as the program `name` of its plugin's health.
fn program(name: &str, told: taji_host::Told) -> taji_host::Told {
    taji_host::Told::Program {
        name: name.to_string(),
        told: Box::new(told),
    }
}

/// `off` queued for `seat`'s row of MAC `mac`, and `told` woken.
fn told(offs: &Offs, told: Option<&Told>, seat: String, mac: String, off: Off) {
    (offs.lock().unwrap_or_else(PoisonError::into_inner)).push((seat, mac, off));
    if let Some(told) = told {
        told();
    }
}

struct Run {
    /// The row's MAC it was made for: a row armed again makes a new run.
    mac: String,
    make: Arc<Make>,
    /// Its run, once its first start built it.
    built: Arc<OnceLock<ArmedRun>>,
    /// While it holds, an exit restarts it.
    wanted: Arc<AtomicBool>,
    /// Started and not stopped since.
    on: bool,
    /// Its last start or stop: the next runs after it.
    last: Option<Step>,
}

/// A step that others wait on.
pub type Step = Shared<BoxFuture<'static, ()>>;

impl Run {
    /// Wanted, then built where it is not, wired to its lane, made anew and
    /// started, where it was not on.
    fn start(&mut self, lanes: &Lanes, tokio: &Handle, after: Option<Step>) {
        if self.on {
            return;
        }
        self.on = true;
        self.wanted.store(true, Ordering::SeqCst);
        let (make, built, wanted) = (self.make.clone(), self.built.clone(), self.wanted.clone());
        let lanes = lanes.clone();
        self.then(tokio, async move {
            if let Some(after) = after {
                after.await;
            }
            if built.get().is_none() {
                let made = tokio::task::spawn_blocking({
                    let make = make.clone();
                    move || make.built(&wanted)
                });
                if let Ok(Some(run)) = made.await {
                    let _ = built.set(run);
                }
            }
            let Some(run) = built.get() else { return };
            lanes.child(&make.key, run.process());
            run.anew();
            // A start that fails is told by its turn off, or restarts as its exit.
            let _ = run.process().start().await;
        });
    }

    /// Wanted no more, its lane let go and stopped, where it was on.
    fn off(&mut self, lanes: &Lanes, tokio: &Handle) {
        if !self.on {
            return;
        }
        self.on = false;
        self.wanted.store(false, Ordering::SeqCst);
        let (key, built, lanes) = (self.make.key.clone(), self.built.clone(), lanes.clone());
        self.then(tokio, async move {
            lanes.unhear(&key);
            if let Some(run) = built.get() {
                run.process().stop().await;
            }
        });
    }

    /// `step` on `tokio` once its last step has ended.
    fn then(&mut self, tokio: &Handle, step: impl Future<Output = ()> + Send + 'static) {
        let before = self.last.take();
        let task = tokio.spawn(async move {
            if let Some(before) = before {
                before.await;
            }
            step.await;
        });
        self.last = Some(task.map(drop).boxed().shared());
    }
}

/// What an armed child of `plugin` is run as: its run files in the plugin's
/// home, which the boot's reap covers.
fn plugin(state_dir: &Path, dir: PathBuf, plugin: &str) -> Spec {
    Spec {
        id: plugin.to_string(),
        argv: Vec::new(),
        code: dir,
        home: state_dir.join("plugins").join(plugin),
        state: state_dir.to_path_buf(),
        call_timeout: super::park::DEADLINE,
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
        bun: None,
        ceiling: None,
        resolve: taji_host::proxy::system,
    }
}

#[cfg(test)]
// On Windows an armed child is refused, so most of what the tests share lies unused.
#[cfg_attr(windows, allow(dead_code, unused_imports))]
pub(crate) mod heavy_children {
    use std::sync::Arc;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use rust_decimal::Decimal;
    use serde_json::json;
    use taji_brokerage::intent::{Exec, Instrument, OrderKind, Side as Way, Tif};
    use taji_brokerage::{EquitySession, InstrumentClass, OrderWord};
    use taji_types::testing::until;

    use taji_trading::strategy::Holder;

    use crate::strategies::Strategies;
    use crate::strategies::lane::Lane;
    use crate::strategies::registry::{self, KernelWhy, Key, Runner, Side, Verified};
    use crate::trading::automated::{Desk, minted, plugin, row};
    use crate::trading::{TradingState, Wake};

    /// What the kill test buys: no other test's seat buys it.
    const PAIR: &str = "BTC/USD";

    /// A runtime of one thread, driven on a thread of its own, that the
    /// children's starts, exits and restart delays run on: [`Self::advance`]
    /// moves its clock past a delay without waiting it out.
    pub(crate) struct Clocked {
        rt: Arc<tokio::runtime::Runtime>,
        stop: Option<tokio::sync::oneshot::Sender<()>>,
        driver: Option<std::thread::JoinHandle<()>>,
    }

    impl Clocked {
        pub(crate) fn new() -> Self {
            let rt = Arc::new(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime"),
            );
            let (stop, stopped) = tokio::sync::oneshot::channel();
            let driving = rt.clone();
            let driver = std::thread::spawn(move || {
                let _ = driving.block_on(stopped);
            });
            Self {
                rt,
                stop: Some(stop),
                driver: Some(driver),
            }
        }

        pub(crate) fn handle(&self) -> tokio::runtime::Handle {
            self.rt.handle().clone()
        }

        /// Its clock moved on by `by`, awaited from `desk`.
        pub(crate) fn advance(&self, desk: &Desk, by: Duration) {
            let moved = self.rt.spawn(async move {
                tokio::time::pause();
                tokio::time::advance(by).await;
                tokio::time::resume();
            });
            desk.rt.block_on(moved).expect("its clock moved");
        }
    }

    impl Drop for Clocked {
        fn drop(&mut self) {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
            if let Some(driver) = self.driver.take() {
                let _ = driver.join();
            }
        }
    }

    /// `echo`'s child row `name`, armed on `desk`'s account to buy `symbol`
    /// of `class` by market orders, run by a `/bin/sh` program: it says its hello, logs
    /// each line it reads to `lines` in its home (its state directory) after
    /// writing its pid to `pid` there and adding it to `starts`, runs `then` (which may wait for a `go`
    /// file there), and answers each call `null` until its stdin closes.
    fn kid(desk: &Desk, name: &str, (symbol, class): (&str, InstrumentClass), then: &str) -> Key {
        kid_of(desk, ("echo", plugin()), name, (symbol, class), then)
    }

    /// [`kid`] proposed by plugin `id` as it is `now`.
    pub(crate) fn kid_of(
        desk: &Desk,
        (id, now): (&str, registry::Plugin),
        name: &str,
        (symbol, class): (&str, InstrumentClass),
        then: &str,
    ) -> Key {
        let key = Key::new("desk", id, name).expect("a valid key");
        let script = desk.path().join(format!("{name}.sh"));
        let program = format!(
            r#"#!/bin/sh
log() {{ printf '%s\n' "$1" >> "$HOME/lines"; }}
answer() {{
    case "$1" in
    '{{"id":'*) id=${{1#'{{"id":'}}; printf '{{"id":%s,"ok":null}}\n' "${{id%%,*}}" ;;
    esac
}}
upto() {{
    while read -r line; do
        log "$line"; answer "$line"
        case "$line" in "{{\"ask\":$1,"*) return 0 ;; esac
    done
    exit 0
}}
printf '%s\n' '{{"hello":"taji-automation/1"}}'
read -r hello
printf '%s\n' "$$" > "$HOME/pid"
printf '%s\n' "$$" >> "$HOME/starts"
log "$hello"
{then}
while read -r line; do log "$line"; answer "$line"; done
"#
        );
        std::fs::write(&script, program).expect("its program");
        registry::propose(&key.dir(desk.path()), Some(&script), &json!({})).expect("proposed");
        let mut armed = row(&desk.account, name, Side::Sim);
        (armed.plugin, armed.plugin_digest, armed.plugin_version) =
            (id.into(), now.digest, now.version);
        armed.runner = Runner::Child;
        armed.gate.allow = vec![format!("{}/{class:?}", desk.account)];
        armed.gate.position_limits = [(format!("{}/{symbol}", desk.account), Decimal::TEN)].into();
        armed.orders.classes = [class].into();
        armed.orders.kinds = [OrderWord::Market].into();
        registry::commit(desk.path(), Some(&desk.vault), armed).expect("armed");
        key
    }

    /// The trading state seated over `desk`'s rows, its children started
    /// unsandboxed on `clocked`.
    fn seated(desk: &Desk, clocked: &Clocked) -> (TradingState, Receiver<Wake>) {
        let mut strategies =
            Strategies::over(desk.path(), Some(&desk.vault), Arc::new(|_| Some(plugin())));
        // The sandbox is taji-host's to prove (`heavy_armed`); these tests prove what runs in it.
        let gate = Arc::new(|| Ok(taji_host::Backend::Unsandboxed));
        strategies.children_under(gate, clocked.handle());
        desk.seated(strategies)
    }

    /// `key`'s state directory: its child's home.
    pub(crate) fn home(desk: &Desk, key: &Key) -> std::path::PathBuf {
        key.dir(desk.path()).join(registry::STATE)
    }

    /// Each line `key`'s child has read, its incarnations' in turn.
    fn lines(desk: &Desk, key: &Key) -> String {
        std::fs::read_to_string(home(desk, key).join("lines")).unwrap_or_default()
    }

    /// The exits of `key`'s child its slot has logged: each is stamped on
    /// [`Clocked`]'s clock before it is logged, so a delay advanced past
    /// after it is the one that exit owes.
    fn exits(desk: &Desk, key: &Key) -> usize {
        use sha2::{Digest, Sha256};
        let named: String = (Sha256::digest(key.source().as_bytes()).iter().take(8))
            .map(|b| format!("{b:02x}"))
            .collect();
        let log = (desk.path().join("plugins").join(key.plugin()))
            .join(format!("run/strategy-{named}.log"));
        std::fs::read_to_string(log).map_or(0, |log| log.matches("exited (").count())
    }

    /// `key`'s child, which exits at once, started five times: each delay
    /// its first four exits owe advanced past on `clocked` once it is stamped.
    fn five_starts(desk: &Desk, clocked: &Clocked, key: &Key) {
        for (n, owed) in [(1, 1), (2, 2), (3, 4), (4, 8)] {
            until("its exits", || exits(desk, key) >= n);
            clocked.advance(desk, Duration::from_secs(owed));
        }
        until("its starts", || lines(desk, key).lines().count() >= 5);
    }

    /// The pid `key`'s child runs as now, once one other than `not` runs.
    pub(crate) fn pid(desk: &Desk, key: &Key, not: Option<&str>) -> String {
        let file = home(desk, key).join("pid");
        let read = || std::fs::read_to_string(&file).map(|p| p.trim().to_owned());
        until("its child's pid", || {
            read().is_ok_and(|pid| !pid.is_empty() && Some(pid.as_str()) != not)
        });
        read().expect("its pid")
    }

    /// `desk`'s account as its journal stands now: a place answers once its
    /// order is journaled, and the read model's own views refold after.
    fn journaled(desk: &Desk, root: &taji_trading::TradingRoot) -> taji_trading::AccountView {
        let model = root.read_model();
        desk.rt
            .block_on(model.refolded(&desk.account))
            .expect("the sim account's view")
    }

    /// `pid` killed, as a crash kills it: only a process this test started.
    fn killed(pid: &str) {
        let status = std::process::Command::new("kill")
            .args(["-KILL", pid])
            .status()
            .expect("kill ran");
        assert!(status.success(), "kill -KILL {pid}");
    }

    /// The next wake off `rx`, a child's turn off, within `HANG`.
    fn told_off(rx: &Receiver<Wake>) {
        loop {
            match rx.recv_timeout(taji_types::testing::HANG) {
                Ok(Wake::Children) => return,
                Ok(_) => {}
                Err(e) => panic!("no child turned off: {e}"),
            }
        }
    }

    pub(crate) fn verified(state: &TradingState, key: &Key) -> Option<Verified> {
        (state.strategies().loaded.iter())
            .find(|loaded| loaded.key == *key)
            .map(|loaded| loaded.verified.clone())
    }

    /// A child placing on the sim, killed while its order works and
    /// restarted, sends the same decision and place again: the venue holds
    /// the one order, and the second place is answered as the first. A
    /// crypto market order rests on the kernel's sim until a live print,
    /// which a quiet hub never streams: so it stays working, and no fill
    /// reaches the child.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn killing_the_armed_child_with_an_order_working_places_nothing_twice() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let intent = taji_types::ids::mint("intent");
        let order = OrderKind::Order {
            instrument: Instrument::Crypto { pair: PAIR.into() },
            side: Way::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: Vec::new(),
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        let decide = json!({"ask": 1, "decide": {"id": "open", "intents": [intent], "decision": "buy", "detail": {}}});
        let place =
            json!({"ask": 2, "place": {"decision": "open", "intent": intent, "order": order}});
        let feed = json!({"ask": 3, "feed": {"after": null}});
        let then = format!(
            "until [ -e \"$HOME/go\" ]; do :; done\nprintf '%s\\n' '{decide}'\nupto 1\nprintf '%s\\n' '{place}'\nupto 2\nprintf '%s\\n' '{feed}'"
        );
        let key = kid(&desk, "kill", (PAIR, InstrumentClass::Crypto), &then);
        let (mut state, _rx) = seated(&desk, &clocked);
        let root = state.root();
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        taji_trading::hub::fake::quote_at(root.hub(), PAIR, book, None, root.now());
        std::fs::write(home(&desk, &key).join("go"), "").expect("its go");

        let first = pid(&desk, &key, None);
        let answered = |lines: &str| -> Vec<String> {
            (lines.lines())
                .filter(|l| l.starts_with(r#"{"ask":2,"#))
                .map(str::to_owned)
                .collect()
        };
        until("its place answered", || {
            answered(&lines(&desk, &key)).len() == 1
        });
        let view = || journaled(&desk, &root);
        assert_eq!(view().open_orders, [intent], "{}", lines(&desk, &key));

        killed(&first);
        until("its exit", || exits(&desk, &key) == 1);
        clocked.advance(&desk, Duration::from_secs(1));
        let second = pid(&desk, &key, Some(&first));
        until("its place answered again", || {
            answered(&lines(&desk, &key)).len() == 2
        });
        let places = answered(&lines(&desk, &key));
        assert_eq!(places[0], places[1], "the same answer to the same place");
        assert!(places[0].contains("Accepted"), "{}", places[0]);
        let view = view();
        assert_eq!(view.open_orders, [intent], "one order working");
        assert!(view.fills.is_empty(), "{:?}", view.fills);
        assert!(view.positions.is_empty(), "{:?}", view.positions);
        assert_eq!(pid(&desk, &key, None), second, "no other start");
        desk.rt.block_on(state.stop_children());
    }

    /// A child's fifth exit in ten minutes holds its row `crashed`, signed
    /// into the index, its child stopped: nothing starts it again.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn five_exits_in_ten_minutes_hold_the_row() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "crash", ("SPY", InstrumentClass::Equity), "exit 3");
        let (mut state, rx) = seated(&desk, &clocked);
        five_starts(&desk, &clocked, &key);
        told_off(&rx);
        let applied = state.children_woke(Some(&desk.vault), desk.tokio());
        desk.done(applied);

        let index = registry::Index::read(&desk.vault).expect("an index");
        let signed = index
            .rows
            .get(&key.source())
            .map(|entry| entry.kernel.clone());
        assert_eq!(signed, Some([KernelWhy::Crashed].into()));
        assert_eq!(
            verified(&state, &key),
            Some(Verified::Held([KernelWhy::Crashed].into()))
        );
        clocked.advance(&desk, Duration::from_secs(600));
        let lines = lines(&desk, &key);
        assert_eq!(lines.lines().count(), 5, "{lines}");
        desk.rt.block_on(state.stop_children());
    }

    /// A fifth exit under a locked vault still tells its hold, and the
    /// unlock that signs the crash into the index tells it no second time.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn a_crash_under_a_locked_vault_is_told_once_through_the_unlock() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "locked", ("XLU", InstrumentClass::Equity), "exit 3");
        let (mut state, rx) = seated(&desk, &clocked);
        let events = crate::wire::events::Events::new(crate::wire::ws::Stamper::booted());
        state.hear_holds(events.clone());
        five_starts(&desk, &clocked, &key);
        told_off(&rx);
        desk.done(state.children_woke(None, desk.tokio()));
        let told = || {
            let log: serde_json::Value =
                serde_json::from_slice(&events.read(None).body).expect("the log");
            (log["rows"].as_array().into_iter().flatten())
                .filter(|row| row["kind"] == "strategy_held")
                .map(|row| row["strategy"]["conditions"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(told(), [json!(["crashed"])]);
        let unsigned = registry::Index::read(&desk.vault).expect("an index");
        assert!(
            unsigned.rows[&key.source()].kernel.is_empty(),
            "not signed while locked"
        );

        let vault = Arc::new(crate::trading::automated::minted(desk.path()));
        if let Some(applied) = state.opened(desk.path(), vault.clone(), desk.tokio()) {
            desk.rt.block_on(applied);
        }
        let signed = registry::Index::read(&vault).expect("an index");
        assert_eq!(
            signed.rows[&key.source()].kernel,
            [KernelWhy::Crashed].into()
        );
        assert_eq!(told(), [json!(["crashed"])], "told once");
        desk.rt.block_on(state.stop_children());
    }

    /// Each armed child is a row of its plugin's health from its first
    /// start: one running has no fault, one that exits has an `exit` fault
    /// as it restarts, and at its fifth exit in ten minutes an `off` fault
    /// saying what starts it again. Its log tail reaches `local` alone.
    #[cfg(unix)]
    #[test]
    fn an_armed_child_has_a_health_row() {
        use crate::install::tests::{Rig, tiny};
        use crate::written::health::FaultKind;
        let rig = Rig::new();
        rig.packed(&tiny("0.1.0", ""));
        rig.install("tiny", "0.1.0").expect("installed");
        let (desk, clocked) = (Desk::new(), Clocked::new());
        let state_dir = rig.state();
        let now = crate::strategies::installed(&state_dir, "tiny").expect("tiny installed");
        let equity = InstrumentClass::Equity;
        let runs = kid_of(&desk, ("tiny", now.clone()), "runs", ("XLE", equity), "");
        let crash = kid_of(&desk, ("tiny", now), "crash", ("XLB", equity), "exit 3");
        let current: crate::strategies::Current =
            Arc::new(move |id| crate::strategies::installed(&state_dir, id));
        let mut strategies = Strategies::over(desk.path(), Some(&desk.vault), current);
        let gate = Arc::new(|| Ok(taji_host::Backend::Unsandboxed));
        strategies.children_under(gate, clocked.handle());
        strategies.children_heard_by(rig.installed.armed_health());
        let (mut state, _rx) = desk.seated(strategies);
        let _running = pid(&desk, &runs, None);
        five_starts(&desk, &clocked, &crash);
        let read = |scope| rig.installed.health("tiny", scope).expect("tiny's health");
        let row = |health: &crate::written::health::PluginHealth, name: &str| {
            let row = health.processes.iter().find(|p| p.name == name);
            let kinds = row.map(|row| row.faults.iter().map(|f| f.kind).collect::<Vec<_>>());
            (
                kinds,
                row.and_then(|row| row.faults.last().map(|f| f.message.clone())),
            )
        };
        until("its fifth exit told", || {
            row(&read(taji_plugin::Scope::Local), "strategy:desk/crash")
                .0
                .is_some_and(|k| k.len() == 6)
        });
        let health = read(taji_plugin::Scope::Local);
        assert_eq!(row(&health, "strategy:desk/runs").0, Some(Vec::new()));
        let (kinds, off) = row(&health, "strategy:desk/crash");
        let mut want = vec![FaultKind::Exit; 5];
        want.push(FaultKind::Off);
        assert_eq!(kinds, Some(want));
        let off = off.expect("its sentence");
        assert!(off.ends_with("off until you resume it"), "{off}");
        let tails = |scope| {
            (read(scope).processes.into_iter())
                .filter(|p| p.name.starts_with("strategy:"))
                .map(|p| p.log_tail.is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(tails(taji_plugin::Scope::Local), [true, true]);
        assert_eq!(tails(taji_plugin::Scope::Agent), [false, false]);
        desk.rt.block_on(state.stop_children());
    }

    /// The trading state seated over `desk`'s rows, each plugin as
    /// `plugins.json` records it, its children started unsandboxed on `clocked`.
    #[cfg(not(windows))]
    fn seated_as_installed(desk: &Desk, clocked: &Clocked) -> (TradingState, Receiver<Wake>) {
        let mut strategies = Strategies::open(desk.path(), Some(&desk.vault));
        let gate = Arc::new(|| Ok(taji_host::Backend::Unsandboxed));
        strategies.children_under(gate, clocked.handle());
        desk.seated(strategies)
    }

    /// How many times `key`'s child has started.
    fn started(desk: &Desk, key: &Key) -> usize {
        let read = std::fs::read_to_string(home(desk, key).join("starts"));
        read.unwrap_or_default().lines().count()
    }

    /// Whether `pid` runs.
    pub(crate) fn alive(pid: &str) -> bool {
        (std::process::Command::new("kill").args(["-0", pid]))
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// `key`'s lane asked `kind` as its child would ask it.
    pub(crate) fn asked(
        desk: &Desk,
        state: &TradingState,
        key: &Key,
        kind: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, taji_plugin::Refusal> {
        let lanes = state.strategies().lanes().clone();
        desk.rt
            .block_on(lanes.ask(&Lane::Child(key.clone()), kind, body))
    }

    /// A market buy of one `symbol` share as `intent`, under decision `open`.
    pub(crate) fn place(symbol: &str, intent: uuid::Uuid) -> serde_json::Value {
        let order = OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side: Way::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: Vec::new(),
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        };
        json!({"decision": "open", "intent": intent, "order": order})
    }

    pub(crate) fn refused_held(answer: &Result<serde_json::Value, taji_plugin::Refusal>) {
        match answer {
            Err(r) => assert_eq!((r.status, r.error.as_str()), (409, "held"), "{r:?}"),
            Ok(ok) => panic!("placed: {ok}"),
        }
    }

    /// Whether `key`'s child is wanted on: started and not stopped since.
    pub(crate) fn on(state: &TradingState, key: &Key) -> bool {
        (state.strategies().children.runs.get(&key.seat())).is_some_and(|run| run.on)
    }

    /// echo recorded installed in `desk`'s `plugins.json`, enabled.
    #[cfg(not(windows))]
    fn recorded(desk: &Desk) {
        let record = crate::install::Record {
            version: plugin().version,
            publisher: "test".into(),
            sha256: plugin().digest,
            lines: Vec::new(),
            enabled: true,
            written: None,
            bundled: false,
        };
        let records = std::collections::BTreeMap::from([("echo", record)]);
        let bytes = serde_json::to_vec(&records).expect("records");
        std::fs::write(desk.path().join("plugins.json"), bytes).expect("plugins.json");
    }

    /// Decision 12: `echo` disabled by `plugins/disable`'s own call holds its
    /// armed row `plugin_off`, signed: its child is ended and its lane
    /// refuses a place.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn disabling_a_plugin_ends_its_armed_children() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        recorded(&desk);
        let key = kid(&desk, "off", ("IWM", InstrumentClass::Equity), "");
        let (mut state, _rx) = seated_as_installed(&desk, &clocked);
        assert_eq!(verified(&state, &key), Some(Verified::Armed));
        let running = pid(&desk, &key, None);

        let installed = crate::install::Installed::idle(desk.path());
        desk.rt
            .block_on(installed.disable("echo"))
            .expect("disabled");
        if let Some(applied) = state.moved(Some(&desk.vault), desk.tokio()) {
            desk.rt.block_on(applied);
        }

        let off = Some(Verified::Held([KernelWhy::PluginOff].into()));
        assert_eq!(verified(&state, &key), off);
        let index = registry::Index::read(&desk.vault).expect("an index");
        let signed = (index.rows.get(&key.source())).map(|entry| entry.kernel.clone());
        assert_eq!(signed, Some([KernelWhy::PluginOff].into()));
        assert!(!on(&state, &key));
        until("its child stopped", || !alive(&running));
        refused_held(&asked(
            &desk,
            &state,
            &key,
            "place",
            place("IWM", taji_types::ids::mint("intent")),
        ));
        desk.rt.block_on(state.stop_children());
    }

    /// Decision 12: `echo` uninstalled by `plugins/uninstall`'s own call
    /// disarms its armed row: out of the index, its child ended, its lane
    /// gone.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn an_uninstall_ends_its_armed_children() {
        let _one = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let desk = Desk::new();
        let clocked = Clocked::new();
        recorded(&desk);
        let key = kid(&desk, "gone", ("IWN", InstrumentClass::Equity), "");
        let (mut state, _rx) = seated_as_installed(&desk, &clocked);
        assert_eq!(verified(&state, &key), Some(Verified::Armed));
        let running = pid(&desk, &key, None);

        let installed = crate::install::Installed::idle(desk.path());
        crate::entitlements::vault::seat_unlocked(desk.path(), Arc::new(minted(desk.path())));
        let uninstalled = desk.rt.block_on(installed.uninstall("echo"));
        crate::entitlements::vault::lock_session();
        uninstalled.expect("uninstalled");
        if let Some(applied) = state.moved(Some(&desk.vault), desk.tokio()) {
            desk.rt.block_on(applied);
        }

        assert_eq!(verified(&state, &key), None);
        let index = registry::Index::read(&desk.vault).expect("an index");
        assert!(!index.rows.contains_key(&key.source()));
        assert!(!on(&state, &key));
        until("its child ended", || !alive(&running));
        let refused = asked(&desk, &state, &key, "facts", json!({}));
        let refused = refused.expect_err("no row");
        assert_eq!((refused.status, refused.error.as_str()), (403, "lane"));
        desk.rt.block_on(state.stop_children());
    }

    /// A child's fifth exit under a locked vault holds its row `crashed`
    /// though no vault signs it: its lane refuses a place, nothing restarts
    /// it, and neither an apply nor a re-seat while locked starts it again.
    /// The unlock signs the crash into the index, and the row stays held.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn five_exits_under_a_locked_vault_hold_the_row_until_the_unlock_signs_it() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "locked", ("DIA", InstrumentClass::Equity), "exit 3");
        let (mut state, rx) = seated(&desk, &clocked);
        until("its start", || lines(&desk, &key).lines().count() >= 1);
        desk.vault.lock();
        five_starts(&desk, &clocked, &key);
        told_off(&rx);
        let applied = state.children_woke(Some(&desk.vault), desk.tokio());
        desk.done(applied);

        let crashed = Some(Verified::Held([KernelWhy::Crashed].into()));
        assert_eq!(verified(&state, &key), crashed);
        assert!(!on(&state, &key));
        refused_held(&asked(
            &desk,
            &state,
            &key,
            "place",
            place("DIA", taji_types::ids::mint("intent")),
        ));
        clocked.advance(&desk, Duration::from_secs(600));

        let _ = state.moved(Some(&desk.vault), desk.tokio());
        desk.rebuilt(&mut state, &rx);
        assert_eq!(verified(&state, &key), crashed);
        assert!(
            !on(&state, &key),
            "an apply or a re-seat while locked starts nothing"
        );
        clocked.advance(&desk, Duration::from_secs(16));
        let read = lines(&desk, &key);
        assert_eq!(read.lines().count(), 5, "{read}");

        let open = Arc::new(minted(desk.path()));
        if let Some(applied) = state.opened(desk.path(), open.clone(), desk.tokio()) {
            desk.rt.block_on(applied);
        }
        let index = registry::Index::read(&open).expect("an index");
        let signed = (index.rows.get(&key.source())).map(|entry| entry.kernel.clone());
        assert_eq!(signed, Some([KernelWhy::Crashed].into()));
        assert_eq!(verified(&state, &key), crashed);
        assert!(!on(&state, &key));
        desk.rt.block_on(state.stop_children());
    }

    /// A Person hold leaves its row in force (decision 12): its child runs
    /// on, unrestarted and counted no exit, and the lane refuses its place.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn a_person_held_rows_child_runs_on_and_places_nothing() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "halted", ("XLF", InstrumentClass::Equity), "");
        let (mut state, _rx) = seated(&desk, &clocked);
        let running = pid(&desk, &key, None);

        let mut index = registry::Index::read(&desk.vault).expect("an index");
        assert!(index.hold(&key.source(), Holder::Person, "stop"));
        index.write(&desk.vault).expect("signed");
        let applied = state.changed(Some(&desk.vault), desk.tokio());
        desk.done(applied);
        assert_eq!(verified(&state, &key), Some(Verified::Armed));

        let root = state.root();
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        taji_trading::hub::fake::quote_at(root.hub(), "XLF", book, None, root.now());
        let intent = taji_types::ids::mint("intent");
        let decide = json!({"id": "open", "intents": [intent], "decision": "buy", "detail": {}});
        let decided = asked(&desk, &state, &key, "decide", decide);
        assert!(decided.is_ok(), "{decided:?}");
        let placed = asked(&desk, &state, &key, "place", place("XLF", intent));
        let refusal = placed.expect_err("refused");
        assert_eq!((refusal.status, refusal.error.as_str()), (409, "held"));
        assert_eq!(
            refusal.reason,
            format!("{} is held by you: stop", key.seat())
        );
        assert!(journaled(&desk, &root).open_orders.is_empty());
        clocked.advance(&desk, Duration::from_secs(16));
        assert!(on(&state, &key));
        assert!(alive(&running));
        assert_eq!(pid(&desk, &key, None), running, "no restart");
        assert_eq!(started(&desk, &key), 1, "one start");
        assert!(state.strategies().children.offs().is_empty(), "no exit");
        desk.rt.block_on(state.stop_children());
    }

    /// An apply for another row's change leaves a running child as it is:
    /// the same run, not started or hashed again.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn an_apply_for_another_row_leaves_a_running_child_be() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "steady", ("XLE", InstrumentClass::Equity), "");
        let (mut state, _rx) = seated(&desk, &clocked);
        let running = pid(&desk, &key, None);
        let run =
            |state: &TradingState| state.strategies().children.runs[&key.seat()].built.clone();
        let before = run(&state);

        let other = Key::new("desk", "echo", "other").expect("a valid key");
        registry::propose(&other.dir(desk.path()), None, &json!({})).expect("proposed");
        let armed = row(&desk.account, "other", Side::Sim);
        registry::commit(desk.path(), Some(&desk.vault), armed).expect("armed");
        for _ in 0..3 {
            let applied = state.changed(Some(&desk.vault), desk.tokio());
            if let Some(applied) = applied {
                desk.rt.block_on(applied);
            }
        }
        assert_eq!(verified(&state, &other), Some(Verified::Armed));
        assert!(Arc::ptr_eq(&before, &run(&state)), "the same run");
        clocked.advance(&desk, Duration::from_secs(16));
        assert!(alive(&running));
        assert_eq!(pid(&desk, &key, None), running);
        assert_eq!(started(&desk, &key), 1, "one start, one hash");
        desk.rt.block_on(state.stop_children());
    }

    /// `resume` on a crashed row starts its off child again, its exits
    /// counted anew.
    // `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
    #[cfg(not(windows))]
    #[test]
    fn resume_starts_an_off_child_again() {
        let desk = Desk::new();
        let clocked = Clocked::new();
        let key = kid(&desk, "again", ("QQQ", InstrumentClass::Equity), "exit 3");
        let (mut state, rx) = seated(&desk, &clocked);
        five_starts(&desk, &clocked, &key);
        told_off(&rx);
        let applied = state.children_woke(Some(&desk.vault), desk.tokio());
        desk.done(applied);

        let (status, resumed) = state.resumed(&desk.vault, &key, desk.tokio());
        assert_eq!((status, &resumed["lifted"]), (200, &json!(["crashed"])));
        assert_eq!(verified(&state, &key), Some(Verified::Armed));
        until("its sixth start", || {
            lines(&desk, &key).lines().count() >= 6
        });
        desk.rt.block_on(state.stop_children());
    }
}
