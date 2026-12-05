use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock, mpsc};
use std::time::Duration;

use taji_indicators::manifest::{Data, Feed, Manifest, event_fields};
use taji_indicators::stream::Bar;

use crate::cpu::ThreadCpu;
use crate::{Diagnostic, strip};

static TA_WASM: &[u8] = include_bytes!(env!("TA_WASM"));
const SDK_SOURCE: &str = include_str!("../js/sdk.ts");
const SDK: &str = "@taji/indicators";
const TESTS: &str = "tests.ts";

/// Compile, history, each check run and each test, of the lane thread's CPU time on the job.
pub const HISTORY: Duration = Duration::from_secs(1);
/// Instance and step, of the lane thread's CPU time on the job.
pub const TICK: Duration = Duration::from_millis(50);
const HEAP: usize = 256 << 20;
/// Array buffers' backing stores, which V8 keeps outside the heap and its limit.
const BUFFERS: usize = 256 << 20;
/// Room past [`HEAP`] for V8 to unwind a terminated job instead of aborting the process.
const HEAP_SLACK: usize = 64 << 20;
/// The shortest wait between two reads of the lane's clock: a coarse clock that has not ticked yet must not spin the caller.
const POLL: Duration = Duration::from_millis(1);

/// One V8 isolate on its own thread, driven by jobs; `Send + Sync`, the isolate never leaves.
/// A job past its budget of the lane thread's CPU time is terminated by its caller, so no
/// watchdog thread is needed, and time the thread spends preempted is not charged to the script.
#[derive(Clone)]
pub struct Lane {
    jobs: mpsc::Sender<(u64, Duration, Job)>,
    handle: v8::IsolateHandle,
    cpu: Arc<ThreadCpu>,
    running: Running,
    seq: Arc<AtomicU64>,
}

/// The job on the isolate and the lane thread's CPU time when it started; terminated only under this lock.
type Running = Arc<Mutex<Option<(u64, Duration)>>>;

#[derive(Clone, Debug)]
pub struct Compiled {
    pub def: DefId,
    pub manifest: Manifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DefId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceId {
    pub(crate) def: DefId,
    pub(crate) local: u32,
}

/// `at` is the bar whose `next` faulted, None in `setup`; `line` and `column`
/// (1-based) only when the throw is in the script's own file. A Budget or
/// Memory fault's `message` is `ran past <ms> ms` (of the lane thread's CPU time on the job),
/// `heap past 256 MB` or `array buffers past 256 MB`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub kind: FaultKind,
    pub message: String,
    pub at: Option<i64>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    Threw,
    Budget,
    Memory,
}

impl Fault {
    fn threw(message: String) -> Fault {
        Fault {
            kind: FaultKind::Threw,
            message,
            at: None,
            line: None,
            column: None,
        }
    }
}

/// A job's answer when the lane thread panicked on it.
trait Lost {
    fn lost() -> Self;
}

const LOST: &str = "the V8 lane failed on this job";

impl<T> Lost for Result<T, Fault> {
    fn lost() -> Self {
        Err(Fault::threw(LOST.into()))
    }
}

impl<T> Lost for Result<T, Vec<Diagnostic>> {
    fn lost() -> Self {
        Err(refused(LOST.into()))
    }
}

impl<T> Lost for Result<T, String> {
    fn lost() -> Self {
        Err(LOST.into())
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.kind, self.at) {
            (FaultKind::Threw, Some(t)) => write!(f, "threw at {}: {}", utc(t), self.message)?,
            (FaultKind::Threw, None) => write!(f, "threw in setup: {}", self.message)?,
            (_, Some(t)) => write!(f, "{} at {}", self.message, utc(t))?,
            (_, None) => write!(f, "{} in setup", self.message)?,
        }
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, " (line {line}:{column})")?;
        }
        Ok(())
    }
}

/// UTC seconds as RFC 3339, by Hinnant's `civil_from_days`.
pub(crate) fn utc(t: i64) -> String {
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// A history's columns: one per output, then one colour column per
/// [`Manifest::slot_keys`] entry, a palette slot or a computed colour's
/// `0xRRGGBBAA`, NaN where `next` gave none; its
/// drawings and tables at the end as the wire's `drawings` JSON, [`NO_DRAWINGS`]
/// when it holds none; and whether it read a `data` series' `.forming`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub values: Vec<Vec<f64>>,
    pub paints: Vec<Vec<f64>>,
    pub drawings: String,
    pub repaints: bool,
}

/// A step's row, split as [`Batch`]; `drawings` only when the step moved them;
/// `repaints` since the last history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stepped {
    pub values: Vec<f64>,
    pub paints: Vec<f64>,
    pub drawings: Option<String>,
    pub repaints: bool,
}

/// The `drawings` of a script holding no drawing or table.
pub const NO_DRAWINGS: &str = r#"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[]}"#;

/// time, open, high, low, close, volume, date, phase.
type Columns = [Vec<f64>; 8];

/// The layout and the feed columns of the fixture a test runs under `params`,
/// a function-form `data`'s entries under them as JSON, or why it cannot.
pub(crate) type FeedsFor =
    Box<dyn Fn(&serde_json::Value, Option<&str>) -> Result<(String, Vec<Vec<f64>>), String> + Send>;

enum Job {
    /// `shared`: kept by source for the next compile of it.
    Compile {
        file: String,
        source: String,
        shared: bool,
        reply: mpsc::Sender<Result<Compiled, Vec<Diagnostic>>>,
    },
    Instance {
        def: DefId,
        params: serde_json::Value,
        reply: mpsc::Sender<Result<InstanceId, Fault>>,
    },
    History {
        id: InstanceId,
        bars: Box<Columns>,
        feeds: Vec<Vec<f64>>,
        tail_forming: bool,
        reply: mpsc::Sender<Result<Batch, Fault>>,
    },
    Step {
        id: InstanceId,
        bar: Bar,
        feed: Vec<f64>,
        closed: bool,
        reply: mpsc::Sender<Result<Stepped, Fault>>,
    },
    /// A test module in the definition's context; its test names, or why it won't load.
    Suite {
        def: DefId,
        source: String,
        columns: serde_json::Value,
        bars: Box<Columns>,
        feeds: FeedsFor,
        reply: mpsc::Sender<Result<Vec<String>, String>>,
    },
    Bound {
        def: DefId,
        params: serde_json::Value,
        reply: mpsc::Sender<Result<Manifest, Fault>>,
    },
    /// `__taji[method](...args)`, JSON in and out.
    Call {
        def: DefId,
        method: &'static str,
        args: Vec<serde_json::Value>,
        reply: mpsc::Sender<Result<serde_json::Value, Fault>>,
    },
    Drop(InstanceId),
    Release(String),
    DropDef(DefId),
    /// The definitions held.
    #[cfg(test)]
    Held(mpsc::Sender<Result<usize, Fault>>),
    /// A step after `stall` asleep on the lane thread: wall time passes, its CPU clock does not.
    #[cfg(test)]
    Stalled {
        stall: Duration,
        id: InstanceId,
        bar: Bar,
        reply: mpsc::Sender<Result<Stepped, Fault>>,
    },
    /// Panics on the lane thread.
    #[cfg(test)]
    Panic(mpsc::Sender<Result<(), Fault>>),
}

impl Lane {
    pub fn start() -> Lane {
        static PLATFORM: Once = Once::new();
        PLATFORM.call_once(|| {
            // TurboFan code ignores terminate_execution in an `Array.prototype.fill` loop (rusty_v8#2088).
            v8::V8::set_flags_from_string("--no-turbofan");
            v8::V8::initialize_platform(v8::new_default_platform(0, false).make_shared());
            v8::V8::initialize();
        });
        let (jobs, rx) = mpsc::channel();
        let (handle, handle_rx) = mpsc::channel();
        let running = Running::default();
        let lane_running = running.clone();
        std::thread::Builder::new()
            .name("taji-v8".into())
            .stack_size(8 << 20)
            .spawn(move || run(rx, lane_running, handle))
            .expect("spawn the V8 lane");
        let (handle, cpu) = handle_rx.recv().expect("the V8 lane started");
        Lane {
            jobs,
            handle,
            cpu,
            running,
            seq: Arc::default(),
        }
    }

    pub fn shared() -> &'static Lane {
        static LANE: OnceLock<Lane> = OnceLock::new();
        LANE.get_or_init(Lane::start)
    }

    /// Waits up to `budget` of the lane thread's CPU time on the job, queueing excluded, then terminates it.
    /// CPU time cannot outrun wall time, so sleeping what is left between reads never overshoots.
    /// A job the lane panicked on answers [`Lost`].
    fn ask<T: Lost>(&self, budget: Duration, job: impl FnOnce(mpsc::Sender<T>) -> Job) -> T {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let (reply, answer) = mpsc::channel();
        if self.jobs.send((seq, budget, job(reply))).is_err() {
            return T::lost();
        }
        let mut wait = budget;
        loop {
            match answer.recv_timeout(wait) {
                Ok(t) => return t,
                Err(mpsc::RecvTimeoutError::Disconnected) => return T::lost(),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let running = self.running.lock().unwrap();
            wait = match *running {
                Some((s, start)) if s == seq => {
                    match budget.checked_sub(self.cpu.used().saturating_sub(start)) {
                        Some(left) if !left.is_zero() => left.max(POLL),
                        _ => {
                            self.handle.terminate_execution();
                            drop(running);
                            return answer.recv().unwrap_or_else(|_| T::lost());
                        }
                    }
                }
                _ => budget,
            };
        }
    }

    pub fn compile(&self, file: &str, source: &str) -> Result<Compiled, Vec<Diagnostic>> {
        self.ask(HISTORY, |reply| Job::Compile {
            file: file.into(),
            source: source.into(),
            shared: true,
            reply,
        })
    }

    /// `source` compiled for the caller alone, which [`drop_def`](Self::drop_def)s
    /// it: no other caller's release can drop it between two of its jobs.
    pub fn scratch(&self, file: &str, source: &str) -> Result<Compiled, Vec<Diagnostic>> {
        self.ask(HISTORY, |reply| Job::Compile {
            file: file.into(),
            source: source.into(),
            shared: false,
            reply,
        })
    }

    pub fn instance(&self, def: DefId, params: &serde_json::Value) -> Result<InstanceId, Fault> {
        self.ask(TICK, |reply| Job::Instance {
            def,
            params: params.clone(),
            reply,
        })
    }

    /// `feeds` is one column per bar for each of the manifest's
    /// [`feeds`](Manifest::feeds) columns, in that order, then the bars'
    /// intrabars, if any, as one column.
    pub fn history(
        &self,
        id: InstanceId,
        bars: &[Bar],
        feeds: &[Vec<f64>],
        tail_forming: bool,
    ) -> Result<Batch, Fault> {
        self.ask(HISTORY, |reply| Job::History {
            id,
            bars: columns(bars),
            feeds: feeds.to_vec(),
            tail_forming,
            reply,
        })
    }

    /// `feed` is this bar's row of the feed columns, then its intrabars.
    pub fn step(
        &self,
        id: InstanceId,
        bar: &Bar,
        feed: &[f64],
        closed: bool,
    ) -> Result<Stepped, Fault> {
        self.ask(TICK, |reply| Job::Step {
            id,
            bar: *bar,
            feed: feed.to_vec(),
            closed,
            reply,
        })
    }

    /// `info` as the instance's `ctx.syminfo` for the runs after it: an object keyed by the SDK's `Syminfo`, a
    /// key it lacks null.
    pub fn syminfo(&self, id: InstanceId, info: &serde_json::Value) -> Result<(), Fault> {
        self.call(TICK, id.def, "syminfo", vec![id.local.into(), info.clone()])
            .map(|_| ())
    }

    /// Each `data.product` entry's columns for the runs after it: an object of
    /// entry name to `[[column, kind], …]`, `kind` `number`, `bool` or `list`,
    /// in the order its pool rows hold them ([`PRODUCT_WIDTH`](taji_indicators::manifest::PRODUCT_WIDTH)).
    pub fn columns(&self, id: InstanceId, columns: &serde_json::Value) -> Result<(), Fault> {
        self.call(
            TICK,
            id.def,
            "columns",
            vec![id.local.into(), columns.clone()],
        )
        .map(|_| ())
    }

    pub fn drop_instance(&self, id: InstanceId) {
        let _ = self.jobs.send((0, TICK, Job::Drop(id)));
    }

    /// The definition compiled from `source` goes once no instance of it is
    /// left; a later compile of `source` compiles it afresh.
    pub fn release(&self, source: &str) {
        let _ = self.jobs.send((0, TICK, Job::Release(source.into())));
    }

    /// A [`scratch`](Self::scratch) definition goes once no instance of it is left.
    pub fn drop_def(&self, def: DefId) {
        let _ = self.jobs.send((0, TICK, Job::DropDef(def)));
    }

    #[cfg(test)]
    fn held(&self) -> usize {
        self.ask(TICK, Job::Held).unwrap()
    }

    #[cfg(test)]
    fn stalled_step(&self, stall: Duration, id: InstanceId, bar: &Bar) -> Result<Stepped, Fault> {
        self.ask(TICK, |reply| Job::Stalled {
            stall,
            id,
            bar: *bar,
            reply,
        })
    }

    pub(crate) fn suite(
        &self,
        def: DefId,
        source: &str,
        given: &serde_json::Value,
        bars: &[Bar],
        feeds: FeedsFor,
    ) -> Result<Vec<String>, String> {
        self.ask(HISTORY, |reply| Job::Suite {
            def,
            source: source.into(),
            columns: given.clone(),
            bars: columns(bars),
            feeds,
            reply,
        })
    }

    /// `def`'s manifest with its `data` under `params`: a function-form
    /// `data` evaluated over them, checked.
    pub fn bound(&self, def: DefId, params: &serde_json::Value) -> Result<Manifest, Fault> {
        self.ask(TICK, |reply| Job::Bound {
            def,
            params: params.clone(),
            reply,
        })
    }

    pub(crate) fn call(
        &self,
        budget: Duration,
        def: DefId,
        method: &'static str,
        args: Vec<serde_json::Value>,
    ) -> Result<serde_json::Value, Fault> {
        self.ask(budget, |reply| Job::Call {
            def,
            method,
            args,
            reply,
        })
    }
}

/// The manifest's output names as a JSON array.
fn outputs(manifest: &Manifest) -> String {
    let names: Vec<_> = manifest.outputs().map(|(n, _)| n).collect();
    serde_json::to_string(&names).unwrap()
}

/// The names `next` keys `colors` by, each `[name, computed]`, as a JSON array.
fn painted(manifest: &Manifest) -> String {
    serde_json::to_string(&manifest.slot_keys()).unwrap()
}

/// Each drawing kind's cap, as the SDK's `instance` takes them.
fn caps(manifest: &Manifest) -> String {
    serde_json::json!({
        "lines": manifest.max_lines,
        "labels": manifest.max_labels,
        "boxes": manifest.max_boxes,
        "polylines": manifest.max_polylines,
    })
    .to_string()
}

/// The manifest's feeds as `[[kind, name], …]`, a series' as `["bars", name,
/// depth, interval, symbol]`, an events entry's as `["events", name, fields]`,
/// a product entry's as `["product", name]`.
pub(crate) fn layout(manifest: &Manifest) -> String {
    let feeds: Vec<serde_json::Value> = manifest
        .feeds()
        .into_iter()
        .map(|f| match f {
            Feed::Source(n) => serde_json::json!(["source", n]),
            Feed::Anchor(n) => serde_json::json!(["anchor", n]),
            Feed::Bars(n, depth) => {
                let Some((
                    _,
                    Data::Bars {
                        interval, symbol, ..
                    },
                )) = manifest.data.iter().find(|(d, _)| d == n)
                else {
                    unreachable!("a feed names a declared data entry");
                };
                serde_json::json!(["bars", n, depth, interval, symbol])
            }
            Feed::Events(n, event) => serde_json::json!(["events", n, event_fields(event)]),
            Feed::Product(n) => serde_json::json!(["product", n]),
        })
        .collect();
    serde_json::Value::from(feeds).to_string()
}

/// `manifest` with `data`, its function-form `data`'s entries as JSON, checked.
pub(crate) fn with_data(manifest: &Manifest, data: &str) -> Result<Manifest, String> {
    let mut m = manifest.clone();
    m.data = serde_json::from_str(data).map_err(|e| format!("data: {e}"))?;
    m.check()?;
    Ok(m)
}

/// The manifest's feed column count.
pub(crate) fn width(manifest: &Manifest) -> usize {
    manifest.feeds().iter().map(Feed::width).sum()
}

/// `feeds` as `n` columns, each `len` long, then at most one of intrabars
/// ([`bars_width`](taji_indicators::manifest::bars_width)).
fn fed(n: usize, feeds: &[Vec<f64>], len: usize) -> Result<(), Fault> {
    if (n..=n + 1).contains(&feeds.len()) && feeds[..n].iter().all(|c| c.len() == len) {
        Ok(())
    } else {
        Err(Fault::threw(format!(
            "feeds: expected {n} columns of {len}"
        )))
    }
}

fn columns(bars: &[Bar]) -> Box<Columns> {
    let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect();
    Box::new([
        col(|b| b.time as f64),
        col(|b| b.open),
        col(|b| b.high),
        col(|b| b.low),
        col(|b| b.close),
        col(|b| b.volume),
        col(|b| b.date),
        col(|b| b.phase),
    ])
}

struct Def {
    context: v8::Global<v8::Context>,
    sdk: v8::Global<v8::Module>,
    taji: v8::Global<v8::Object>,
    def: v8::Global<v8::Value>,
    /// Its `data` at the defaults.
    manifest: Manifest,
    /// Output and painted-output counts: the width of a history or step.
    outputs: usize,
    paints: usize,
    file: String,
    /// Each live instance's feed width, its `data` under its params.
    widths: HashMap<u32, usize>,
    /// Released or dropped by its caller: it goes with its last instance.
    released: bool,
}

#[derive(Default)]
struct Defs {
    defs: HashMap<DefId, Def>,
    by_source: HashMap<String, DefId>,
    next: u32,
    /// The running job's, for its fault message.
    budget: Duration,
}

thread_local! {
    static HANDLE: OnceCell<v8::IsolateHandle> = const { OnceCell::new() };
    /// The heap callback fired during this job.
    static HEAP_HIT: Cell<bool> = const { Cell::new(false) };
    /// This job's latest array buffer allocation was refused: V8 retries a refusal after collecting,
    /// so an earlier one may have been recovered from.
    static BUFFERS_HIT: Cell<bool> = const { Cell::new(false) };
}

/// Terminates the job instead of letting V8 abort the process on OOM.
unsafe extern "C" fn near_heap_limit(_: *mut c_void, current: usize, _: usize) -> usize {
    HEAP_HIT.set(true);
    HANDLE.with(|h| h.get().map(v8::IsolateHandle::terminate_execution));
    current + HEAP_SLACK
}

/// Refused past [`BUFFERS`]: V8 collects and retries, then the script's allocation throws.
static BUFFER_ALLOCATOR: v8::RustAllocatorVtable<AtomicUsize> = v8::RustAllocatorVtable {
    allocate: allocate_zeroed,
    allocate_uninitialized,
    free: free_buffer,
    drop: drop_allocator,
};

fn buffer_layout(len: usize) -> std::alloc::Layout {
    std::alloc::Layout::from_size_align(len.max(1), 16).expect("a buffer under BUFFERS")
}

fn allocate_buffer(
    held: &AtomicUsize,
    len: usize,
    alloc: unsafe fn(std::alloc::Layout) -> *mut u8,
) -> *mut c_void {
    if held.fetch_add(len, Ordering::Relaxed).saturating_add(len) > BUFFERS {
        held.fetch_sub(len, Ordering::Relaxed);
        BUFFERS_HIT.set(true);
        return std::ptr::null_mut();
    }
    BUFFERS_HIT.set(false);
    // SAFETY: the layout's size is at least 1.
    let data = unsafe { alloc(buffer_layout(len)) };
    if data.is_null() {
        held.fetch_sub(len, Ordering::Relaxed);
    }
    data.cast()
}

unsafe extern "C" fn allocate_zeroed(held: &AtomicUsize, len: usize) -> *mut c_void {
    allocate_buffer(held, len, std::alloc::alloc_zeroed)
}

unsafe extern "C" fn allocate_uninitialized(held: &AtomicUsize, len: usize) -> *mut c_void {
    allocate_buffer(held, len, std::alloc::alloc)
}

unsafe extern "C" fn free_buffer(held: &AtomicUsize, data: *mut c_void, len: usize) {
    // SAFETY: V8 frees only what `allocate_buffer` returned, with the length it asked for.
    unsafe { std::alloc::dealloc(data.cast(), buffer_layout(len)) };
    held.fetch_sub(len, Ordering::Relaxed);
}

unsafe extern "C" fn drop_allocator(held: *const AtomicUsize) {
    // SAFETY: `held` is the `Arc::into_raw` the allocator was made with, dropped once with it.
    drop(unsafe { Arc::from_raw(held) });
}

fn reply<T: 'static>(tx: mpsc::Sender<T>, value: T) -> Box<dyn FnOnce()> {
    Box::new(move || {
        let _ = tx.send(value);
    })
}

fn run(
    jobs: mpsc::Receiver<(u64, Duration, Job)>,
    running: Running,
    handle: mpsc::Sender<(v8::IsolateHandle, Arc<ThreadCpu>)>,
) {
    // SAFETY: the handle is an `Arc` the vtable's `drop` takes back.
    let buffers =
        unsafe { v8::new_rust_allocator(Arc::into_raw(Arc::default()), &BUFFER_ALLOCATOR) };
    // Nothing in a script may park the thread: a job that blocks without computing spends no CPU budget.
    let isolate = &mut v8::Isolate::new(
        v8::CreateParams::default()
            .heap_limits(0, HEAP)
            .array_buffer_allocator(buffers)
            .allow_atomics_wait(false),
    );
    // No checkpoint ever runs, so no promise callback runs after a job returns.
    isolate.set_microtasks_policy(v8::MicrotasksPolicy::Explicit);
    HANDLE.with(|h| h.set(isolate.thread_safe_handle()).ok());
    isolate.add_near_heap_limit_callback(near_heap_limit, std::ptr::null_mut());
    let cpu = Arc::new(ThreadCpu::current());
    let _ = handle.send((isolate.thread_safe_handle(), cpu.clone()));
    let mut defs = Defs::default();
    for (seq, budget, job) in jobs {
        *running.lock().unwrap() = Some((seq, cpu.used()));
        defs.budget = budget;
        // A panic drops the job's reply sender, so its caller answers Lost and the lane goes on.
        let send = std::panic::catch_unwind(AssertUnwindSafe(|| match job {
            Job::Compile {
                file,
                source,
                shared,
                reply: tx,
            } => reply(tx, defs.compile(isolate, &file, &source, shared)),
            Job::Instance {
                def,
                params,
                reply: tx,
            } => reply(tx, defs.instance(isolate, def, &params)),
            Job::History {
                id,
                bars,
                feeds,
                tail_forming,
                reply: tx,
            } => reply(tx, defs.history(isolate, id, &bars, &feeds, tail_forming)),
            Job::Step {
                id,
                bar,
                feed,
                closed,
                reply: tx,
            } => reply(tx, defs.step(isolate, id, &bar, &feed, closed)),
            Job::Suite {
                def,
                source,
                columns,
                bars,
                feeds,
                reply: tx,
            } => reply(
                tx,
                defs.suite(isolate, def, &source, &columns, &bars, feeds),
            ),
            Job::Bound {
                def,
                params,
                reply: tx,
            } => reply(tx, defs.bound(isolate, def, &params)),
            Job::Call {
                def,
                method,
                args,
                reply: tx,
            } => reply(tx, defs.call(isolate, def, method, &args)),
            Job::Drop(id) => {
                defs.drop_instance(isolate, id);
                Box::new(|| {})
            }
            Job::Release(source) => {
                if let Some(def) = defs.by_source.remove(&source) {
                    defs.drop_def(def);
                }
                Box::new(|| {})
            }
            Job::DropDef(def) => {
                defs.drop_def(def);
                Box::new(|| {})
            }
            #[cfg(test)]
            Job::Held(tx) => reply(tx, Ok(defs.defs.len())),
            #[cfg(test)]
            Job::Stalled {
                stall,
                id,
                bar,
                reply: tx,
            } => {
                std::thread::sleep(stall);
                reply(tx, defs.step(isolate, id, &bar, &[], false))
            }
            #[cfg(test)]
            Job::Panic(tx) => {
                let _tx = tx;
                panic!("a job panicked on the lane");
            }
        }))
        .unwrap_or_else(|_| Box::new(|| {}));
        {
            let mut running = running.lock().unwrap();
            *running = None;
            // A terminate that lost the race with the job's end must not reach the next job.
            isolate.cancel_terminate_execution();
        }
        if HEAP_HIT.take() {
            isolate.low_memory_notification();
            // Back to HEAP from the slack the callback granted.
            isolate.remove_near_heap_limit_callback(near_heap_limit, HEAP);
            isolate.add_near_heap_limit_callback(near_heap_limit, std::ptr::null_mut());
        }
        BUFFERS_HIT.set(false);
        send();
    }
}

/// Enters `$def`'s context under a TryCatch `$tc`, with its `__taji` as `$taji`.
macro_rules! enter {
    ($isolate:expr, $def:expr, $tc:ident, $taji:ident) => {
        v8::scope!(let hs, $isolate);
        let context = v8::Local::new(hs, &$def.context);
        let cs = &mut v8::ContextScope::new(hs, context);
        v8::tc_scope!(let $tc, cs);
        let $taji = v8::Local::new($tc, &$def.taji);
    };
}

/// The fault of `$tc`'s failed call into `$taji`.
macro_rules! fault {
    ($defs:expr, $tc:ident, $taji:expr, $file:expr) => {
        $defs.fault(
            $tc,
            $tc.has_terminated(),
            $tc.exception(),
            $tc.message(),
            $taji,
            $file,
        )
    };
}

impl Defs {
    fn def(&self, id: DefId) -> Result<&Def, Fault> {
        self.defs
            .get(&id)
            .ok_or_else(|| Fault::threw(format!("no definition {}", id.0)))
    }

    fn compile(
        &mut self,
        isolate: &mut v8::Isolate,
        file: &str,
        source: &str,
        shared: bool,
    ) -> Result<Compiled, Vec<Diagnostic>> {
        if let Some(&def) = self.by_source.get(source).filter(|_| shared) {
            let manifest = self.defs[&def].manifest.clone();
            return Ok(Compiled { def, manifest });
        }
        let js = strip(file, source)?;
        v8::scope!(let hs, isolate);
        let context = v8::Context::new(hs, Default::default());
        let cs = &mut v8::ContextScope::new(hs, context);
        v8::tc_scope!(let tc, cs);

        let sdk_js = strip(SDK, SDK_SOURCE).expect("the SDK strips");
        let sdk = module(tc, SDK, &sdk_js);
        let sdk_ok = sdk.is_some_and(|m| {
            m.instantiate_module(tc, resolve) == Some(true)
                && m.evaluate(tc).is_some()
                && m.get_status() == v8::ModuleStatus::Evaluated
        });
        let taji = global(tc, "__taji").and_then(|v| v8::Local::<v8::Object>::try_from(v).ok());
        let loaded = taji.is_some() && hide_loader(tc).is_some() && load_wasm(tc);
        let (true, Some(sdk), Some(taji), true) = (sdk_ok, sdk, taji, loaded) else {
            if tc.has_terminated() {
                return Err(refused(guarded(tc, self.budget, None).message));
            }
            let t = thrown(tc, tc.exception(), tc.message(), SDK);
            return Err(refused(format!("the SDK failed to boot: {}", t.message)));
        };

        let budget = self.budget;
        let failed = |tc: &v8::PinScope, terminated: bool, exception, message| {
            if terminated {
                refused(guarded(tc, budget, None).message)
            } else {
                diagnostics(tc, exception, message, file)
            }
        };
        let Some(m) = module(tc, file, &js) else {
            return Err(failed(
                tc,
                tc.has_terminated(),
                tc.exception(),
                tc.message(),
            ));
        };
        SDK_MODULE.set(Some(v8::Global::new(tc, sdk)));
        let linked = m.instantiate_module(tc, resolve);
        SDK_MODULE.set(None);
        if linked != Some(true) || m.evaluate(tc).is_none() {
            return Err(failed(
                tc,
                tc.has_terminated(),
                tc.exception(),
                tc.message(),
            ));
        }
        if m.get_status() == v8::ModuleStatus::Errored {
            return Err(failed(
                tc,
                tc.has_terminated(),
                Some(m.get_exception()),
                None,
            ));
        }
        let key = v8::String::new(tc, "default").unwrap();
        let def = v8::Local::<v8::Object>::try_from(m.get_module_namespace())
            .ok()
            .and_then(|ns| ns.get(tc, key.into()))
            .unwrap_or_else(|| v8::undefined(tc).into());
        let Some(manifest) = call(tc, taji, "manifest", &[def]) else {
            return Err(diagnostics(tc, tc.exception(), tc.message(), file));
        };
        if !manifest.is_string() {
            return Err(refused("default export: indicator({…})".into()));
        }
        let mut manifest: Manifest = serde_json::from_str(&manifest.to_rust_string_lossy(tc))
            .map_err(|e| refused(format!("manifest: {e}")))?;
        if manifest.computed {
            let defaults = manifest
                .params(&serde_json::Value::Null)
                .map_err(|e| refused(format!("params: {e}")))?;
            let defaults = v8::String::new(tc, &defaults.to_string()).unwrap();
            let Some(data) = call(tc, taji, "data", &[def, defaults.into()]) else {
                return Err(failed(
                    tc,
                    tc.has_terminated(),
                    tc.exception(),
                    tc.message(),
                ));
            };
            manifest = with_data(&manifest, &data.to_rust_string_lossy(tc)).map_err(refused)?;
        }
        manifest.check().map_err(refused)?;

        let id = DefId(self.next);
        self.next += 1;
        self.defs.insert(
            id,
            Def {
                context: v8::Global::new(tc, context),
                sdk: v8::Global::new(tc, sdk),
                taji: v8::Global::new(tc, taji),
                def: v8::Global::new(tc, def),
                outputs: manifest.outputs().count(),
                paints: manifest.slot_keys().len(),
                manifest: manifest.clone(),
                file: file.into(),
                widths: HashMap::new(),
                released: false,
            },
        );
        if shared {
            self.by_source.insert(source.into(), id);
        }
        Ok(Compiled { def: id, manifest })
    }

    /// Forgets `id`'s live instances: a terminated job reloaded the `ta` module that held their state, which the
    /// termination may have cut mid-update, so each faults and is set up again.
    fn clear_instances(&mut self, id: DefId) {
        if let Some(d) = self.defs.get_mut(&id) {
            d.widths.clear();
            if d.released {
                self.defs.remove(&id);
            }
        }
    }

    /// `r`, `id`'s instances cleared where a guard terminated the job.
    fn finish<T>(&mut self, id: DefId, r: Result<T, Fault>) -> Result<T, Fault> {
        if matches!(&r, Err(f) if f.kind != FaultKind::Threw) {
            self.clear_instances(id);
        }
        r
    }

    fn bound(
        &mut self,
        isolate: &mut v8::Isolate,
        id: DefId,
        params: &serde_json::Value,
    ) -> Result<Manifest, Fault> {
        let d = self.def(id)?;
        if !d.manifest.computed {
            return Ok(d.manifest.clone());
        }
        let params = d.manifest.params(params).map_err(Fault::threw)?;
        let r = {
            enter!(isolate, d, tc, taji);
            let def = v8::Local::new(tc, &d.def);
            let params = v8::String::new(tc, &params.to_string()).unwrap();
            match call(tc, taji, "data", &[def, params.into()]) {
                Some(data) => {
                    with_data(&d.manifest, &data.to_rust_string_lossy(tc)).map_err(Fault::threw)
                }
                None => Err(fault!(self, tc, taji, &d.file)),
            }
        };
        self.finish(id, r)
    }

    fn instance(
        &mut self,
        isolate: &mut v8::Isolate,
        id: DefId,
        params: &serde_json::Value,
    ) -> Result<InstanceId, Fault> {
        let manifest = self.bound(isolate, id, params)?;
        let d = self.def(id)?;
        let params = d.manifest.params(params).map_err(Fault::threw)?;
        let local = {
            enter!(isolate, d, tc, taji);
            let def = v8::Local::new(tc, &d.def);
            let params = v8::String::new(tc, &params.to_string()).unwrap();
            let outs = v8::String::new(tc, &outputs(&d.manifest)).unwrap();
            let feeds = v8::String::new(tc, &layout(&manifest)).unwrap();
            let paints = v8::String::new(tc, &painted(&d.manifest)).unwrap();
            let caps = v8::String::new(tc, &caps(&d.manifest)).unwrap();
            match call(
                tc,
                taji,
                "instance",
                &[
                    def,
                    params.into(),
                    outs.into(),
                    feeds.into(),
                    paints.into(),
                    caps.into(),
                ],
            ) {
                Some(local) if local.is_uint32() => Ok(local.uint32_value(tc).unwrap_or_default()),
                Some(_) => Err(Fault::threw("instance: not an id".into())),
                None => Err(fault!(self, tc, taji, &d.file)),
            }
        };
        let local = self.finish(id, local)?;
        if let Some(d) = self.defs.get_mut(&id) {
            d.widths.insert(local, width(&manifest));
        }
        Ok(InstanceId { def: id, local })
    }

    /// The feed width of instance `id`, its `data` under its params.
    fn width(&self, id: InstanceId) -> Result<usize, Fault> {
        self.def(id.def)?
            .widths
            .get(&id.local)
            .copied()
            .ok_or_else(|| Fault::threw(format!("no instance {}", id.local)))
    }

    fn history(
        &mut self,
        isolate: &mut v8::Isolate,
        id: InstanceId,
        bars: &Columns,
        feeds: &[Vec<f64>],
        tail_forming: bool,
    ) -> Result<Batch, Fault> {
        fed(self.width(id)?, feeds, bars[0].len())?;
        let d = self.def(id.def)?;
        let r = {
            enter!(isolate, d, tc, taji);
            let local = v8::Number::new(tc, id.local.into()).into();
            let mut args = vec![local];
            args.extend(bars.iter().map(|c| f64_array(tc, c)));
            args.push(f64_arrays(tc, feeds));
            args.push(v8::Boolean::new(tc, tail_forming).into());
            match call(tc, taji, "history", &args) {
                None => Err(fault!(self, tc, taji, &d.file)),
                Some(cols) => match drawings(tc, taji, local) {
                    None if tc.has_terminated() => Err(fault!(self, tc, taji, &d.file)),
                    None => Err(Fault::threw("history: no drawings".into())),
                    Some(drawings) => {
                        let (outputs, n) = (d.outputs, bars[0].len());
                        let width = outputs + d.paints;
                        let cols = v8::Local::<v8::Array>::try_from(cols)
                            .ok()
                            .filter(|c| c.length() as usize == width)
                            .and_then(|c| {
                                (0..c.length())
                                    .map(|i| {
                                        read_f64s(c.get_index(tc, i)?).filter(|col| col.len() == n)
                                    })
                                    .collect::<Option<Vec<_>>>()
                            });
                        match cols {
                            Some(mut values) => {
                                let paints = values.split_off(outputs);
                                Ok(Batch {
                                    values,
                                    paints,
                                    drawings,
                                    repaints: repaints(tc, taji, local),
                                })
                            }
                            None => Err(Fault::threw(format!(
                                "history: not {width} columns of {n} numbers"
                            ))),
                        }
                    }
                },
            }
        };
        self.finish(id.def, r)
    }

    fn step(
        &mut self,
        isolate: &mut v8::Isolate,
        id: InstanceId,
        bar: &Bar,
        feed: &[f64],
        closed: bool,
    ) -> Result<Stepped, Fault> {
        let n = self.width(id)?;
        if feed.len() < n {
            return Err(Fault::threw(format!("feeds: expected {n} columns of 1")));
        }
        let d = self.def(id.def)?;
        let r = {
            enter!(isolate, d, tc, taji);
            let local = v8::Number::new(tc, id.local.into()).into();
            let mut args: Vec<v8::Local<v8::Value>> = [
                f64::from(id.local),
                bar.time as f64,
                bar.open,
                bar.high,
                bar.low,
                bar.close,
                bar.volume,
                bar.date,
                bar.phase,
            ]
            .iter()
            .map(|&x| v8::Number::new(tc, x).into())
            .collect();
            args.push(f64_array(tc, feed));
            args.push(v8::Boolean::new(tc, closed).into());
            match call(tc, taji, "step", &args) {
                None => Err(fault!(self, tc, taji, &d.file)),
                Some(row) => {
                    let outputs = d.outputs;
                    let width = outputs + d.paints;
                    match read_f64s(row).filter(|r| r.len() == width) {
                        Some(mut values) => {
                            let paints = values.split_off(outputs);
                            let drawn = drawings(tc, taji, local);
                            if tc.has_terminated() {
                                Err(fault!(self, tc, taji, &d.file))
                            } else {
                                Ok(Stepped {
                                    values,
                                    paints,
                                    drawings: drawn,
                                    repaints: repaints(tc, taji, local),
                                })
                            }
                        }
                        None => Err(Fault::threw(format!("step: not a row of {width} numbers"))),
                    }
                }
            }
        };
        self.finish(id.def, r)
    }

    fn suite(
        &mut self,
        isolate: &mut v8::Isolate,
        id: DefId,
        source: &str,
        columns: &serde_json::Value,
        bars: &Columns,
        feeds: FeedsFor,
    ) -> Result<Vec<String>, String> {
        let shown = |d: Vec<Diagnostic>| {
            d.iter()
                .map(|d| match d.line {
                    0 => d.message.clone(),
                    l => format!("{l}:{}: {}", d.column, d.message),
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let d = self.def(id).map_err(|f| f.message)?;
        let js = strip(TESTS, source).map_err(shown)?;
        let defaults = d.manifest.params(&serde_json::Value::Null)?.to_string();
        let budget = self.budget;
        let mut poisoned = false;
        let result = {
            enter!(isolate, d, tc, taji);
            let mut failed = |tc: &v8::PinScope, terminated: bool, exception, message| {
                if terminated {
                    poisoned = true;
                    let msg = guarded(tc, budget, None).message;
                    let _ = load_wasm(tc);
                    msg
                } else {
                    shown(diagnostics(tc, exception, message, TESTS))
                }
            };
            if let Some(m) = module(tc, TESTS, &js) {
                SDK_MODULE.set(Some(d.sdk.clone()));
                let linked = m.instantiate_module(tc, resolve);
                SDK_MODULE.set(None);
                if linked != Some(true) || m.evaluate(tc).is_none() {
                    Err(failed(
                        tc,
                        tc.has_terminated(),
                        tc.exception(),
                        tc.message(),
                    ))
                } else if m.get_status() == v8::ModuleStatus::Errored {
                    Err(failed(
                        tc,
                        tc.has_terminated(),
                        Some(m.get_exception()),
                        None,
                    ))
                } else {
                    let namespace: v8::Local<v8::Object> =
                        m.get_module_namespace().try_into().unwrap();
                    let key = v8::String::new(tc, "default").unwrap();
                    let tests = namespace
                        .get(tc, key.into())
                        .unwrap_or_else(|| v8::undefined(tc).into());
                    FEEDS_FOR.replace(Some(feeds));
                    let feeds_for = v8::Function::new(tc, feeds_for).unwrap();
                    let mut args = vec![
                        v8::Local::new(tc, &d.def),
                        tests,
                        v8::String::new(tc, &defaults).unwrap().into(),
                        v8::String::new(tc, &outputs(&d.manifest)).unwrap().into(),
                        v8::String::new(tc, &layout(&d.manifest)).unwrap().into(),
                        v8::String::new(tc, &painted(&d.manifest)).unwrap().into(),
                        v8::String::new(tc, &caps(&d.manifest)).unwrap().into(),
                        v8::String::new(tc, &columns.to_string()).unwrap().into(),
                        feeds_for.into(),
                    ];
                    args.extend(bars.iter().map(|c| f64_array(tc, c)));
                    let names = call(tc, taji, "suite", &args)
                        .and_then(|v| v8::json::stringify(tc, v))
                        .map(|j| {
                            serde_json::from_str(&j.to_rust_string_lossy(tc)).unwrap_or_default()
                        });
                    match names {
                        Some(names) => Ok(names),
                        None => Err(failed(
                            tc,
                            tc.has_terminated(),
                            tc.exception(),
                            tc.message(),
                        )),
                    }
                }
            } else {
                Err(failed(
                    tc,
                    tc.has_terminated(),
                    tc.exception(),
                    tc.message(),
                ))
            }
        };
        if poisoned {
            self.clear_instances(id);
        }
        result
    }

    fn call(
        &mut self,
        isolate: &mut v8::Isolate,
        id: DefId,
        method: &str,
        args: &[serde_json::Value],
    ) -> Result<serde_json::Value, Fault> {
        let d = self.def(id)?;
        let r = {
            enter!(isolate, d, tc, taji);
            let args: Vec<v8::Local<v8::Value>> = args
                .iter()
                .map(|a| {
                    let json = v8::String::new(tc, &a.to_string()).unwrap();
                    v8::json::parse(tc, json).unwrap()
                })
                .collect();
            match call(tc, taji, method, &args) {
                None => Err(fault!(self, tc, taji, &d.file)),
                Some(r) if r.is_undefined() => Ok(serde_json::Value::Null),
                Some(r) => Ok(v8::json::stringify(tc, r)
                    .and_then(|j| serde_json::from_str(&j.to_rust_string_lossy(tc)).ok())
                    .unwrap_or_default()),
            }
        };
        self.finish(id, r)
    }

    /// `terminated` is the TryCatch's: a guard stopped the job.
    fn fault(
        &self,
        tc: &v8::PinScope,
        terminated: bool,
        exception: Option<v8::Local<v8::Value>>,
        message: Option<v8::Local<v8::Message>>,
        taji: v8::Local<v8::Object>,
        file: &str,
    ) -> Fault {
        // A refused buffer's RangeError is a Memory fault, as a heap past its limit is.
        if terminated || BUFFERS_HIT.get() {
            let fault = guarded(tc, self.budget, Some(taji));
            let _ = load_wasm(tc);
            return fault;
        }
        let t = thrown(tc, exception, message, file);
        Fault {
            kind: FaultKind::Threw,
            message: t.message,
            at: at(tc, taji),
            line: t.line,
            column: t.column,
        }
    }

    fn drop_instance(&mut self, isolate: &mut v8::Isolate, id: InstanceId) {
        let Some(d) = self.defs.get_mut(&id.def) else {
            return;
        };
        d.widths.remove(&id.local);
        let gone = d.released && d.widths.is_empty();
        {
            let d = &*d;
            enter!(isolate, d, tc, taji);
            let local = v8::Number::new(tc, id.local.into()).into();
            let _ = call(tc, taji, "drop", &[local]);
        }
        if gone {
            self.defs.remove(&id.def);
        }
    }

    /// Dropped now with no live instance, else with its last.
    fn drop_def(&mut self, id: DefId) {
        let Some(d) = self.defs.get_mut(&id) else {
            return;
        };
        if d.widths.is_empty() {
            self.defs.remove(&id);
        } else {
            d.released = true;
        }
    }
}

thread_local! {
    /// The loaded test module's fixture feeds, for its `t.run`.
    static FEEDS_FOR: RefCell<Option<FeedsFor>> = const { RefCell::new(None) };
    /// The context's SDK module while its script instantiates.
    static SDK_MODULE: RefCell<Option<v8::Global<v8::Module>>> = const { RefCell::new(None) };
}

fn resolve<'s>(
    context: v8::Local<'s, v8::Context>,
    specifier: v8::Local<'s, v8::String>,
    _attributes: v8::Local<'s, v8::FixedArray>,
    _referrer: v8::Local<'s, v8::Module>,
) -> Option<v8::Local<'s, v8::Module>> {
    v8::callback_scope!(unsafe scope, context);
    if specifier.to_rust_string_lossy(scope) == SDK
        && let Some(m) = SDK_MODULE.with_borrow(|m| m.as_ref().map(|g| v8::Local::new(scope, g)))
    {
        return Some(m);
    }
    let message = v8::String::new(scope, "import: only @taji/indicators").unwrap();
    scope.throw_exception(message.into());
    None
}

/// `t.run`'s feeds: the JSON params and a function-form `data`'s entries
/// (else null) in, `[layout, ...columns]` of the fixture out, or a thrown Error.
fn feeds_for(
    scope: &mut v8::PinScope,
    args: v8::FunctionCallbackArguments,
    mut rv: v8::ReturnValue,
) {
    let params = args.get(0).to_rust_string_lossy(scope);
    let data = args.get(1);
    let data = data.is_string().then(|| data.to_rust_string_lossy(scope));
    let result = FEEDS_FOR.with_borrow(|f| match (f, serde_json::from_str(&params)) {
        (Some(f), Ok(params)) => f(&params, data.as_deref()),
        _ => Err("run: no fixture".into()),
    });
    match result {
        Ok((layout, cols)) => {
            let mut out = vec![v8::String::new(scope, &layout).unwrap().into()];
            out.extend(cols.iter().map(|c| f64_array(scope, c)));
            rv.set(v8::Array::new_with_elements(scope, &out).into());
        }
        Err(message) => {
            let message = v8::String::new(scope, &message).unwrap();
            let error = v8::Exception::error(scope, message);
            scope.throw_exception(error);
        }
    }
}

fn module<'s>(
    scope: &v8::PinScope<'s, '_>,
    file: &str,
    js: &str,
) -> Option<v8::Local<'s, v8::Module>> {
    let name = v8::String::new(scope, file)?;
    let code = v8::String::new(scope, js)?;
    let origin = v8::ScriptOrigin::new(
        scope,
        name.into(),
        0,
        0,
        false,
        0,
        None,
        false,
        false,
        true,
        None,
    );
    let mut source = v8::script_compiler::Source::new(code, Some(&origin));
    v8::script_compiler::compile_module(scope, &mut source)
}

fn global<'s>(scope: &v8::PinScope<'s, '_>, name: &str) -> Option<v8::Local<'s, v8::Value>> {
    let key = v8::String::new(scope, name)?;
    scope
        .get_current_context()
        .global(scope)
        .get(scope, key.into())
}

fn call<'s>(
    scope: &v8::PinScope<'s, '_>,
    taji: v8::Local<'s, v8::Object>,
    name: &str,
    args: &[v8::Local<'s, v8::Value>],
) -> Option<v8::Local<'s, v8::Value>> {
    let key = v8::String::new(scope, name)?;
    let f: v8::Local<v8::Function> = taji.get(scope, key.into())?.try_into().ok()?;
    f.call(scope, taji.into(), args)
}

fn loader_key<'s>(scope: &v8::PinScope<'s, '_>) -> v8::Local<'s, v8::Private> {
    let name = v8::String::new(scope, "taji#load");
    v8::Private::for_api(scope, name)
}

/// Moves the SDK's `__taji_load` off the global, before any script evaluates: a script handing it
/// bytes would get wasm memory the lane's allocator never counts.
fn hide_loader(scope: &v8::PinScope) -> Option<()> {
    let global = scope.get_current_context().global(scope);
    let key = v8::String::new(scope, "__taji_load")?.into();
    let load = global.get(scope, key)?;
    global.delete(scope, key)?.then_some(())?;
    global
        .set_private(scope, loader_key(scope), load)?
        .then_some(())
}

/// Instantiates a fresh `ta` wasm module in the current context and discards its prior instances.
fn load_wasm(scope: &v8::PinScope) -> bool {
    let global = scope.get_current_context().global(scope);
    let wasm = v8::ArrayBuffer::with_backing_store(
        scope,
        &v8::ArrayBuffer::new_backing_store_from_vec(TA_WASM.to_vec()).make_shared(),
    );
    let load = global
        .get_private(scope, loader_key(scope))
        .and_then(|f| v8::Local::<v8::Function>::try_from(f).ok());
    load.zip(v8::Uint8Array::new(scope, wasm, 0, TA_WASM.len()))
        .and_then(|(f, w)| f.call(scope, global.into(), &[w.into()]))
        .is_some()
}

/// Instance `local`'s `drawings` JSON when it moved since the last ask.
fn drawings(
    scope: &v8::PinScope,
    taji: v8::Local<v8::Object>,
    local: v8::Local<v8::Value>,
) -> Option<String> {
    call(scope, taji, "drawings", &[local])
        .filter(|v| v.is_string())
        .map(|v| v.to_rust_string_lossy(scope))
}

fn repaints(
    scope: &v8::PinScope,
    taji: v8::Local<v8::Object>,
    local: v8::Local<v8::Value>,
) -> bool {
    call(scope, taji, "repaints", &[local]).is_some_and(|v| v.is_true())
}

/// The kernel's input, outside [`BUFFERS`]: `ArrayBuffer::new` aborts the process when the
/// allocator refuses.
struct F64s(Box<[f64]>);

impl AsMut<[u8]> for F64s {
    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: an f64 is 8 bytes with no padding, and any byte is a valid u8.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * 8) }
    }
}

/// A copy in a fresh backing store.
fn f64_array<'s>(scope: &v8::PinScope<'s, '_>, xs: &[f64]) -> v8::Local<'s, v8::Value> {
    let store = v8::ArrayBuffer::new_backing_store_from_bytes(Box::new(F64s(xs.into())));
    let buf = v8::ArrayBuffer::with_backing_store(scope, &store.make_shared());
    v8::Float64Array::new(scope, buf, 0, xs.len())
        .unwrap()
        .into()
}

fn f64_arrays<'s>(scope: &v8::PinScope<'s, '_>, cols: &[Vec<f64>]) -> v8::Local<'s, v8::Value> {
    let cols: Vec<_> = cols.iter().map(|c| f64_array(scope, c)).collect();
    v8::Array::new_with_elements(scope, &cols).into()
}

fn read_f64s(v: v8::Local<v8::Value>) -> Option<Vec<f64>> {
    let view = v8::Local::<v8::Float64Array>::try_from(v).ok()?;
    let mut bytes = vec![0; view.byte_length()];
    view.copy_contents(&mut bytes);
    let mut out = Vec::with_capacity(bytes.len() / 8);
    for c in bytes.as_chunks::<8>().0 {
        out.push(f64::from_ne_bytes(*c));
    }
    Some(out)
}

struct Thrown {
    message: String,
    line: Option<u32>,
    column: Option<u32>,
}

fn thrown(
    scope: &v8::PinScope,
    exception: Option<v8::Local<v8::Value>>,
    message: Option<v8::Local<v8::Message>>,
    file: &str,
) -> Thrown {
    let message = message.or_else(|| exception.map(|e| v8::Exception::create_message(scope, e)));
    let Some(message) = message else {
        return Thrown {
            message: "unknown error".into(),
            line: None,
            column: None,
        };
    };
    let text = message.get(scope).to_rust_string_lossy(scope);
    let text = text.strip_prefix("Uncaught ").unwrap_or(&text).to_owned();
    let ours = message
        .get_script_resource_name(scope)
        .is_some_and(|n| n.to_rust_string_lossy(scope) == file);
    Thrown {
        message: text,
        line: ours
            .then(|| message.get_line_number(scope))
            .flatten()
            .map(|l| l as u32),
        column: ours.then(|| message.get_start_column() as u32 + 1),
    }
}

fn diagnostics(
    scope: &v8::PinScope,
    exception: Option<v8::Local<v8::Value>>,
    message: Option<v8::Local<v8::Message>>,
    file: &str,
) -> Vec<Diagnostic> {
    let t = thrown(scope, exception, message, file);
    vec![Diagnostic {
        line: t.line.unwrap_or(0),
        column: t.column.unwrap_or(0),
        message: t.message,
    }]
}

fn refused(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        line: 0,
        column: 0,
        message,
    }]
}

fn at(scope: &v8::PinScope, taji: v8::Local<v8::Object>) -> Option<i64> {
    let key = v8::String::new(scope, "at").unwrap();
    taji.get(scope, key.into())
        .filter(|v| v.is_number())
        .and_then(|v| v.integer_value(scope))
}

/// A terminated or refused job's Budget or Memory fault, cancelling any termination before
/// anything else touches the isolate.
fn guarded(scope: &v8::PinScope, budget: Duration, taji: Option<v8::Local<v8::Object>>) -> Fault {
    scope.cancel_terminate_execution();
    // A refused buffer's last-resort collection also calls the heap callback.
    let (kind, message) = if BUFFERS_HIT.get() {
        (
            FaultKind::Memory,
            format!("array buffers past {} MB", BUFFERS >> 20),
        )
    } else if HEAP_HIT.get() {
        (FaultKind::Memory, format!("heap past {} MB", HEAP >> 20))
    } else {
        (
            FaultKind::Budget,
            format!("ran past {} ms", budget.as_millis()),
        )
    };
    Fault {
        kind,
        message,
        at: taji.and_then(|t| at(scope, t)),
        line: None,
        column: None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::check::fixture;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use taji_indicators::stream::{Rsi, Sma};
    use taji_indicators::ta::CrossOver;

    const RSI: &str = include_str!("../examples/rsi.ts");
    const CROSS: &str = include_str!("../examples/rsi_ma_cross.ts");
    const DIALOG: &str = include_str!("../examples/dialog_inputs.ts");
    const ANCHORED_VWAP: &str = include_str!("../examples/anchored_vwap.ts");

    fn same(a: f64, b: f64) -> bool {
        a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
    }

    fn assert_bitwise(got: &[f64], want: &[f64], what: &str) {
        assert_eq!(got.len(), want.len(), "{what}: length");
        for (i, (&g, &w)) in got.iter().zip(want).enumerate() {
            assert!(same(g, w), "{what} row {i}: got {g}, want {w}");
        }
    }

    fn rust_rsi(bars: &[Bar]) -> Vec<Vec<f64>> {
        let mut rsi = Rsi::new(14);
        vec![bars.iter().map(|b| rsi.next(b.close)).collect()]
    }

    fn rust_cross(bars: &[Bar]) -> Vec<Vec<f64>> {
        let (mut rsi, mut ma, mut up) = (Rsi::new(14), Sma::new(9), CrossOver::new());
        let mut cols = vec![Vec::new(), Vec::new(), Vec::new()];
        for b in bars {
            let r = rsi.next(b.close);
            let m = ma.next(r);
            cols[0].push(r);
            cols[1].push(m);
            cols[2].push(if up.next(r, m) { r } else { f64::NAN });
        }
        cols
    }

    fn full(source: &str, bars: &[Bar]) -> Vec<Vec<f64>> {
        let lane = Lane::shared();
        let def = lane.compile("a.ts", source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let cols = lane.history(id, bars, &[], false).unwrap().values;
        lane.drop_instance(id);
        cols
    }

    /// History to n−10, then three ticks and a close for each of the last ten
    /// bars. Each tick equals a fresh history ending in it as the forming tail.
    fn replay(source: &str, bars: &[Bar], want: &[Vec<f64>]) {
        let lane = Lane::shared();
        let def = lane.compile("a.ts", source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fresh = lane.instance(def, &Value::Null).unwrap();
        let n = bars.len();
        let head = lane
            .history(id, &bars[..n - 10], &[], false)
            .unwrap()
            .values;
        for (k, col) in head.iter().enumerate() {
            assert_bitwise(col, &want[k][..n - 10], "history");
        }
        for (i, bar) in bars.iter().enumerate().skip(n - 10) {
            for f in [0.25, 1.5, -0.5] {
                let close = bar.open + (bar.close - bar.open) * f;
                let tick = Bar {
                    close,
                    high: bar.high.max(close),
                    low: bar.low.min(close),
                    ..*bar
                };
                let got = lane.step(id, &tick, &[], false).unwrap().values;
                let mut prefix = bars[..i].to_vec();
                prefix.push(tick);
                let cols = lane.history(fresh, &prefix, &[], true).unwrap().values;
                for (k, &x) in got.iter().enumerate() {
                    let w = cols[k][i];
                    assert!(same(x, w), "tick {i} col {k}: got {x}, want {w}");
                }
            }
            let row = lane.step(id, bar, &[], true).unwrap().values;
            for (k, &x) in row.iter().enumerate() {
                assert!(
                    same(x, want[k][i]),
                    "close {i} col {k}: got {x}, want {}",
                    want[k][i]
                );
            }
        }
        lane.drop_instance(id);
        lane.drop_instance(fresh);
    }

    #[test]
    fn ticks_then_close_equal_the_close() {
        let bars = fixture();
        replay(RSI, bars, &full(RSI, bars));
    }

    #[test]
    fn rsi_ma_cross_is_rsi_sma_crossover() {
        let bars = fixture();
        let want = rust_cross(bars);
        let got = full(CROSS, bars);
        for (k, col) in got.iter().enumerate() {
            assert_bitwise(col, &want[k], "rsi_ma_cross");
        }
        assert!(want[2].iter().any(|x| !x.is_nan()), "no cross in the bars");
        replay(CROSS, bars, &want);
    }

    #[test]
    fn a_throw_faults_at_its_bar_and_line() {
        let src = "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({\n\
  name: \"boom\", pane: \"own\", plots: { v: plot.line() },\n\
  setup: () => ({}),\n\
  next(bar) {\n\
    const x: any = bar.time >= 1705680000 ? undefined : {};\n\
    return { v: x.y };\n\
  },\n\
});\n";
        let lane = Lane::shared();
        let bars = fixture();
        let def = lane.compile("boom.ts", src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, bars, &[], false).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Threw);
        assert_eq!(fault.at, Some(1_705_680_000));
        assert_eq!(fault.line, Some(7));
        assert_eq!(fault.column, Some(15), "{fault:?}");
        assert!(fault.message.starts_with("TypeError"), "{fault:?}");
        let shown = fault.to_string();
        assert!(
            shown.starts_with("threw at 2024-01-19T16:00:00Z: TypeError"),
            "{shown}"
        );
        assert!(shown.ends_with("(line 7:15)"), "{shown}");
        lane.drop_instance(id);

        assert_bitwise(&full(RSI, bars)[0], &rust_rsi(bars)[0], "rsi after a fault");
    }

    fn refused(src: &str) -> Diagnostic {
        let mut d = Lane::shared().compile("bad.ts", src).unwrap_err();
        assert_eq!(d.len(), 1, "{d:?}");
        d.remove(0)
    }

    #[test]
    fn compile_refusals() {
        let d = refused("const a = 1;\nexport default indicator({ name: \"x\", ;\n");
        assert_eq!((d.line, d.column), (2, 39), "{d:?}");

        let d = refused("import fs from \"node:fs\";\nexport default 1;\n");
        assert_eq!(d.message, "import: only @taji/indicators");

        let d = refused("export default { name: \"x\", pane: \"own\", plots: {} };\n");
        assert_eq!(
            (d.line, d.message.as_str()),
            (0, "default export: indicator({…})")
        );

        let d = refused(
            "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"\", pane: \"own\", plots: { v: plot.line() }, setup: () => ({}), next: () => ({}) });\n",
        );
        assert_eq!(d.line, 0);
        assert!(d.message.contains("name"), "{d:?}");
    }

    #[test]
    fn state_holding_a_function_faults() {
        let src = "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"f\", pane: \"own\", plots: { v: plot.line() }, setup: () => ({ f: () => 1 }), next: () => ({ v: 1 }) });\n";
        let lane = Lane::shared();
        let def = lane.compile("f.ts", src).unwrap().def;
        let fault = lane.instance(def, &Value::Null).unwrap_err();
        assert_eq!((fault.kind, fault.at), (FaultKind::Threw, None));
        assert!(
            fault.message.contains("state holds a function"),
            "{fault:?}"
        );
        assert!(fault.to_string().starts_with("threw in setup: "), "{fault}");
    }

    /// `body` as `next`'s, `setup` as setup's, `top` at module level.
    fn script(top: &str, setup: &str, body: &str) -> String {
        format!(
            "import {{ indicator, plot }} from \"@taji/indicators\";\n{top}\n\
export default indicator({{ name: \"g\", pane: \"own\", plots: {{ v: plot.line() }},\n\
  setup: () => {{ {setup} return {{}}; }},\n\
  next(bar, s, {{ ctx }}) {{ {body} return {{ v: bar.close }}; }} }});\n"
        )
    }

    #[test]
    fn ctx_syminfo_is_what_the_host_handed_over_else_null() {
        let lane = Lane::start();
        let bars = fixture()[..20].to_vec();
        let source = "import { indicator, plot, series } from \"@taji/indicators\";\n\
export default indicator({ name: \"g\", pane: \"own\",\n\
  plots: { tick: plot.line(), point: plot.line(), id: plot.line(), type: plot.line(), pad: plot.line() },\n\
  setup: () => ({}),\n\
  next(bar, s, { ctx }) {\n\
    const i = ctx.syminfo;\n\
    if (!Object.isFrozen(i)) throw new Error(\"syminfo is not frozen\");\n\
    return { tick: i.mintick ?? -1, point: i.pointvalue ?? -1, id: i.tickerid === null ? -1 : i.tickerid.length,\n\
      type: i.type === null ? -1 : i.type.length, pad: series.tostring(1.5, \"mintick\").length };\n\
  } });\n";
        let def = lane.compile("s.ts", source).unwrap().def;
        let run = |info: Option<Value>| {
            let id = lane.instance(def, &Value::Null).unwrap();
            if let Some(info) = info {
                lane.syminfo(id, &info).unwrap();
            }
            let cols = lane.history(id, &bars, &[], false).unwrap().values;
            lane.drop_instance(id);
            cols.iter().map(|c| c[19]).collect::<Vec<_>>()
        };
        assert_eq!(run(None), [-1.0, -1.0, -1.0, -1.0, 4.0]);
        let es = serde_json::json!({"tickerid": "ES", "mintick": 0.25, "pointvalue": 50, "type": "futures"});
        assert_eq!(run(Some(es)), [0.25, 50.0, 2.0, 7.0, 4.0]);
        let whole = serde_json::json!({"tickerid": "X", "mintick": 1});
        assert_eq!(run(Some(whole)), [1.0, -1.0, 1.0, -1.0, 1.0]);
    }

    #[test]
    fn a_spin_in_next_is_a_budget_fault_and_the_lane_goes_on() {
        let lane = Lane::start();
        let bars = fixture();
        let def = lane
            .compile("spin.ts", &script("", "", "while (true) {}"))
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let start = lane.cpu.used();
        let fault = lane.history(id, bars, &[], false).unwrap_err();
        let spent = lane.cpu.used() - start;
        assert!(
            spent >= HISTORY && spent < HISTORY + Duration::from_millis(200),
            "{spent:?}"
        );
        assert_eq!(fault.kind, FaultKind::Budget);
        assert_eq!(fault.at, Some(bars[0].time));
        assert!(
            fault
                .to_string()
                .starts_with("ran past 1000 ms at 2024-01-19T"),
            "{fault}"
        );

        let def = lane
            .compile("tick.ts", &script("", "", "if (ctx.live) while (true) {}"))
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        lane.history(id, bars, &[], false).unwrap();
        let fault = lane.step(id, &bars[0], &[], false).unwrap_err();
        assert_eq!(
            (fault.kind, fault.message.as_str()),
            (FaultKind::Budget, "ran past 50 ms")
        );

        let def = lane.compile("a.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_bitwise(
            &lane.history(id, bars, &[], false).unwrap().values[0],
            &rust_rsi(bars)[0],
            "rsi after a spin",
        );
    }

    #[test]
    fn a_step_kept_off_the_cpu_past_its_budget_is_not_a_fault() {
        let lane = Lane::start();
        let bars = fixture();
        let def = lane.compile("a.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        lane.history(id, bars, &[], false).unwrap();
        lane.stalled_step(4 * TICK, id, &bars[0]).unwrap();
    }

    #[test]
    fn atomics_wait_throws_instead_of_parking_the_lane() {
        let lane = Lane::start();
        let bars = fixture();
        let wait = "Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0);";
        let def = lane.compile("wait.ts", &script("", "", wait)).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, bars, &[], false).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Threw, "{fault}");
    }

    #[test]
    fn a_spin_at_top_level_or_in_setup_is_refused() {
        let lane = Lane::start();
        let d = lane
            .compile("top.ts", &script("while (true) {}", "", ""))
            .unwrap_err();
        assert_eq!(
            d,
            vec![Diagnostic {
                line: 0,
                column: 0,
                message: "ran past 1000 ms".into()
            }]
        );

        let def = lane
            .compile("setup.ts", &script("", "while (true) {}", ""))
            .unwrap()
            .def;
        let fault = lane.instance(def, &Value::Null).unwrap_err();
        assert_eq!((fault.kind, fault.at), (FaultKind::Budget, None));
        assert_eq!(fault.to_string(), "ran past 50 ms in setup");
    }

    #[test]
    fn a_turbofan_fill_loop_is_a_budget_fault() {
        // On its own thread and lane: a terminate V8 ignores must fail the test, not hang `cargo test`.
        fn within_5s<T: Send + 'static>(job: impl FnOnce(Lane) -> T + Send + 'static) -> T {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || tx.send(job(Lane::start())));
            rx.recv_timeout(Duration::from_secs(5))
                .expect("the lane answered within 5 s")
        }
        const FILL: &str = "let x: number[] = []; for (;;) x = new Array(64).fill(1);";

        let top = within_5s(|lane| lane.compile("top.ts", &script(FILL, "", "")));
        assert_eq!(
            top.unwrap_err(),
            vec![Diagnostic {
                line: 0,
                column: 0,
                message: "ran past 1000 ms".into()
            }]
        );

        let last = fixture().last().unwrap().time;
        let fault = within_5s(move |lane| {
            let late = format!("if (bar.time >= {last}) {{ {FILL} }}");
            let def = lane.compile("late.ts", &script("", "", &late)).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            lane.history(id, fixture(), &[], false).unwrap_err()
        });
        assert_eq!((fault.kind, fault.at), (FaultKind::Budget, Some(last)));
    }

    fn live(lane: &Lane, def: DefId) -> u64 {
        lane.call(TICK, def, "live", vec![])
            .unwrap()
            .as_u64()
            .unwrap()
    }

    #[test]
    fn a_terminated_setup_or_test_run_leaves_no_instance() {
        let lane = Lane::start();
        let def = lane
            .compile("setup.ts", &script("", "while (true) {}", ""))
            .unwrap()
            .def;
        lane.instance(def, &Value::Null).unwrap_err();
        assert_eq!(live(&lane, def), 0, "after a terminated setup");

        let def = lane
            .compile(
                "run.ts",
                &script("", "", "if (bar.close === 12345) while (true) {}"),
            )
            .unwrap()
            .def;
        let r = lane.check(
            def,
            &Value::Null,
            &Value::Null,
            Some("export default { spins(t) { t.run({}, [12345]); } };\n"),
        );
        assert_eq!(r.tests[0].message.as_deref(), Some("ran past 1000 ms"));
        assert_eq!(live(&lane, def), 0, "after a terminated t.run");
    }

    #[test]
    fn a_released_or_dropped_definition_goes_with_its_last_instance() {
        let lane = Lane::start();
        let unread = lane.compile("a.ts", RSI).unwrap().def;
        let read = lane.compile("b.ts", CROSS).unwrap().def;
        let id = lane.instance(read, &Value::Null).unwrap();
        assert_eq!(lane.held(), 2);
        lane.release(RSI);
        lane.release(CROSS);
        assert_eq!(lane.held(), 1, "the unread one goes at once");
        lane.drop_instance(id);
        assert_eq!(lane.held(), 0, "the read one with its instance");
        assert!(lane.instance(unread, &Value::Null).is_err());
        let again = lane.compile("a.ts", RSI).unwrap().def;
        assert_ne!(again, unread);
        assert_eq!(lane.held(), 1);

        let scratch = lane.scratch("a.ts", RSI).unwrap().def;
        assert_ne!(scratch, again, "a scratch compile shares nothing");
        let id = lane.instance(scratch, &Value::Null).unwrap();
        lane.drop_def(scratch);
        assert_eq!(lane.held(), 2, "a dropped one stays for its instance");
        lane.drop_instance(id);
        assert_eq!(lane.held(), 1);
        assert_eq!(lane.compile("a.ts", RSI).unwrap().def, again);
    }

    #[test]
    fn a_memory_bomb_is_a_memory_fault_and_the_process_lives() {
        let lane = Lane::start();
        let bars = fixture();
        let bomb = script(
            "",
            "",
            "const a: number[][] = []; while (true) a.push(new Array(100000).fill(bar.close));",
        );
        let def = lane.compile("bomb.ts", &bomb).unwrap().def;
        for _ in 0..2 {
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, bars, &[], false).unwrap_err();
            assert_eq!(fault.kind, FaultKind::Memory, "{fault:?}");
            assert!(
                fault.to_string().starts_with("heap past 256 MB at "),
                "{fault}"
            );
        }
        let def = lane.compile("a.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_bitwise(
            &lane.history(id, bars, &[], false).unwrap().values[0],
            &rust_rsi(bars)[0],
            "rsi after a bomb",
        );
    }

    /// Array buffers live outside the V8 heap, so its limit never sees them.
    fn assert_buffers_fault(lane: &Lane, source: &str, bars: &[Bar]) {
        let def = lane.compile("buffers.ts", source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, bars, &[], false).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Memory, "{fault:?}");
        assert!(
            fault
                .to_string()
                .starts_with("array buffers past 256 MB at "),
            "{fault}"
        );
        lane.drop_def(def);
    }

    #[test]
    fn array_buffers_kept_at_module_scope_are_a_memory_fault_and_the_lane_lives() {
        let lane = Lane::start();
        let bars = &fixture()[..20];
        for kept in [
            "new ArrayBuffer(64 << 20)",
            "new Float64Array(8 << 20)",
            "new SharedArrayBuffer(64 << 20)",
        ] {
            let src = script(
                "const kept: unknown[] = [];",
                "",
                &format!("kept.push({kept});"),
            );
            assert_buffers_fault(&lane, &src, bars);
        }
        let def = lane.compile("a.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_bitwise(
            &lane.history(id, fixture(), &[], false).unwrap().values[0],
            &rust_rsi(fixture())[0],
            "rsi after the kept buffers",
        );
    }

    #[test]
    fn an_array_buffer_loop_in_one_job_is_a_memory_fault_and_the_lane_lives() {
        let lane = Lane::start();
        let bars = &fixture()[..20];
        for body in [
            "const a: ArrayBuffer[] = []; while (true) a.push(new ArrayBuffer(16 << 20));",
            "const a: ArrayBuffer[] = []; while (true) { try { a.push(new ArrayBuffer(16 << 20)); } catch {} }",
        ] {
            assert_buffers_fault(&lane, &script("", "", body), bars);
        }
        let def = lane.compile("a.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_bitwise(
            &lane.history(id, fixture(), &[], false).unwrap().values[0],
            &rust_rsi(fixture())[0],
            "rsi after the buffer loop",
        );
    }

    #[test]
    fn a_refusal_v8_recovers_from_leaves_a_later_throw_its_own() {
        let lane = Lane::start();
        let body = "let a: any = new ArrayBuffer(200 << 20); a = null; const b = new ArrayBuffer(200 << 20);\n\
                    if (b.byteLength > 0) throw new Error(\"boom\");";
        let def = lane
            .compile("recovered.ts", &script("", "", body))
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, &fixture()[..2], &[], false).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Threw, "{fault:?}");
        assert!(fault.message.ends_with("boom"), "{fault}");
        assert_eq!(fault.line, Some(6), "{fault:?}");
    }

    /// Wasm memory and resizable buffers are reserved by V8 itself, past the allocator.
    #[test]
    fn a_script_reaches_no_memory_the_allocator_cannot_count() {
        let lane = Lane::shared();
        for (call, error) in [
            (
                "new (WebAssembly as any).Memory({ initial: 1 })",
                "WebAssembly is not defined",
            ),
            (
                "new (ArrayBuffer as any)(0, { maxByteLength: 64 << 20 })",
                "not supported: resizable ArrayBuffer",
            ),
            (
                "new ((new Uint8Array(1).buffer as any).constructor)(0, { maxByteLength: 64 << 20 })",
                "not supported: resizable ArrayBuffer",
            ),
            (
                "new (SharedArrayBuffer as any)(0, { maxByteLength: 64 << 20 })",
                "not supported: resizable SharedArrayBuffer",
            ),
            (
                "new (class extends ArrayBuffer { constructor() { super(0, { maxByteLength: 64 << 20 } as any); } })()",
                "not supported: resizable ArrayBuffer",
            ),
        ] {
            let def = lane
                .compile("uncounted.ts", &script("", "", &format!("{call};")))
                .unwrap()
                .def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, &fixture()[..2], &[], false).unwrap_err();
            assert_eq!(fault.kind, FaultKind::Threw, "{call}");
            assert!(fault.message.ends_with(error), "{call}: {fault}");
        }
        let def = lane
            .compile(
                "fixed.ts",
                &script(
                    "",
                    "",
                    "if (!(new ArrayBuffer(8) instanceof ArrayBuffer) || new ArrayBuffer(8).resizable) throw new Error(\"not fixed\");",
                ),
            )
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        lane.history(id, &fixture()[..2], &[], false).unwrap();
    }

    /// The bytes are a module with a 1 GB memory whose start function fills all of it.
    #[test]
    fn a_script_cannot_load_its_own_wasm() {
        let lane = Lane::shared();
        let body = "(globalThis as any).__taji.load(new Uint8Array([0,0x61,0x73,0x6d,1,0,0,0, 1,4,1,0x60,0,0, 3,2,1,0, \
                    5,5,1,0,0x80,0x80,1, 8,1,0, 10,17,1,15,0,0x41,0,0x41,1,0x41,0x80,0x80,0x80,0x80,4,0xfc,11,0,11]));\n\
                    throw new Error(\"one GB of wasm memory filled\");";
        let def = lane.compile("load.ts", &script("", "", body)).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, &fixture()[..2], &[], false).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Threw, "{fault:?}");
        assert!(
            fault.message.starts_with("TypeError") && fault.message.ends_with("is not a function"),
            "{fault}"
        );
    }

    #[test]
    fn a_budget_termination_inside_ta_resets_wasm_and_faults_live_instances() {
        let lane = Lane::start();
        let bars = &fixture()[..30];
        let src = "import { indicator, input, plot, ta } from \"@taji/indicators\";\n\
export default indicator({\n\
  name: \"ta_burn\", pane: \"own\",\n\
  inputs: { burn: input.bool(false) },\n\
  plots: { v: plot.line() },\n\
  setup({ inputs }) {\n\
    const smas = inputs.burn ? Array.from({ length: 120 }, () => ta.sma(4000)) : [];\n\
    return { smas, check: ta.sma(5) };\n\
  },\n\
  next(bar, s, { inputs, ctx }) {\n\
    if (inputs.burn && ctx.live) {\n\
      for (;;) {\n\
        for (let i = 0; i < s.smas.length; i++) s.smas[i].next(bar.close);\n\
      }\n\
    }\n\
    return { v: s.check.next(bar.close) };\n\
  },\n\
});\n";
        let def = lane.compile("ta_burn.ts", src).unwrap().def;
        let other = lane.instance(def, &json!({ "burn": false })).unwrap();
        lane.history(other, &bars[..20], &[], false).unwrap();

        let mut want_sma = Sma::new(5);
        let want: Vec<f64> = bars[..20].iter().map(|b| want_sma.next(b.close)).collect();

        let burner = lane.instance(def, &json!({ "burn": true })).unwrap();
        lane.history(burner, &bars[..5], &[], false).unwrap();
        let fault = lane.step(burner, &bars[5], &[], true).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Budget, "{fault:?}");

        // Live sibling instances of the poisoned def must fault so callers re-setup.
        let sibling_fault = lane.step(other, &bars[20], &[], true).unwrap_err();
        assert_eq!(sibling_fault.kind, FaultKind::Threw, "{sibling_fault:?}");

        // A new instance on the same def runs on a fresh WasmInstance with exact values.
        let fresh = lane.instance(def, &json!({ "burn": false })).unwrap();
        let got = lane.history(fresh, &bars[..20], &[], false).unwrap().values;
        assert_bitwise(&got[0], &want, "sma after ta budget termination");
        lane.drop_instance(fresh);
        assert_eq!(live(&lane, def), 0);
    }

    #[test]
    fn a_ta_primitive_bomb_in_setup_is_refused_by_the_abi() {
        let lane = Lane::start();
        let src = "import { indicator, plot, ta } from \"@taji/indicators\";\n\
export default indicator({\n\
  name: \"ta_bomb\", pane: \"own\", plots: { v: plot.line() },\n\
  setup() { for (;;) ta.sma(100000); },\n\
  next: (bar) => ({ v: bar.close }),\n\
});\n";
        let def = lane.compile("ta_bomb.ts", src).unwrap().def;
        let fault = lane.instance(def, &Value::Null).unwrap_err();
        assert_eq!(
            (fault.kind, fault.at),
            (FaultKind::Threw, None),
            "expected ABI refusal, got {fault:?}"
        );
        assert_eq!(live(&lane, def), 0);
    }

    #[test]
    fn instances_past_the_module_ta_budget_are_refused_and_their_siblings_run() {
        let lane = Lane::start();
        let bars = &fixture()[..20];
        let src = "import { indicator, plot, ta } from \"@taji/indicators\";\n\
export default indicator({\n\
  name: \"ta_heavy\", pane: \"own\", plots: { v: plot.line() },\n\
  setup() { const s = []; for (let i = 0; i < 10; i++) s.push(ta.sma(100000)); return { s }; },\n\
  next: (bar, { s }) => ({ v: s[0].next(bar.close) }),\n\
});\n";
        let def = lane.compile("ta_heavy.ts", src).unwrap().def;
        let mut held = Vec::new();
        let fault = loop {
            assert!(held.len() < 8, "no instance refused");
            match lane.instance(def, &Value::Null) {
                Ok(id) => held.push(id),
                Err(f) => break f,
            }
        };
        assert_eq!(
            (fault.kind, fault.at),
            (FaultKind::Threw, None),
            "{fault:?}"
        );
        assert!(fault.message.contains("ta.sma: length"), "{fault:?}");
        lane.history(held[0], bars, &[], false).unwrap();
        lane.drop_instance(held.pop().unwrap());
        let again = lane.instance(def, &Value::Null).unwrap();
        lane.history(again, bars, &[], false).unwrap();
    }

    /// The `ta` module's memory maximum, in 64 KiB pages: its memory section's first limits.
    fn wasm_max_pages(wasm: &[u8]) -> Option<u64> {
        fn leb(b: &[u8], at: &mut usize) -> u64 {
            let (mut v, mut shift) = (0, 0);
            loop {
                let byte = b[*at];
                *at += 1;
                v |= u64::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 {
                    return v;
                }
                shift += 7;
            }
        }
        let mut at = 8;
        while at < wasm.len() {
            let id = wasm[at];
            at += 1;
            let len = leb(wasm, &mut at) as usize;
            if id == 5 {
                let mut p = at;
                leb(wasm, &mut p);
                let flags = wasm[p];
                p += 1;
                leb(wasm, &mut p);
                return (flags & 1 == 1).then(|| leb(wasm, &mut p));
            }
            at += len;
        }
        None
    }

    #[test]
    fn the_ta_module_memory_has_a_maximum() {
        assert_eq!(
            wasm_max_pages(TA_WASM),
            Some(1024),
            "64 MiB of 64 KiB pages"
        );
    }

    #[test]
    fn the_ta_module_names_no_builders_checkout_or_home() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        let mut paths = vec![root.to_path_buf()];
        paths.extend(std::env::var_os("HOME").map(PathBuf::from));
        for path in paths {
            let path = path.to_string_lossy().into_owned();
            assert!(
                !TA_WASM.windows(path.len()).any(|w| w == path.as_bytes()),
                "the module names {path}"
            );
        }
    }

    #[test]
    fn a_panicking_job_faults_its_caller_and_the_lane_serves_the_next() {
        let lane = Lane::start();
        let fault = lane.ask(TICK, Job::Panic).unwrap_err();
        assert_eq!(fault.kind, FaultKind::Threw, "{fault:?}");
        let def = lane.compile("rsi.ts", RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        lane.history(id, &fixture()[..20], &[], false).unwrap();
    }

    #[test]
    fn clocks_and_randomness_throw() {
        let lane = Lane::shared();
        let bars = fixture();
        for (call, name) in [
            ("Math.random()", "Math.random"),
            ("Date.now()", "Date.now"),
            ("new Date()", "new Date()"),
            ("Date()", "Date()"),
            ("new (new Date(0) as any).constructor()", "new Date()"),
            ("Reflect.apply(Date, null, [])", "Date()"),
        ] {
            let def = lane
                .compile("clock.ts", &script("", "", &format!("{call};")))
                .unwrap()
                .def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, bars, &[], false).unwrap_err();
            assert_eq!(fault.kind, FaultKind::Threw);
            assert!(
                fault
                    .message
                    .ends_with(&format!("not deterministic: {name}")),
                "{fault:?}"
            );
            lane.drop_instance(id);
        }
        let def = lane
            .compile(
                "date.ts",
                &script(
                    "",
                    "",
                    "if (new Date(bar.time * 1000).getTime() !== bar.time * 1000) throw 1;",
                ),
            )
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        lane.history(id, bars, &[], false).unwrap();
        lane.drop_instance(id);
    }

    const COUNTER: &str = "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"n\", pane: \"own\", plots: { n: plot.line() },\n\
  setup: () => ({ n: 0, seen: [] as number[] }),\n\
  next(bar, s) { s.n += 1; s.seen.push(bar.close); return { n: s.n * 1000 + s.seen.length }; } });\n";

    #[test]
    fn plain_state_restores_on_every_tick() {
        let bars = fixture();
        let want = full(COUNTER, bars);
        assert_eq!(want[0][9], 10_010.0);
        replay(COUNTER, bars, &want);
    }

    #[test]
    fn a_forming_tail_is_history_then_a_tick() {
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        for source in [RSI, CROSS, COUNTER] {
            let def = lane.compile("a.ts", source).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let tailed = lane.history(id, bars, &[], true).unwrap().values;
            let head = lane.history(id, &bars[..n - 1], &[], false).unwrap().values;
            let tick = lane.step(id, &bars[n - 1], &[], false).unwrap().values;
            for (k, col) in tailed.iter().enumerate() {
                assert_bitwise(&col[..n - 1], &head[k], "tailed prefix");
                assert!(same(col[n - 1], tick[k]), "tail col {k}");
            }
            lane.drop_instance(id);
        }
    }

    /// A second tick restores, so it reads what history committed: the state after its last close.
    #[test]
    fn ticks_after_history_start_from_its_last_close() {
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        let def = lane.compile("a.ts", COUNTER).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let want = (n * 1000 + n) as f64;
        lane.history(id, &bars[..n - 1], &[], false).unwrap();
        for _ in 0..2 {
            assert_eq!(
                lane.step(id, &bars[n - 1], &[], false).unwrap().values,
                [want]
            );
        }
        lane.history(id, bars, &[], true).unwrap();
        for _ in 0..2 {
            assert_eq!(
                lane.step(id, &bars[n - 1], &[], false).unwrap().values,
                [want]
            );
        }
        lane.drop_instance(id);
    }

    /// Every dialog option and string kind reaches the manifest; a bad one is refused naming the input, at write and at bind.
    #[test]
    fn dialog_inputs_reach_the_manifest_and_refuse() {
        let m = Lane::shared().compile("d.ts", DIALOG).unwrap().manifest;
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(
            json["inputs"][1][1],
            serde_json::json!({"kind": "text", "default": "ab", "title": "Label", "group": "Look", "inline": "row", "active": "show"})
        );
        assert_eq!(json["inputs"][0][1]["tooltip"], "Draws the plot.");
        assert_eq!(
            json["inputs"][6][1]["options"],
            serde_json::json!(["fast", "slow"])
        );
        let lane = Lane::shared();
        let def = lane.compile("d.ts", DIALOG).unwrap().def;
        let id = lane
            .instance(def, &serde_json::json!({"label": "abc", "hue": "#00ff00"}))
            .unwrap();
        lane.drop_instance(id);
        for (bad, why) in [
            (
                serde_json::json!({"hue": "red"}),
                "input hue: red: want #rrggbb or #rrggbbaa",
            ),
            (
                serde_json::json!({"hours": "9:30"}),
                "input hours: 9:30: want HHMM-HHMM",
            ),
            (
                serde_json::json!({"frame": "7"}),
                "input frame: 7 is not an interval word",
            ),
            (
                serde_json::json!({"ticker": ""}),
                "input ticker: empty symbol",
            ),
        ] {
            let fault = lane.instance(def, &bad).unwrap_err();
            assert!(fault.message.contains(why), "{bad}: {}", fault.message);
        }
        for (from, to, why) in [
            (
                "active: \"show\"",
                "active: \"nope\"",
                "input label: active nope is not a bool input",
            ),
            (
                "active: \"show\"",
                "active: \"hue\"",
                "input label: active hue is not a bool input",
            ),
            (
                "input.color(\"#2962ff\"",
                "input.color(\"blue\"",
                "input hue: blue: want #rrggbb or #rrggbbaa",
            ),
            (
                "input.session(\"0930-1600\"",
                "input.session(\"0930\"",
                "input hours: 0930: want HHMM-HHMM",
            ),
            (
                "input.interval(\"1h\"",
                "input.interval(\"2s\"",
                "input frame: 2s is not an interval word",
            ),
        ] {
            let d = refused(&DIALOG.replace(from, to));
            assert!(d.message.contains(why), "{to}: {d:?}");
        }
    }

    /// `input.time`, `input.price` and `confirm` and anchor `time`
    /// reach the manifest; a bind leaving a confirm input unset is refused naming it, a bad one is refused at write.
    #[test]
    fn time_price_and_confirm_reach_the_manifest_and_refuse() {
        let lane = Lane::shared();
        let compiled = lane.compile("a.ts", ANCHORED_VWAP).unwrap();
        let json = serde_json::to_value(&compiled.manifest).unwrap();
        assert_eq!(
            json["inputs"],
            serde_json::json!([
                ["start", {"kind": "time", "title": "Anchor", "confirm": true}],
                ["anchor", {"kind": "anchor", "default": "time", "at": "start"}]
            ])
        );
        let src = script_with(
            "p: input.price(101.5, { confirm: true, inline: \"pt\" }), t: input.time(1700000000000, { inline: \"pt\" })",
            "",
            "v: plot.line()",
            "{}",
            "return { v: inputs.p + inputs.t };",
        );
        let json = serde_json::to_value(lane.compile("p.ts", &src).unwrap().manifest).unwrap();
        assert_eq!(
            json["inputs"][0][1],
            serde_json::json!({"kind": "price", "default": 101.5, "inline": "pt", "confirm": true})
        );
        assert_eq!(
            json["inputs"][1][1],
            serde_json::json!({"kind": "time", "default": 1_700_000_000_000_i64, "inline": "pt"})
        );
        assert_eq!(
            compiled.manifest.bindable(&Value::Null).unwrap_err(),
            "set start: no default; the window picks confirm inputs on the chart"
        );
        for (from, to, why) in [
            (
                ", confirm: true",
                "",
                "input start: no default takes confirm",
            ),
            (
                "{ at: \"start\" }",
                "{ at: \"anchor\" }",
                "input anchor: at anchor is not a time input",
            ),
            (
                "input.anchor(\"time\", { at: \"start\" })",
                "input.anchor(\"time\")",
                "input anchor: default time takes at",
            ),
        ] {
            let d = refused(&ANCHORED_VWAP.replace(from, to));
            assert!(d.message.contains(why), "{to}: {d:?}");
        }
    }

    /// `color.rgb` and `color.new` as plot colours: `transp`, `#rrggbb` when opaque.
    #[test]
    fn color_helpers_build_plot_colours() {
        let src = "import { color, indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"c\", pane: \"own\", plots: {\n\
  a: plot.line({ color: color.rgb(41, 98, 255) }),\n\
  b: plot.cross({ colors: [color.rgb(255, 0, 10.4, 50), color.new(\"#2962FFcc\", 0), color.new(\"#2962ff\", 100), color.new(\"#ABCDEF\", 10)] }),\n\
}, setup: () => ({}), next: () => ({ a: 1, b: 1 }) });\n";
        let m = Lane::shared().compile("c.ts", src).unwrap().manifest;
        let looks: Vec<_> = m.plots.iter().map(|(_, p)| p.look().unwrap()).collect();
        assert_eq!(looks[0].color.as_deref(), Some("#2962ff"));
        assert_eq!(
            looks[1].colors,
            ["#ff000a80", "#2962ff", "#2962ff00", "#abcdefe6"]
        );
        for (call, why) in [
            ("color.rgb(256, 0, 0)", "channel 256 outside 0..255"),
            ("color.rgb(0, NaN, 0)", "channel NaN outside 0..255"),
            ("color.rgb(0, 0, 0, 101)", "transp 101 outside 0..100"),
            (
                "color.new(\"#2962f\", 0)",
                "#2962f is not #rrggbb or #rrggbbaa",
            ),
            (
                "color.new(\"#2962fg\", 0)",
                "#2962fg is not #rrggbb or #rrggbbaa",
            ),
        ] {
            let src = format!(
                "import {{ color, indicator, plot }} from \"@taji/indicators\";\n\
export default indicator({{ name: \"c\", pane: \"own\", plots: {{ a: plot.line({{ color: {call} }}) }}, setup: () => ({{}}), next: () => ({{ a: 1 }}) }});\n"
            );
            let d = refused(&src);
            assert!(d.message.ends_with(why), "{call}: {d:?}");
        }
        let d = refused(
            "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"c\", pane: \"own\", plots: { a: plot.columns({ colors: [] }) }, setup: () => ({}), next: () => ({ a: 1 }) });\n",
        );
        assert!(
            d.message
                .ends_with("plot.columns: colors needs 1 to 8 colours"),
            "{d:?}"
        );
    }

    #[test]
    fn a_script_cannot_reach_the_driver() {
        for field in ["history", "step", "at"] {
            let src = format!(
                "import {{ indicator, plot }} from \"@taji/indicators\";\n\
(globalThis as any).__taji.{field} = () => 1;\n\
export default indicator({{ name: \"x\", pane: \"own\", plots: {{ v: plot.line() }}, setup: () => ({{}}), next: () => ({{ v: 1 }}) }});\n"
            );
            let d = refused(&src);
            assert!(d.message.starts_with("TypeError"), "{field}: {d:?}");
            assert_eq!(d.line, 2, "{field}: {d:?}");
        }

        let src = "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"x\", pane: \"own\", plots: { v: plot.line() }, setup: () => ({ k: [1] }),\n\
  next(bar) {\n\
    Array.prototype.map = () => { throw new Error(\"poisoned\"); };\n\
    Object.entries = () => { throw new Error(\"poisoned\"); };\n\
    (Float64Array as any).from = () => { throw new Error(\"poisoned\"); };\n\
    return { v: bar.close };\n\
  } });\n";
        let lane = Lane::shared();
        let bars = fixture();
        let def = lane.compile("poison.ts", src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let got = lane.history(id, bars, &[], false).unwrap().values;
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        assert_bitwise(&got[0], &closes, "poisoned prototypes");
        lane.drop_instance(id);

        assert_bitwise(
            &full(RSI, bars)[0],
            &rust_rsi(bars)[0],
            "rsi after poisoning",
        );
    }

    /// A definition `extra` (`max_lines: 3, `), plot `v` the close; `body`
    /// in `next`, which reads `bar`, `s` and `ctx`.
    fn drawer(extra: &str, setup: &str, body: &str) -> String {
        format!(
            "import {{ bars, box, card, indicator, label, line, plot, polyline, table }} from \"@taji/indicators\";\n\
export default indicator({{ name: \"d\", pane: \"price\", {extra} plots: {{ v: plot.line() }},\n\
  setup: () => {{ {setup} return {{ last: null as any, t: null as any, n: 0 }}; }},\n\
  next(bar, s, {{ ctx }}) {{ {body} return {{ v: bar.close }}; }} }});\n"
        )
    }

    fn drawn(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    /// A definition of the given `pane` and `plots` (`plots: { v: plot.line() },`
    /// or empty); `body` in `next`, which reads `bar`, `s` and `ctx`.
    fn barser(pane: &str, plots: &str, body: &str) -> String {
        format!(
            "import {{ bars, card, indicator, plot }} from \"@taji/indicators\";\n\
export default indicator({{ name: \"b\", pane: \"{pane}\", {plots}\n\
  setup: () => ({{ n: 0 }}),\n\
  next(bar, s, {{ ctx }}) {{ {body} return {{}}; }} }});\n"
        )
    }

    const CARD: &str = "card(\"top_left\", { pill: { text: \"Long gamma\", tone: \"positive\" }, caption: \"USD per 1% move\", estimate: true,\n\
      values: [{ label: \"Net\", value: 4.32e9, unit: \"usd\", signed: true }, { label: \"Magnet\", value: 6000, unit: \"price\" }, { label: \"Flip\", value: NaN, unit: \"price\" }] });";
    const BARS: &str = "bars({ caption: \"net by expiry, USD per 1% move\", unit: \"usd\", signed: true, estimate: true,\n\
      categories: [{ label: \"Sep 30\", sub: \"0DTE\", value: 2.48e9 }, { label: \"Oct 16\", value: Infinity }] });";

    #[test]
    fn a_ticks_drawing_vanishes_at_the_next_tick_and_a_close_keeps_it() {
        let src = drawer(
            "",
            "",
            "if (bar.close > 1e6) { const l = line.new({ x1: bar.time, y1: 1, x2: bar.time, y2: 2, xloc: \"bar_time\" }); l.set({ y2: bar.close }); }",
        );
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        let def = lane.compile("draw.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_eq!(
            lane.history(id, &bars[..n - 2], &[], false)
                .unwrap()
                .drawings,
            NO_DRAWINGS
        );
        let (bar, next) = (bars[n - 2], bars[n - 1]);
        let high = Bar {
            close: 2e6,
            high: 2e6,
            ..bar
        };
        let one = drawn(&lane.step(id, &high, &[], false).unwrap().drawings.unwrap());
        assert_eq!(one["lines"].as_array().unwrap().len(), 1);
        assert_eq!(one["lines"][0]["y2"], 2e6);
        let back = lane.step(id, &bar, &[], false).unwrap().drawings;
        assert_eq!(
            back.as_deref(),
            Some(NO_DRAWINGS),
            "the tick's line vanished"
        );
        assert_eq!(lane.step(id, &bar, &[], false).unwrap().drawings, None);
        let kept = lane.step(id, &high, &[], true).unwrap().drawings.unwrap();
        assert_eq!(drawn(&kept), one);
        assert_eq!(lane.step(id, &next, &[], false).unwrap().drawings, None);
        assert_eq!(lane.step(id, &next, &[], false).unwrap().drawings, None);
        lane.drop_instance(id);
    }

    #[test]
    fn ticks_then_close_draw_as_history_with_the_same_ids() {
        let src = drawer(
            "",
            "",
            "if (bar.close > bar.open) s.last = line.new({ x1: bar.time, y1: bar.open, x2: bar.time, y2: bar.close, xloc: \"bar_time\", style: \"dashed\" });\n\
             else if (s.last) s.last.set({ x2: bar.time, y2: bar.low, color: \"#FF5252\" });\n\
             if (ctx.index % 7 === 0 && s.last) { s.last.delete(); s.last = null; }\n\
             if (ctx.index === 0) s.t = table.new(\"bottom_left\", 2, 1);\n\
             if (ctx.last) s.t.cell(1, 0, { text: bar.close });\n\
             return { v: s.last ? s.last.id : NaN };",
        );
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        let def = lane.compile("ids.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let full = lane.history(id, bars, &[], false).unwrap();
        assert!(
            full.values[0].iter().any(|x| *x > 50.0),
            "ids past max_lines"
        );
        let mut drawings = lane
            .history(id, &bars[..n - 10], &[], false)
            .unwrap()
            .drawings;
        for (i, bar) in bars.iter().enumerate().skip(n - 10) {
            for f in [0.25, 1.5, -0.5] {
                let close = bar.open + (bar.close - bar.open) * f;
                let tick = Bar {
                    close,
                    high: bar.high.max(close),
                    low: bar.low.min(close),
                    ..*bar
                };
                if let Some(d) = lane.step(id, &tick, &[], false).unwrap().drawings {
                    drawings = d;
                }
            }
            let row = lane.step(id, bar, &[], true).unwrap();
            assert!(same(row.values[0], full.values[0][i]), "id at {i}");
            if let Some(d) = row.drawings {
                drawings = d;
            }
        }
        assert_eq!(drawings, full.drawings);
        let d = drawn(&drawings);
        // The script's count: one made per up bar, its newest deleted every 7th bar, 56 held trimmed to `max_lines` 50.
        let (mut held, mut last) = (0, false);
        for (i, bar) in bars.iter().enumerate() {
            if bar.close > bar.open {
                held = if held == 55 { 50 } else { held + 1 };
                last = true;
            }
            if i % 7 == 0 && last {
                (held, last) = (held - 1, false);
            }
        }
        assert_eq!(d["lines"].as_array().unwrap().len(), held, "{d}");
        assert_eq!(d["tables"][0]["cells"][0]["column"], 1);
        assert!(full.drawings.contains("\"color\":\"#ff5252\""));
        lane.drop_instance(id);
    }

    /// Eviction: a kind holds up to its cap + 5, the next deletes its oldest down to
    /// the cap; each kind on its own cap.
    #[test]
    fn each_kind_keeps_its_newest_once_past_its_cap_by_five() {
        let src = drawer(
            "max_lines: 3, max_labels: 2, max_boxes: 4, max_polylines: 1,",
            "",
            "s.n += 1; const x = bar.time;\n\
             line.new({ x1: x, y1: s.n, x2: x, y2: s.n, xloc: \"bar_time\" });\n\
             label.new({ x, y: s.n, xloc: \"bar_time\" });\n\
             box.new({ left: x, top: s.n, right: x, bottom: s.n, xloc: \"bar_time\" });\n\
             polyline.new({ points: [{ x, y: s.n }], xloc: \"bar_time\" });",
        );
        let lane = Lane::shared();
        let compiled = lane.compile("max.ts", &src).unwrap();
        let m = &compiled.manifest;
        assert_eq!(
            (m.max_lines, m.max_labels, m.max_boxes, m.max_polylines),
            (3, 2, 4, 1)
        );
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let all = fixture();
        let held = |n: usize, kind: &str| -> Vec<f64> {
            let d = drawn(&lane.history(id, &all[..n], &[], false).unwrap().drawings);
            d[kind]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    r.get("y1")
                        .or(r.get("y"))
                        .or(r.get("top"))
                        .or(r["points"].get(0).and_then(|p| p.get(1)))
                        .unwrap()
                        .as_f64()
                        .unwrap()
                })
                .collect()
        };
        assert_eq!(held(8, "lines"), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(held(9, "lines"), [7.0, 8.0, 9.0]);
        assert_eq!(held(10, "lines"), [7.0, 8.0, 9.0, 10.0]);
        assert_eq!(held(7, "labels"), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        assert_eq!(held(8, "labels"), [7.0, 8.0]);
        assert_eq!(held(10, "boxes").len(), 4);
        assert_eq!(held(6, "polylines"), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(held(7, "polylines"), [7.0]);
        lane.drop_instance(id);
    }

    /// Every kind made, moved and deleted by bar index, each read back through `get`: a tick's changes vanish at the next
    /// tick, and ticks then closes serve what a cold history does.
    #[test]
    fn each_kind_sets_gets_and_deletes_and_ticks_then_close_draw_as_history() {
        let src = drawer(
            "",
            "",
            "const i = ctx.index, xloc = \"bar_index\" as const;\n\
             if (i === 0) { s.last = line.new({ x1: i, y1: bar.low, x2: i, y2: bar.high, xloc, style: \"arrow_both\", extend: \"left\" });\n\
               s.t = label.new({ x: i, y: bar.high, xloc, text: \"a\", yloc: \"abovebar\", style: \"triangleup\", size: \"small\", tooltip: \"t\" });\n\
               s.n = box.new({ left: i, top: bar.high, right: i, bottom: bar.low, xloc, bg: null, text: \"b\", text_valign: \"top\" }); }\n\
             s.last.set({ x2: i, y2: bar.close, color: \"#FF5252\" });\n\
             s.t.set({ x: i, text: String(bar.close) });\n\
             s.n.set({ right: i + 2, bottom: Math.min(s.n.get().bottom, bar.low) });\n\
             const p = polyline.new({ points: [{ x: i - 1, y: bar.open }, { x: i, y: bar.close }], xloc, closed: true, fill_color: \"#00000080\" });\n\
             if (bar.close < bar.open) p.delete();\n\
             if (p.get() !== null && p.get().points.length !== 2) throw new Error(\"points\");\n\
             if (s.last.get().y2 !== bar.close || s.t.get().text !== String(bar.close) || s.n.get().right !== i + 2) throw new Error(\"get\");\n\
             if (i === 3) { const gone = label.new({ x: i, y: 1, xloc }); gone.delete(); if (gone.get() !== null) throw new Error(\"gone\"); gone.set({ y: 2 }); }",
        );
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        let def = lane.compile("kinds.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let full = lane.history(id, bars, &[], false).unwrap();
        let d = drawn(&full.drawings);
        let t = |i: usize| json!(bars[i].time);
        assert_eq!(d["lines"][0]["x1"], t(0));
        assert_eq!(d["lines"][0]["x2"], t(n - 1));
        assert_eq!(d["lines"][0]["color"], "#ff5252");
        assert_eq!(
            (&d["lines"][0]["style"], &d["lines"][0]["extend"]),
            (&json!("arrow_both"), &json!("left"))
        );
        let l = &d["labels"][0];
        assert_eq!(
            (&l["x"], &l["yloc"], &l["style"], &l["size"], &l["tooltip"]),
            (
                &t(n - 1),
                &json!("abovebar"),
                &json!("triangleup"),
                &json!("small"),
                &json!("t")
            )
        );
        assert_eq!(l["text"], json!(bars[n - 1].close.to_string()));
        assert_eq!(
            (&l["color"], &l["textcolor"], &l["textalign"]),
            (&json!("#2962ff"), &json!("#ffffff"), &json!("center"))
        );
        let b = &d["boxes"][0];
        assert_eq!(
            (&b["left"], &b["bg"], &b["text_valign"], &b["border_color"]),
            (&t(0), &Value::Null, &json!("top"), &json!("#2962ff"))
        );
        let spacing = bars[n - 1].time - bars[n - 2].time;
        assert_eq!(
            b["right"],
            json!(bars[n - 1].time + 2 * spacing),
            "two bars ahead on the last spacing"
        );
        let low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        assert_eq!(b["bottom"], json!(low));
        assert_eq!(
            d["labels"].as_array().unwrap().len(),
            1,
            "the deleted label stays gone"
        );
        let polys = d["polylines"].as_array().unwrap();
        assert!(!polys.is_empty() && polys.len() <= 55);
        assert_eq!(polys[0]["closed"], true);
        assert_eq!(polys[0]["fill_color"], "#00000080");
        let up = bars.iter().rposition(|b| b.close >= b.open).unwrap();
        assert_eq!(
            polys.last().unwrap()["points"][1],
            json!([bars[up].time, bars[up].close]),
            "a down bar's is deleted"
        );

        let mut drawings = lane
            .history(id, &bars[..n - 10], &[], false)
            .unwrap()
            .drawings;
        for bar in &bars[n - 10..] {
            let mut ticks = Vec::new();
            for f in [0.25, 1.5, -0.5] {
                let close = bar.open + (bar.close - bar.open) * f;
                let tick = Bar {
                    close,
                    high: bar.high.max(close),
                    low: bar.low.min(close),
                    ..*bar
                };
                if let Some(d) = lane.step(id, &tick, &[], false).unwrap().drawings {
                    ticks.push(d.clone());
                    drawings = d;
                }
            }
            assert!(!ticks.is_empty(), "a tick moves the label's text");
            if let Some(d) = lane.step(id, bar, &[], true).unwrap().drawings {
                drawings = d;
            }
        }
        assert_eq!(drawings, full.drawings);
        lane.drop_instance(id);
    }

    /// A bar index is served as its bar's time; past the last bar, the last bar's time on by the last spacing per bar, moved on
    /// as bars come; before the first bar, the first bar's time back by the first spacing per bar. An x off the series carries
    /// its bars off, counted from the `first` or `last` bar served beside, a time as an index. The reach is 500 bars ahead
    /// and 10,000 back.
    #[test]
    fn a_bar_index_is_served_as_its_bars_time_and_off_the_series_on_the_end_spacing() {
        let src = drawer(
            "",
            "",
            "if (ctx.index === 1) s.last = line.new({ x1: -3, y1: 1, x2: ctx.index + 500, y2: 2 });\n\
             if (ctx.index === 2) { label.new({ x: 1, y: 1 }); label.new({ x: bar.time + 1800, y: 1, xloc: \"bar_time\" }); }",
        );
        let lane = Lane::shared();
        let bars = fixture();
        let def = lane.compile("xloc.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let d = drawn(&lane.history(id, &bars[..3], &[], false).unwrap().drawings);
        let first = bars[1].time - bars[0].time;
        let step = bars[2].time - bars[1].time;
        assert_eq!(d["lines"][0]["x1"], json!(bars[0].time - 3 * first));
        assert_eq!(d["lines"][0]["x2"], json!(bars[2].time + 499 * step));
        assert_eq!(d["lines"][0]["off"], json!({ "x1": -3, "x2": 499 }));
        assert_eq!(d["labels"][0]["x"], json!(bars[1].time));
        assert_eq!(d["labels"][0].get("off"), None);
        assert_eq!(
            d["labels"][1]["off"]["x"].as_f64(),
            Some(1800.0 / step as f64)
        );
        assert_eq!(
            (d["first"].clone(), d["last"].clone()),
            (json!(bars[0].time), json!(bars[2].time))
        );
        // A new bar moves a future index's time and its bars off with no drawing op.
        let next = drawn(
            &lane
                .step(id, &bars[3], &[], true)
                .unwrap()
                .drawings
                .expect("moved"),
        );
        let step = bars[3].time - bars[2].time;
        assert_eq!(next["lines"][0]["x2"], json!(bars[3].time + 498 * step));
        assert_eq!(next["lines"][0]["off"]["x2"], 498);
        assert_eq!(next["last"], json!(bars[3].time));
        lane.drop_instance(id);
        for (call, why) in [
            (
                "line.new({ x1: 0, y1: 1, x2: ctx.index + 501, y2: 1, xloc: \"bar_index\" })",
                "line.new: x2 501 is more than 500 bars past bar 0",
            ),
            (
                "label.new({ x: -10001, y: 1, xloc: \"bar_index\" })",
                "label.new: x -10001 is more than 10000 bars before bar 0",
            ),
            (
                "box.new({ left: 0.5, top: 1, right: 1, bottom: 0, xloc: \"bar_index\" })",
                "box.new: left 0.5 is not a bar index",
            ),
            (
                "polyline.new({ points: [{ x: 0, y: 1 }], xloc: \"bar_index\" }); polyline.new({ points: [{ x: 1e9, y: 1 }], xloc: \"bar_index\" })",
                "polyline.new: points[0].x 1000000000 is more than 500 bars past bar 0",
            ),
            (
                "line.new({ x1: 1, y1: 1, x2: 2, y2: 2, xloc: \"index\" as any })",
                "line.new: unknown xloc index",
            ),
            (
                "line.new({ x1: 1, y1: 1, x2: 2, y2: 2, extend: \"up\" as any })",
                "line.new: unknown extend up",
            ),
            (
                "label.new({ x: 1, y: 1, style: \"bubble\" as any })",
                "label.new: unknown style bubble",
            ),
            (
                "label.new({ x: 1, y: 1, yloc: \"top\" as any })",
                "label.new: unknown yloc top",
            ),
            (
                "label.new({ x: 1, y: 1, text: \"x\".repeat(40961) })",
                "label.new: String is too long (40961), max allowed length is 40960.",
            ),
            (
                "box.new({ left: 1, top: 1, right: 2, bottom: 0, border_style: \"arrow_left\" as any })",
                "box.new: unknown border_style arrow_left",
            ),
            (
                "box.new({ left: 1, top: 1, right: 2, bottom: 0, text_valign: \"middle\" as any })",
                "box.new: unknown text_valign middle",
            ),
            (
                "polyline.new({ points: {} as any })",
                "polyline.new: points is not an array",
            ),
            (
                "polyline.new({ points: Array(10001).fill({ x: 1, y: 1 }) })",
                "polyline.new: more than 10000 points",
            ),
            (
                "label.new({ x: 1, y: 1 }).set({ size: \"big\" as any })",
                "label.set: unknown size big",
            ),
        ] {
            let def = lane
                .compile("bad.ts", &drawer("", "", &format!("{call};")))
                .unwrap()
                .def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, &bars[..1], &[], false).unwrap_err();
            assert!(fault.message.ends_with(why), "{call}: {fault:?}");
            lane.drop_instance(id);
        }
    }

    #[test]
    fn a_second_table_at_a_position_replaces_the_first() {
        let src = drawer(
            "",
            "",
            "if (ctx.index === 0) { s.t = table.new(\"top_left\", 1, 1, { bg: \"#000000\" }); s.t.cell(0, 0, { text: \"a\" }); }\n\
             if (ctx.index === 1) { table.new(\"top_left\", 2, 3, { frame: \"#ffffff\", frame_width: 3 }); s.t.cell(0, 0, { text: \"gone\" }); s.t.clear(); s.t.delete(); }\n\
             if (ctx.index === 2) table.new(\"bottom_right\", 1, 1).cell(0, 0, { text: 7 });",
        );
        let lane = Lane::shared();
        let def = lane.compile("tables.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let bars = &fixture()[..3];
        let d = lane.history(id, bars, &[], false).unwrap().drawings;
        assert_eq!(
            d,
            r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[{"position":"top_left","columns":2,"rows":3,"bg":null,"frame":"#ffffff","frame_width":3,"border":null,"cells":[]},{"position":"bottom_right","columns":1,"rows":1,"bg":null,"frame":null,"frame_width":0,"border":null,"cells":[{"column":0,"row":0,"text":"7","color":"#363a45","bg":null,"halign":"center","size":"normal"}]}]}"##
        );
        lane.drop_instance(id);
    }

    #[test]
    fn a_card_and_a_bars_panel_serve_in_drawings() {
        let lane = Lane::shared();
        let bars = &fixture()[..1];
        let def = lane.compile("card.ts", &drawer("", "", CARD)).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_eq!(
            lane.history(id, bars, &[], false).unwrap().drawings,
            r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[],"cards":[{"position":"top_left","pill":{"text":"Long gamma","tone":"positive"},"caption":"USD per 1% move","estimate":true,"values":[{"label":"Net","value":4320000000,"unit":"usd","signed":true},{"label":"Magnet","value":6000,"unit":"price","signed":false},{"label":"Flip","value":null,"unit":"price","signed":false}]}]}"##
        );
        lane.drop_instance(id);

        let def = lane
            .compile("bars.ts", &barser("own", "", BARS))
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_eq!(
            lane.history(id, bars, &[], false).unwrap().drawings,
            r##"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[],"bars":{"caption":"net by expiry, USD per 1% move","unit":"usd","signed":true,"estimate":true,"categories":[{"label":"Sep 30","sub":"0DTE","value":2480000000},{"label":"Oct 16","sub":"","value":null}]}}"##
        );
        lane.drop_instance(id);
    }

    #[test]
    fn a_ticks_card_and_bars_are_undone_at_the_next_tick() {
        let lane = Lane::shared();
        let bars = fixture();
        let n = bars.len();
        let bar = bars[n - 2];
        let high = Bar {
            close: 2e6,
            high: 2e6,
            ..bar
        };
        let body = "if (bar.close > 1e6) { card(\"top_right\", { values: [{ label: \"C\", value: bar.close, unit: \"count\" }] }); bars({ unit: \"count\", categories: [{ label: \"a\", value: bar.close }] }); }";
        let def = lane
            .compile("tick.ts", &barser("own", "", body))
            .unwrap()
            .def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert_eq!(
            lane.history(id, &bars[..n - 2], &[], false)
                .unwrap()
                .drawings,
            NO_DRAWINGS
        );
        let one = drawn(&lane.step(id, &high, &[], false).unwrap().drawings.unwrap());
        assert_eq!(one["cards"][0]["values"][0]["value"], 2e6);
        assert_eq!(one["bars"]["categories"][0]["value"], 2e6);
        let back = lane.step(id, &bar, &[], false).unwrap().drawings;
        assert_eq!(
            back.as_deref(),
            Some(NO_DRAWINGS),
            "the tick's drawings vanished"
        );
        let kept = lane.step(id, &high, &[], true).unwrap().drawings.unwrap();
        assert_eq!(drawn(&kept), one);
        lane.drop_instance(id);
    }

    #[test]
    fn a_card_and_a_table_share_a_position() {
        let src = drawer(
            "",
            "",
            "if (ctx.index === 0) { table.new(\"top_left\", 1, 1); card(\"top_left\", { values: [{ label: \"A\", value: 1, unit: \"ratio\" }] }); }\n\
             if (ctx.index === 1) { table.new(\"top_left\", 1, 1); card(\"top_right\", { values: [{ label: \"B\", value: 2, unit: \"ratio\" }] }); table.new(\"top_right\", 1, 1); }",
        );
        let lane = Lane::shared();
        let def = lane.compile("share.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let d = drawn(
            &lane
                .history(id, &fixture()[..1], &[], false)
                .unwrap()
                .drawings,
        );
        assert_eq!(d["tables"].as_array().unwrap().len(), 0);
        assert_eq!(d["cards"][0]["position"], "top_left");
        lane.drop_instance(id);

        let def = lane.compile("share.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let d = drawn(
            &lane
                .history(id, &fixture()[..2], &[], false)
                .unwrap()
                .drawings,
        );
        assert!(d.get("cards").is_none(), "{d}");
        assert_eq!(d["tables"].as_array().unwrap().len(), 2);
        lane.drop_instance(id);
    }

    #[test]
    fn card_and_bars_refuse_what_they_cannot_draw() {
        let lane = Lane::shared();
        let bars = fixture();
        let one = "{ label: \"A\", value: 1, unit: \"usd\" }";
        let spec = |v: &str| format!("card(\"top_left\", {{ values: [{v}] }});");
        let long = |n: usize| format!("\"x\".repeat({n})");
        let slice = "bars({ unit: \"usd\", categories: [{ label: \"a\", value: 1 }] });";
        for (pane, plots, call, why) in [
            (
                "own",
                "",
                "card(\"top_left\", { values: [] });".to_string(),
                "card: values holds 1 to 12, not 0",
            ),
            (
                "own",
                "",
                format!("card(\"top_left\", {{ values: Array(13).fill({one}) }});"),
                "card: values holds 1 to 12, not 13",
            ),
            (
                "own",
                "",
                "bars({ unit: \"usd\", categories: [] });".to_string(),
                "bars: categories holds 1 to 50, not 0",
            ),
            (
                "own",
                "",
                "bars({ unit: \"usd\", categories: Array(51).fill({ label: \"a\", value: 1 }) });"
                    .to_string(),
                "bars: categories holds 1 to 50, not 51",
            ),
            (
                "own",
                "",
                spec("{ label: \"A\", value: \"1\" as any, unit: \"usd\" }"),
                "card: values[0].value is not a number",
            ),
            (
                "own",
                "",
                "bars({ unit: \"usd\", categories: [{ label: \"a\", value: null as any }] });"
                    .to_string(),
                "bars: categories[0].value is not a number",
            ),
            (
                "own",
                "",
                spec(&format!(
                    "{one}, {{ label: {}, value: 1, unit: \"usd\" }}",
                    long(65)
                )),
                "card: values[1].label is 1 to 64 characters, not 65",
            ),
            (
                "own",
                "",
                spec("{ label: \"\", value: 1, unit: \"usd\" }"),
                "card: values[0].label is 1 to 64 characters, not 0",
            ),
            (
                "own",
                "",
                format!(
                    "card(\"top_left\", {{ values: [{one}], pill: {{ text: {}, tone: \"neutral\" }} }});",
                    long(33)
                ),
                "card: pill.text is 1 to 32 characters, not 33",
            ),
            (
                "own",
                "",
                format!(
                    "card(\"top_left\", {{ values: [{one}], caption: {} }});",
                    long(129)
                ),
                "card: caption is 0 to 128 characters, not 129",
            ),
            (
                "own",
                "",
                format!(
                    "bars({{ unit: \"usd\", categories: [{{ label: \"a\", sub: {}, value: 1 }}] }});",
                    long(33)
                ),
                "bars: categories[0].sub is 0 to 32 characters, not 33",
            ),
            (
                "own",
                "",
                format!(
                    "bars({{ unit: \"usd\", categories: [{{ label: {}, value: 1 }}] }});",
                    long(33)
                ),
                "bars: categories[0].label is 1 to 32 characters, not 33",
            ),
            (
                "own",
                "",
                spec("{ label: \"A\", value: 1, unit: \"usd2\" as any }"),
                "card: unknown unit usd2",
            ),
            (
                "own",
                "",
                format!(
                    "card(\"top_left\", {{ values: [{one}], pill: {{ text: \"p\", tone: \"red\" as any }} }});"
                ),
                "card: unknown tone red",
            ),
            (
                "own",
                "",
                format!("card(\"nowhere\" as any, {{ values: [{one}] }});"),
                "card: unknown position nowhere",
            ),
            (
                "own",
                "",
                spec("{ label: \"A\", value: 1, unit: \"usd\", signed: 1 as any }"),
                "card: values[0].signed is true or false",
            ),
            (
                "own",
                "",
                format!(
                    "card(\"top_left\", {{ values: [{one}], estimate: \"yes\" as any }});"
                ),
                "card: estimate is true or false",
            ),
            (
                "own",
                "",
                "bars({ unit: \"usd\", signed: 0 as any, categories: [{ label: \"a\", value: 1 }] });"
                    .to_string(),
                "bars: signed is true or false",
            ),
            (
                "price",
                "plots: { v: plot.line() },",
                slice.to_string(),
                "bars: a bars panel draws in a pane of its own: set pane \"own\"",
            ),
            (
                "own",
                "plots: { v: plot.line() },",
                slice.to_string(),
                "bars: a definition with plots cannot draw a bars panel",
            ),
            (
                "own",
                "plots: { v: plot.levels([1]) },",
                "bars(null);".to_string(),
                "bars: a definition with plots cannot draw a bars panel",
            ),
        ] {
            let src = barser(pane, plots, &call);
            let def = lane.compile("bad.ts", &src).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, &bars[..1], &[], false).unwrap_err();
            assert!(fault.message.ends_with(why), "{call}: {fault:?}");
            lane.drop_instance(id);
        }
    }

    /// The one string limit is 40960 UTF-16 units (`str.length` counts a surrogate pair as two): 20480 emoji fit, 20481 do not.
    #[test]
    fn a_cells_limit_is_40960_utf16_units() {
        let lane = Lane::shared();
        let bars = &fixture()[..1];
        let cell = |n: usize| {
            let body = format!(
                "table.new(\"top_left\", 1, 1).cell(0, 0, {{ text: \"\\u{{1F600}}\".repeat({n}) }});"
            );
            let def = lane.compile("cell.ts", &drawer("", "", &body)).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let r = lane.history(id, bars, &[], false);
            lane.drop_instance(id);
            r
        };
        let d = drawn(&cell(20480).unwrap().drawings);
        let text = d["tables"][0]["cells"][0]["text"].as_str().unwrap();
        assert_eq!(text.encode_utf16().count(), 40960);
        let fault = cell(20481).unwrap_err();
        assert!(
            fault
                .message
                .ends_with("table.cell: String is too long (40962), max allowed length is 40960."),
            "{fault:?}"
        );
    }

    /// A re-run of `setup` drops the last run's drawings before its commit, so one refused at the commit holds none of them.
    #[test]
    fn a_rerun_of_setup_drops_the_last_runs_drawings_before_its_commit() {
        // Runs 1 and 2 (the instance, the first history) commit; run 3's state holds a function, refused at the commit.
        let src = "import { indicator, line, plot } from \"@taji/indicators\";\nlet runs = 0;\n\
export default indicator({ name: \"r\", pane: \"price\", plots: { v: plot.line() },\n\
  setup: () => { runs += 1; return { f: runs === 3 ? ((() => 1) as any) : null }; },\n\
  next(bar, s, { ctx }) { if (ctx.index === 5) line.new({ x1: bar.time, y1: 1, x2: bar.time, y2: 2, xloc: \"bar_time\" }); return { v: bar.close }; } });\n";
        let lane = Lane::shared();
        let bars = fixture();
        let def = lane.compile("rerun.ts", src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let first = lane.history(id, &bars[..10], &[], false).unwrap().drawings;
        assert_eq!(drawn(&first)["lines"].as_array().unwrap().len(), 1);
        let fault = lane.history(id, &bars[..10], &[], false).unwrap_err();
        assert!(
            fault.message.contains("state holds a function"),
            "{fault:?}"
        );
        assert_eq!(
            lane.step(id, &bars[10], &[], false)
                .unwrap()
                .drawings
                .as_deref(),
            Some(NO_DRAWINGS),
            "the first run's line is gone"
        );
        lane.drop_instance(id);
    }

    /// A deleted or evicted handle of every kind: `get` is null; `set`, `delete` and a table's `cell` and `clear` do nothing,
    /// and no op on one moves the drawings.
    #[test]
    fn a_gone_handle_of_every_kind_gets_null_and_writes_nothing() {
        let src = drawer(
            "max_lines: 1, max_labels: 1, max_boxes: 1, max_polylines: 1,",
            "",
            "const xloc = \"bar_time\" as const, x = bar.time;\n\
             const make = () => [line.new({ x1: x, y1: 1, x2: x, y2: 2, xloc }), label.new({ x, y: 1, xloc }),\n\
               box.new({ left: x, top: 2, right: x, bottom: 1, xloc }), polyline.new({ points: [{ x, y: 1 }], xloc })] as any[];\n\
             const poke = (hs: any[]) => { for (const h of hs) { if (h.get() !== null) throw new Error(`${h.kind} ${h.id} held`);\n\
               if (h.set) h.set({ text: \"set\", y2: 9, top: 9 }); h.delete(); } };\n\
             if (ctx.index === 0) { const hs = make(); for (const h of hs) h.delete(); poke(hs);\n\
               const t = table.new(\"top_left\", 1, 1); t.delete(); t.cell(0, 0, { text: \"set\" }); t.clear(); t.delete();\n\
               s.t = make(); for (let i = 0; i < 6; i++) make(); poke(s.t); }\n\
             if (ctx.index === 1) poke(s.t);",
        );
        let lane = Lane::shared();
        let bars = fixture();
        let def = lane.compile("gone.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let d = lane.history(id, &bars[..1], &[], false).unwrap().drawings;
        let v = drawn(&d);
        for kind in ["lines", "labels", "boxes", "polylines"] {
            assert_eq!(
                v[kind].as_array().unwrap().len(),
                1,
                "the newest of seven: {d}"
            );
        }
        assert_eq!(v["tables"], json!([]));
        assert!(!d.contains("\"set\"") && !d.contains(":9,"), "{d}");
        assert_eq!(lane.step(id, &bars[1], &[], false).unwrap().drawings, None);
        lane.drop_instance(id);
    }

    #[test]
    fn each_drawing_validation_throws_with_its_message() {
        let lane = Lane::shared();
        let bars = &fixture()[..2];
        let ok = "x1: 1, y1: 1, x2: 2, y2: 2";
        for (call, why) in [
            (
                "line.new({ x1: NaN, y1: 1, x2: 2, y2: 2, xloc: \"bar_time\" })".to_string(),
                "line.new: x1 NaN is not finite",
            ),
            (
                "line.new({ x1: 1, y1: Infinity, x2: 2, y2: 2 })".into(),
                "line.new: y1 Infinity is not finite",
            ),
            (
                "line.new({ x1: 1, y1: 1, x2: 2 } as any)".into(),
                "line.new: y2 undefined is not finite",
            ),
            (
                format!("line.new({{ {ok}, color: \"red\" }})"),
                "line.new: colour red is not #rrggbb or #rrggbbaa",
            ),
            (
                format!("line.new({{ {ok}, width: 5 }})"),
                "line.new: width 5 outside 1..4",
            ),
            (
                format!("line.new({{ {ok}, style: \"wavy\" }})"),
                "line.new: unknown style wavy",
            ),
            (
                format!("line.new({{ {ok} }}).set({{ width: 0 }})"),
                "line.set: width 0 outside 1..4",
            ),
            (
                format!("line.new({{ {ok}, xloc: \"bar_time\" }}).set({{ x2: NaN }})"),
                "line.set: x2 NaN is not finite",
            ),
            (
                "table.new(\"top\", 1, 1)".into(),
                "table.new: unknown position top",
            ),
            (
                "table.new(\"top_left\", 21, 1)".into(),
                "table.new: columns 21 outside 1..20",
            ),
            (
                "table.new(\"top_left\", 1, 0)".into(),
                "table.new: rows 0 outside 1..100",
            ),
            (
                "table.new(\"top_left\", 1, 1, { bg: \"blue\" })".into(),
                "table.new: colour blue is not #rrggbb or #rrggbbaa",
            ),
            (
                "table.new(\"top_left\", 2, 2).cell(2, 0, { text: \"\" })".into(),
                "table.cell: column 2 outside 0..1",
            ),
            (
                "table.new(\"top_left\", 2, 2).cell(0, 2, { text: \"\" })".into(),
                "table.cell: row 2 outside 0..1",
            ),
            (
                "table.new(\"top_left\", 1, 1).cell(0, 0, { text: \"\", halign: \"middle\" })"
                    .into(),
                "table.cell: unknown halign middle",
            ),
            (
                "table.new(\"top_left\", 1, 1).cell(0, 0, { text: \"\", size: \"big\" })".into(),
                "table.cell: unknown size big",
            ),
            (
                "table.new(\"top_left\", 1, 1).cell(0, 0, { text: \"\", color: \"#12345\" })"
                    .into(),
                "table.cell: colour #12345 is not #rrggbb or #rrggbbaa",
            ),
            (
                "table.new(\"top_left\", 1, 1).cell(0, 0, { text: \"x\".repeat(40961) })".into(),
                "table.cell: String is too long (40961), max allowed length is 40960.",
            ),
            (
                "table.new(\"top_left\", 1, 1, { frame_width: -1 })".into(),
                "table.new: frame_width -1 is not a whole number from 0",
            ),
        ] {
            let def = lane
                .compile("bad.ts", &drawer("", "", &format!("{call};")))
                .unwrap()
                .def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, bars, &[], false).unwrap_err();
            assert!(fault.message.ends_with(why), "{call}: {fault:?}");
            lane.drop_instance(id);
        }
        let def = lane
            .compile(
                "setup.ts",
                &drawer("", &format!("line.new({{ {ok} }});"), ""),
            )
            .unwrap()
            .def;
        let fault = lane.instance(def, &Value::Null).unwrap_err();
        assert!(
            fault.message.ends_with("line.new in next only"),
            "{fault:?}"
        );
        let d = refused(
            "import { indicator, table } from \"@taji/indicators\";\ntable.new(\"top_left\", 1, 1);\n\
export default indicator({ name: \"t\", pane: \"own\", setup: () => ({}), next: () => ({}) });\n",
        );
        assert!(d.message.ends_with("table.new in next only"), "{d:?}");
    }

    #[test]
    fn a_zero_output_script_returns_no_value_column_and_its_drawings() {
        let src = "import { indicator, line } from \"@taji/indicators\";\n\
export default indicator({ name: \"z\", pane: \"price\", setup: () => ({}),\n\
  next(bar) { if (bar.close > bar.open) line.new({ x1: bar.time, y1: bar.low, x2: bar.time, y2: bar.high, xloc: \"bar_time\" }); } });\n";
        let lane = Lane::shared();
        let compiled = lane.compile("zero.ts", src).unwrap();
        assert_eq!(compiled.manifest.outputs().count(), 0);
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let bars = fixture();
        let batch = lane.history(id, bars, &[], false).unwrap();
        assert!(batch.values.is_empty() && batch.paints.is_empty());
        // One line per up bar, 56 held trimmed to `max_lines` 50.
        let made = bars.iter().filter(|b| b.close > b.open).count();
        assert!(made >= 56);
        assert_eq!(
            drawn(&batch.drawings)["lines"].as_array().unwrap().len(),
            50 + (made - 56) % 6,
            "{}",
            batch.drawings
        );
        let row = lane.step(id, &bars[0], &[], false).unwrap();
        assert!(row.values.is_empty() && row.paints.is_empty());
        lane.drop_instance(id);
    }

    pub(crate) fn script_with(
        inputs: &str,
        data: &str,
        plots: &str,
        setup: &str,
        next: &str,
    ) -> String {
        format!(
            "import {{ data, indicator, input, plot }} from \"@taji/indicators\";\n\
export default indicator({{ name: \"fed\", pane: \"own\", inputs: {{ {inputs} }}, data: {{ {data} }},\n\
  plots: {{ {plots} }}, setup: ({{ inputs }}) => ({setup}),\n\
  next(bar, s, {{ inputs, data }}) {{ {next} }} }});\n"
        )
    }

    fn src_script(setup: &str) -> String {
        script_with(
            "src: input.source(\"hl2\")",
            "",
            "v: plot.line()",
            setup,
            "return { v: inputs.src };",
        )
    }

    fn rows(feeds: &[Vec<f64>], i: usize) -> Vec<f64> {
        feeds.iter().map(|c| c[i]).collect()
    }

    /// Over 30 bars: history equals `want`; then history to 20 and, per bar
    /// after, a tick on bar i−20's feed, a tick and a close on bar i's.
    fn feeds_read(source: &str, feeds: &[Vec<f64>], want: &[Vec<f64>]) {
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let def = lane.compile("fed.ts", source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let got = lane.history(id, bars, feeds, false).unwrap().values;
        assert_eq!(got.len(), want.len());
        for (k, col) in got.iter().enumerate() {
            assert_bitwise(col, &want[k], "history");
        }
        let head: Vec<Vec<f64>> = feeds.iter().map(|c| c[..20].to_vec()).collect();
        lane.history(id, &bars[..20], &head, false).unwrap();
        for (i, bar) in bars.iter().enumerate().skip(20) {
            for (j, closed) in [(i - 20, false), (i, false), (i, true)] {
                let got = lane.step(id, bar, &rows(feeds, j), closed).unwrap().values;
                for (k, &x) in got.iter().enumerate() {
                    let w = want[k][j];
                    assert!(same(x, w), "bar {i} feed {j} col {k}: got {x}, want {w}");
                }
            }
        }
        lane.drop_instance(id);
    }

    #[test]
    fn a_source_input_reads_its_feed() {
        let col: Vec<f64> = (0..30)
            .map(|i| match i % 7 {
                3 => f64::NAN,
                _ => (f64::from(i) * 1.37).sin() * 1e3,
            })
            .collect();
        let feeds = [col];
        feeds_read(&src_script("{}"), &feeds, &feeds);
    }

    #[test]
    fn an_anchor_input_reads_starts_and_period_start() {
        let starts: Vec<f64> = (0..30)
            .map(|i| match i {
                0 => f64::NAN,
                _ => f64::from(u8::from(i % 5 == 0)),
            })
            .collect();
        let period: Vec<f64> = (0..30)
            .map(|i| match i {
                0..5 => f64::NAN,
                _ => f64::from(20_240_100 + i / 5),
            })
            .collect();
        let src = script_with(
            "a: input.anchor(\"week\")",
            "",
            "s: plot.line(), p: plot.line()",
            "{}",
            "return { s: inputs.a.starts ? 1 : 0, p: inputs.a.period_start };",
        );
        let shown: Vec<f64> = starts
            .iter()
            .map(|&x| f64::from(u8::from(x == 1.0)))
            .collect();
        feeds_read(&src, &[starts, period.clone()], &[shown, period]);
    }

    /// An anchor object kept in state is its own bar's, not a view of the current row.
    #[test]
    fn an_anchor_kept_in_state_keeps_its_bar() {
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let starts: Vec<f64> = (0..30).map(|i| f64::from(u8::from(i % 5 == 0))).collect();
        let period: Vec<f64> = (0..30).map(|i| f64::from(20_240_100 + i / 5)).collect();
        let src = script_with(
            "a: input.anchor(\"week\")",
            "",
            "p: plot.line()",
            "({ kept: null as any })",
            "const was = s.kept; s.kept = inputs.a; return { p: was === null ? NaN : was.period_start };",
        );
        let feeds = [starts, period.clone()];
        let def = lane.compile("kept.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let got = lane.history(id, bars, &feeds, false).unwrap().values;
        let prev: Vec<f64> = (0..30)
            .map(|i| if i == 0 { f64::NAN } else { period[i - 1] })
            .collect();
        assert_bitwise(&got[0], &prev, "history");
        lane.drop_instance(id);
    }

    /// The feed of an hourly series at depth 1 over `n` 15m bars: `time open
    /// high low close volume changed` of `.last`, a new hour every fourth bar,
    /// NaN before bar 4; then no `.forming`, not nesting, not finer.
    pub(crate) fn hourly(n: usize) -> Vec<Vec<f64>> {
        let col = |f: fn(f64) -> f64| -> Vec<f64> {
            (0..n)
                .map(|i| match i {
                    0..4 => f64::NAN,
                    _ => f((i / 4) as f64),
                })
                .collect()
        };
        let mut cols = vec![
            col(|g| 1_705_680_000.0 + 3600.0 * g),
            col(|g| 100.0 + g),
            col(|g| 101.0 + g),
            col(|g| 99.0 + g),
            col(|g| 100.0 + 0.5 * g),
            col(|g| 1000.0 * g),
        ];
        cols.push(
            (0..n)
                .map(|i| f64::from(u8::from(i >= 4 && i % 4 == 0)))
                .collect(),
        );
        cols.extend(vec![vec![f64::NAN; n]; 6]);
        cols.push(vec![0.0; n]);
        cols.push(vec![f64::NAN; n]);
        cols
    }

    fn bars_feed() -> Vec<Vec<f64>> {
        hourly(30)
    }

    #[test]
    fn a_data_series_reads_last_and_changed() {
        let feed = bars_feed();
        let src = script_with(
            "",
            "d: data.bars({ interval: \"1h\" })",
            "c: plot.line(), ch: plot.line()",
            "{}",
            "return { c: data.d.last.close, ch: data.d.changed ? 1 : 0 };",
        );
        let changed: Vec<f64> = feed[6]
            .iter()
            .map(|&x| f64::from(u8::from(x == 1.0)))
            .collect();
        assert!(feed[4][..4].iter().all(|x| x.is_nan()));
        feeds_read(&src, &feed, &[feed[4].clone(), changed]);
    }

    /// A depth-2 series' feed over 30 bars: column j of bar i is `1000 j + i`,
    /// nesting (its `nests` column 1) where `nests`, not finer.
    fn deep(nests: bool) -> Vec<Vec<f64>> {
        let mut cols: Vec<Vec<f64>> = (0..19)
            .map(|j| (0..30).map(|i| f64::from(1000 * j + i)).collect())
            .collect();
        cols.push(vec![f64::from(u8::from(nests)); 30]);
        cols.push(vec![f64::NAN; 30]);
        cols
    }

    const DEEP: &str = "d: data.bars({ interval: \"1h\", depth: 2 })";

    #[test]
    fn a_data_series_reads_at_k_and_forming() {
        let feed = deep(true);
        let src = script_with(
            "",
            DEEP,
            "a0: plot.line(), a1: plot.line(), ft: plot.line(), fh: plot.line()",
            "{}",
            "const f = data.d.forming; return { a0: data.d.at(0).close, a1: data.d.at(1).close, ft: f.time, fh: f.high };",
        );
        feeds_read(
            &src,
            &feed,
            &[
                feed[4].clone(),
                feed[11].clone(),
                feed[13].clone(),
                feed[15].clone(),
            ],
        );
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let def = lane.compile("deep.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        assert!(lane.history(id, bars, &feed, false).unwrap().repaints);
        lane.drop_instance(id);
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, bars, &deep(false), false).unwrap_err();
        assert!(
            fault
                .message
                .ends_with("data.d.forming: the chart's bars do not nest in 1h"),
            "{fault:?}"
        );
        lane.drop_instance(id);

        let at = |k: &str| {
            let src = script_with(
                "",
                DEEP,
                "v: plot.line()",
                "{}",
                &format!("return {{ v: data.d.at({k}).close }};"),
            );
            let def = lane.compile("at.ts", &src).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let got = lane.history(id, bars, &feed, false);
            lane.drop_instance(id);
            got
        };
        for k in ["2", "-1", "0.5"] {
            let fault = at(k).unwrap_err();
            assert!(
                fault.message.ends_with(&format!(
                    "data.d.at({k}): k outside 0..1; data.bars({{ depth }}) reaches further"
                )),
                "{fault:?}"
            );
        }
        let read = at("1").unwrap();
        assert_bitwise(&read.values[0], &feed[11], "at(1)");
        assert!(!read.repaints);
    }

    /// A finer series over 30 bars: bar i holds i % 4 intrabars, the k-th's
    /// six values `100 i + 10 k + field`; every other column NaN or 0.
    fn finer() -> (Vec<Vec<f64>>, Vec<f64>) {
        let mut cols = vec![vec![f64::NAN; 30]; 15];
        cols[6] = vec![0.0; 30];
        cols[13] = vec![0.0; 30];
        let mut pool = Vec::new();
        for (i, cell) in cols[14].iter_mut().enumerate() {
            let n = i % 4;
            *cell = n as f64;
            for k in 0..n {
                pool.extend((0..6).map(|f| (100 * i + 10 * k + f) as f64));
            }
        }
        (cols, pool)
    }

    /// `.intrabars` is the bar's own intrabars, oldest first, through
    /// history, ticks and closes alike; `.last`, `.changed`, `.at` and
    /// `.forming` throw naming it, and `.intrabars` on a series not finer
    /// throws.
    #[test]
    fn a_finer_series_reads_its_intrabars_and_nothing_else() {
        let src = script_with(
            "",
            "d: data.bars({ interval: \"1m\" })",
            "n: plot.line(), t0: plot.line(), c1: plot.line(), v2: plot.line()",
            "{}",
            "const b = data.d.intrabars; if (!Object.isFrozen(b) || !(b.length === 0 || Object.isFrozen(b[0]))) throw new Error(\"thawed\");\n\
             return { n: b.length, t0: b[0]?.time ?? NaN, c1: b[1]?.close ?? NaN, v2: b[2]?.volume ?? NaN };",
        );
        let (cols, pool) = finer();
        let field = |k: usize, f: usize| -> Vec<f64> {
            (0..30)
                .map(|i| {
                    if k < i % 4 {
                        (100 * i + 10 * k + f) as f64
                    } else {
                        f64::NAN
                    }
                })
                .collect()
        };
        let count = (0..30).map(|i| (i % 4) as f64).collect();
        let want = [count, field(0, 0), field(1, 4), field(2, 5)];
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let def = lane.compile("finer.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let mut feeds = cols.clone();
        feeds.push(pool.clone());
        let got = lane.history(id, bars, &feeds, false).unwrap().values;
        for (k, col) in got.iter().enumerate() {
            assert_bitwise(col, &want[k], "history");
        }
        let head = (0..30).map(|i| (i % 4) * 6).take(20).sum::<usize>();
        let mut short: Vec<Vec<f64>> = cols.iter().map(|c| c[..20].to_vec()).collect();
        short.push(pool[..head].to_vec());
        lane.history(id, &bars[..20], &short, false).unwrap();
        let mut at = head;
        for (i, bar) in bars.iter().enumerate().skip(20) {
            let mut row = rows(&cols, i);
            let n = 6 * (i % 4);
            row.extend(&pool[at..at + n]);
            at += n;
            for closed in [false, true] {
                let got = lane.step(id, bar, &row, closed).unwrap().values;
                for (k, &x) in got.iter().enumerate() {
                    assert!(same(x, want[k][i]), "bar {i} col {k}: got {x}");
                }
            }
        }
        lane.drop_instance(id);
        for read in ["last", "changed", "at(0)", "forming"] {
            let src = script_with(
                "",
                "d: data.bars({ interval: \"1m\" })",
                "v: plot.line()",
                "{}",
                &format!("const x: any = data.d.{read}; return {{ v: 1 }};"),
            );
            let def = lane.compile("coarse.ts", &src).unwrap().def;
            let id = lane.instance(def, &Value::Null).unwrap();
            let fault = lane.history(id, bars, &feeds, false).unwrap_err();
            lane.drop_instance(id);
            assert!(
                fault.message.ends_with(&format!(
                    "data.d.{read}: 1m is finer than the interval it computes on: read data.d.intrabars"
                )),
                "{fault:?}"
            );
        }
        let def = lane.compile("finer.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fault = lane.history(id, bars, &bars_feed(), false).unwrap_err();
        lane.drop_instance(id);
        assert!(
            fault
                .message
                .ends_with("data.d.intrabars: 1m is not finer than the interval it computes on"),
            "{fault:?}"
        );
    }

    /// A product entry's `.last` is its newest row until another comes, a tick's
    /// undone by the next; `.changed` where one came; `.rows` the bar's own,
    /// oldest first; a list column a `Float64Array`, a bool a boolean or null.
    #[test]
    fn a_product_entry_reads_last_changed_and_rows() {
        let src = script_with(
            "",
            "p: data.product(\"toy.levels\")",
            "a: plot.line(), b: plot.line(), c: plot.line(), d: plot.line(), e: plot.line(), f: plot.line()",
            "{}",
            "const l = data.p.last; const r = data.p.rows;\n\
             if (!Object.isFrozen(r) || !Object.isFrozen(l)) throw new Error(\"thawed\");\n\
             return { a: l.n, b: data.p.changed ? 1 : 0, c: r.length, d: r.length ? r[0].n : NaN,\n\
               e: l.value instanceof Float64Array ? l.value[1] : NaN, f: l.up === null ? -1 : l.up ? 1 : 0 };",
        );
        // Columns `value` (a list), `n`, `up` (a bool, null at k % 5 == 4).
        let row = |k: usize| {
            let up = if k % 5 == 4 {
                f64::NAN
            } else {
                f64::from(u8::from(k.is_multiple_of(2)))
            };
            vec![2.0, k as f64, k as f64 + 0.5, k as f64, up]
        };
        // Bar 0 holds `.last` alone (row 100); every third bar after, rows 2i and 2i + 1.
        let bar = |i: usize| -> (usize, Vec<usize>) {
            match i {
                0 => (0, vec![100]),
                _ if i.is_multiple_of(3) => (2, vec![2 * i, 2 * i + 1]),
                _ => (0, Vec::new()),
            }
        };
        let segment = |i: usize| -> (Vec<f64>, Vec<f64>) {
            let (n, held) = bar(i);
            let fixed = vec![n as f64, held.len() as f64, 0.0];
            (fixed, held.into_iter().flat_map(row).collect())
        };
        let mut want = vec![Vec::new(); 6];
        let mut last = 0;
        for i in 0..30 {
            let (n, held) = bar(i);
            last = held.last().copied().unwrap_or(last);
            let up = if last % 5 == 4 {
                -1.0
            } else {
                f64::from(u8::from(last % 2 == 0))
            };
            let first = if n > 0 { held[0] as f64 } else { f64::NAN };
            let cells = [
                last as f64,
                f64::from(u8::from(!held.is_empty())),
                n as f64,
                first,
                last as f64 + 0.5,
                up,
            ];
            for (col, x) in want.iter_mut().zip(cells) {
                col.push(x);
            }
        }
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let def = lane.compile("product.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let columns =
            serde_json::json!({ "p": [["value", "list"], ["n", "number"], ["up", "bool"]] });
        lane.columns(id, &columns).unwrap();
        let history = |to: usize| -> Vec<Vec<f64>> {
            let mut feeds = vec![Vec::new(); 4];
            for i in 0..to {
                let (fixed, pool) = segment(i);
                for (col, x) in feeds.iter_mut().zip(fixed) {
                    col.push(x);
                }
                feeds[3].extend(pool);
            }
            feeds
        };
        let got = lane.history(id, bars, &history(30), false).unwrap().values;
        for (k, col) in got.iter().enumerate() {
            assert_bitwise(col, &want[k], "history");
        }
        lane.history(id, &bars[..20], &history(20), false).unwrap();
        for (i, b) in bars.iter().enumerate().skip(20) {
            let (fixed, pool) = segment(i);
            let mut feed = fixed;
            feed.extend(pool);
            // A tick with no row first: `.last` is the bar before's.
            let quiet = lane.step(id, b, &[0.0, 0.0, 0.0], false).unwrap().values;
            assert_eq!(
                (quiet[0], quiet[1], quiet[2]),
                (want[0][i - 1], 0.0, 0.0),
                "bar {i}"
            );
            for closed in [false, true] {
                let got = lane.step(id, b, &feed, closed).unwrap().values;
                for (k, &x) in got.iter().enumerate() {
                    assert!(same(x, want[k][i]), "bar {i} col {k}: got {x}");
                }
            }
        }
        lane.drop_instance(id);
    }

    /// `last` in state commits as plain numbers, which a restored tick reads.
    #[test]
    fn a_committed_data_view_is_a_plain_snapshot() {
        let src = script_with(
            "",
            "d: data.bars()",
            "v: plot.line(), plain: plot.line()",
            "({ last: null as any })",
            "const was = s.last; s.last = data.d.last;\n\
             const plain = was !== null && typeof Object.getOwnPropertyDescriptor(was, \"close\")?.value === \"number\";\n\
             return { v: was === null ? NaN : was.close, plain: plain ? 1 : 0 };",
        );
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let feed = bars_feed();
        let def = lane.compile("snap.ts", &src).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let head: Vec<Vec<f64>> = feed.iter().map(|c| c[..29].to_vec()).collect();
        lane.history(id, &bars[..29], &head, false).unwrap();
        let mut tick = rows(&feed, 29);
        tick[4] = 999.0;
        lane.step(id, &bars[29], &tick, false).unwrap();
        let restored = lane.step(id, &bars[29], &tick, false).unwrap().values;
        assert_eq!(restored, [feed[4][28], 1.0]);
        lane.drop_instance(id);
    }

    #[test]
    fn a_per_bar_input_read_in_setup_faults() {
        let lane = Lane::shared();
        let def = lane
            .compile("setup_src.ts", &src_script("{ x: inputs.src }"))
            .unwrap()
            .def;
        let fault = lane.instance(def, &Value::Null).unwrap_err();
        assert_eq!((fault.kind, fault.at), (FaultKind::Threw, None));
        assert!(
            fault
                .message
                .ends_with("inputs.src is a per-bar value: read it in next"),
            "{fault:?}"
        );
    }

    #[test]
    fn a_wrong_feed_width_faults_and_the_lane_goes_on() {
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let def = lane.compile("width.ts", &src_script("{}")).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let col: Vec<f64> = bars.iter().map(|b| b.close).collect();
        for feeds in [
            vec![],
            vec![col[..29].to_vec()],
            vec![col.clone(), col.clone(), col.clone()],
        ] {
            let fault = lane.history(id, bars, &feeds, false).unwrap_err();
            assert_eq!(
                (fault.kind, fault.message.as_str()),
                (FaultKind::Threw, "feeds: expected 1 columns of 30")
            );
        }
        let fault = lane.step(id, &bars[0], &[], false).unwrap_err();
        assert_eq!(fault.message, "feeds: expected 1 columns of 1");
        let got = lane
            .history(id, bars, std::slice::from_ref(&col), false)
            .unwrap()
            .values;
        assert_bitwise(&got[0], &col, "after a wrong width");
        lane.drop_instance(id);
    }

    pub(crate) const PREV: &str = "import { data, indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"prev\", pane: \"own\", data: { d: data.bars({ interval: \"1h\" }) },\n\
  plots: { v: plot.line() }, setup: () => ({ prev: null as any, cur: null as any }),\n\
  next(bar, s, { data }) { if (data.d.changed) s.prev = s.cur; s.cur = data.d.last; return { v: s.prev?.close ?? NaN }; } });\n";

    /// A stored `last` keeps its values: history equals history to 20, then per
    /// bar a tick on a moved feed, a tick and a close on its own, each tick equal
    /// to a fresh history ending in it as the forming tail.
    #[test]
    fn a_stored_last_keeps_its_values() {
        let lane = Lane::shared();
        let bars = &fixture()[..30];
        let feed = hourly(30);
        let def = lane.compile("prev.ts", PREV).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fresh = lane.instance(def, &Value::Null).unwrap();
        let want = lane.history(id, bars, &feed, false).unwrap().values;
        let shown: Vec<f64> = (0..30)
            .map(|i| match i {
                0..8 => f64::NAN,
                _ => feed[4][4 * (i / 4) - 1],
            })
            .collect();
        assert_bitwise(&want[0], &shown, "the previous hour's close");
        let head: Vec<Vec<f64>> = feed.iter().map(|c| c[..20].to_vec()).collect();
        lane.history(id, &bars[..20], &head, false).unwrap();
        for (i, bar) in bars.iter().enumerate().skip(20) {
            let mut moved = rows(&feed, i);
            moved[4] += 1000.0;
            moved[6] = 1.0;
            for tick in [moved, rows(&feed, i)] {
                let got = lane.step(id, bar, &tick, false).unwrap().values;
                let mut cols: Vec<Vec<f64>> = feed.iter().map(|c| c[..i].to_vec()).collect();
                for (c, &x) in cols.iter_mut().zip(&tick) {
                    c.push(x);
                }
                let tailed = lane
                    .history(fresh, &bars[..=i], &cols, true)
                    .unwrap()
                    .values;
                assert!(
                    same(got[0], tailed[0][i]),
                    "tick {i}: {} vs {}",
                    got[0],
                    tailed[0][i]
                );
            }
            let got = lane.step(id, bar, &rows(&feed, i), true).unwrap().values;
            assert!(
                same(got[0], want[0][i]),
                "close {i}: {} vs {}",
                got[0],
                want[0][i]
            );
        }
        lane.drop_instance(id);
        lane.drop_instance(fresh);
    }
}
