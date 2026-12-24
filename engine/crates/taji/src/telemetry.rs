//! Latency instrumentation + SLA tracking.
//!
//! Each SLA metric ([`LatencyHistogram`]) counts the samples it is given and
//! warns when one is over its budget. Used by:
//! - `TIME_TO_DRAWABLE_LATENCY`: Subscribe → skeleton dismissed (user-visible
//!   first-paint, at AtomicLoad).
//! - `DEEP_HISTORY_CHUNK_LATENCY`: LoadDeepHistory → merge_historical
//! - `CHART_SET_DATA_MS`: ChartEngine::set_data wall time
//!
//! Warnings go to `log::warn!` under the `taji::telemetry` target.
//!
//! The kernel loop's per-answer and per-turn lines ([`WireTiming`],
//! [`TurnTiming`]) go to [`TIMING`] instead; a step that holds the loop past
//! [`HOLD`] is a line at the default log level ([`LoopWatch::held`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// SLA targets. A sample above target triggers `log::warn!` once per
/// 100 over-budget samples to avoid log spam on a sustained breach.
///
/// Targets derived from competitor baselines + current architecture:
/// - `TIME_TO_DRAWABLE_MS = 500`: cold-load reveal.
/// - `DEEP_HISTORY_MS = 100`: parquet range read + merge_historical. 30-80 ms
///   measured on local NVMe; 100 ms covers fsync pauses.
/// - `CHART_SET_DATA_MS = 5`: engine.set_data on typical bar counts
///   (~1000 bars) runs sub-millisecond; 5 ms catches regressions early.
pub const SLA_TIME_TO_DRAWABLE_MS: u64 = 500;
pub const SLA_DEEP_HISTORY_MS: u64 = 100;
pub const SLA_CHART_SET_DATA_MS: u64 = 5;

/// One SLA metric: sample and over-budget counts for the breach warning.
pub struct LatencyHistogram {
    name: &'static str,
    target_ms: u64,
    total_count: AtomicU64,
    over_budget_count: AtomicU64,
}

impl LatencyHistogram {
    pub const fn new(name: &'static str, target_ms: u64) -> Self {
        Self {
            name,
            target_ms,
            total_count: AtomicU64::new(0),
            over_budget_count: AtomicU64::new(0),
        }
    }

    /// Record a sample. Returns true if within SLA target.
    pub fn record(&self, duration: Duration) -> bool {
        let ms = duration.as_millis() as u64;
        let within_budget = ms <= self.target_ms;

        let total = self.total_count.fetch_add(1, Ordering::Relaxed) + 1;
        if !within_budget {
            let breaches = self.over_budget_count.fetch_add(1, Ordering::Relaxed) + 1;
            // Log once per 100 over-budget samples (plus the first one) —
            // noise floor stays low under a sustained breach; still visible
            // for infrequent spikes.
            if breaches == 1 || breaches.is_multiple_of(100) {
                log::warn!(
                    target: "taji::telemetry",
                    "{} SLA breach: {} ms > {} ms target ({}/{} samples over budget)",
                    self.name, ms, self.target_ms, breaches, total
                );
            }
        }
        within_budget
    }
}

// ── Span timer (RAII) ──────────────────────────────────────────────────────

/// RAII span that records its elapsed time into a histogram when dropped.
///
/// ```ignore
/// let _span = SpanTimer::new(&CHART_SET_DATA_MS);
/// // ... work ...
/// // (span records duration on drop)
/// ```
///
/// `ManualSpanTimer` (below) is used when the span boundaries cross async
/// await points or span multiple functions — call `finish()` explicitly.
pub struct SpanTimer<'a> {
    histogram: &'a LatencyHistogram,
    started_at: Instant,
}

impl<'a> SpanTimer<'a> {
    pub fn new(histogram: &'a LatencyHistogram) -> Self {
        Self {
            histogram,
            started_at: Instant::now(),
        }
    }
}

impl Drop for SpanTimer<'_> {
    fn drop(&mut self) {
        // Don't poison the histogram with panic-unwind samples. A span that
        // ends via panic has an artificially long elapsed time (often
        // seconds) and is not representative of steady-state latency.
        if std::thread::panicking() {
            return;
        }
        let elapsed = self.started_at.elapsed();
        self.histogram.record(elapsed);
    }
}

/// Non-RAII span for cross-function / cross-await boundaries. Construct at
/// the logical start point, move ownership, call `finish()` at the end.
pub struct ManualSpanTimer {
    started_at: Instant,
}

impl ManualSpanTimer {
    pub fn start() -> Self {
        Self {
            started_at: Instant::now(),
        }
    }

    pub fn finish(self, histogram: &LatencyHistogram) -> Duration {
        let elapsed = self.started_at.elapsed();
        histogram.record(elapsed);
        elapsed
    }

    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }
}

// ── Static histogram instances ─────────────────────────────────────────────

/// Cold subscribe: Subscribe command → skeleton dismissed, when AtomicLoad
/// authorizes reveal. User-perceived first-paint. Target ≤500 ms.
pub static TIME_TO_DRAWABLE_LATENCY: LatencyHistogram =
    LatencyHistogram::new("time_to_drawable", SLA_TIME_TO_DRAWABLE_MS);

/// Deep-history chunk: LoadDeepHistory sent → merge_historical returns.
/// Target <100 ms.
pub static DEEP_HISTORY_CHUNK_LATENCY: LatencyHistogram =
    LatencyHistogram::new("deep_history", SLA_DEEP_HISTORY_MS);

/// Chart engine set_data wall time. If this exceeds ~20 ms the UI stutters.
pub static CHART_SET_DATA_MS: LatencyHistogram =
    LatencyHistogram::new("chart_set_data", SLA_CHART_SET_DATA_MS);

/// The kernel loop's own lines: each wire answer, each `turn()`, each pass.
/// Run with `RUST_LOG=info,crate::timing=debug`.
pub const TIMING: &str = "crate::timing";

/// The `turn()` and loop budget: one frame at 60 Hz.
pub const FRAME: Duration = Duration::from_millis(16);

/// How long one of `turn()`'s reconcilers runs before it has a [`TIMING`]
/// line of its own.
pub const RECONCILER_LINE: Duration = Duration::from_millis(1);

/// What the active Desk's charts hold, beside a reconciler's line. Every
/// reconciler's line counts the active Desk alone, as `indicators` and
/// `mark_panes` work over it alone; `resize` sizes every Desk.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChartLoad {
    pub panes: usize,
    pub bars: usize,
    pub indicators: usize,
}

/// The [`TIMING`] line of the reconciler `name` that took `took`.
#[must_use]
pub fn reconciler_line(name: &str, took: Duration, load: ChartLoad) -> String {
    format!(
        "reconcile {name} {:.2} ms panes={} bars={} indicators={}",
        ms(took),
        load.panes,
        load.bars,
        load.indicators
    )
}

/// The budget a turn or an event is held to: [`FRAME`], or what a test on
/// this thread set, so a test over the budget never waits on the clock.
#[must_use]
pub fn frame() -> Duration {
    #[cfg(test)]
    if let Some(set) = TEST_FRAME.with(std::cell::Cell::get) {
        return set;
    }
    FRAME
}

#[cfg(test)]
thread_local! {
    static TEST_FRAME: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// This thread's budget for [`frame`]; `None` is [`FRAME`] again.
#[cfg(test)]
pub(crate) fn set_frame(frame: Option<Duration>) {
    TEST_FRAME.with(|f| f.set(frame));
}

/// [`RECONCILER_LINE`], or what a test on this thread set.
#[must_use]
pub fn reconciler_over() -> Duration {
    #[cfg(test)]
    if let Some(set) = TEST_RECONCILER.with(std::cell::Cell::get) {
        return set;
    }
    RECONCILER_LINE
}

#[cfg(test)]
thread_local! {
    static TEST_RECONCILER: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
    static TEST_TIMING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TEST_LINES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// This thread's threshold for [`reconciler_over`]; `None` is
/// [`RECONCILER_LINE`] again.
#[cfg(test)]
pub(crate) fn set_reconciler_over(over: Option<Duration>) {
    TEST_RECONCILER.with(|r| r.set(over));
}

/// Whether [`timing_on`] holds on this thread whatever the process's log
/// level, which tests running beside it read; `None` is the log's again.
#[cfg(test)]
pub(crate) fn set_timing(on: Option<bool>) {
    TEST_TIMING.with(|t| t.set(on));
}

/// The [`timing_line`]s this thread wrote since the last call.
#[cfg(test)]
pub(crate) fn take_timing_lines() -> Vec<String> {
    TEST_LINES.with(|lines| std::mem::take(&mut *lines.borrow_mut()))
}

/// Whether [`TIMING`]'s debug lines print: every one is built only then.
#[must_use]
pub fn timing_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TIMING.with(std::cell::Cell::get) {
        return on;
    }
    log::log_enabled!(target: TIMING, log::Level::Debug)
}

/// `line` as a [`TIMING`] debug line; a test on this thread reads it back
/// with `take_timing_lines`.
pub fn timing_line(line: &str) {
    #[cfg(test)]
    TEST_LINES.with(|lines| lines.borrow_mut().push(line.to_owned()));
    log::debug!(target: TIMING, "{line}");
}

/// How long one loop step runs before [`LoopWatch`] names it: hundreds of
/// frames past any step's budget, so a slow one is never taken for stuck, and
/// well inside the minute a window waits for its page.
pub const STUCK: Duration = Duration::from_secs(10);

/// How often the watchdog looks at the step.
const STUCK_POLL: Duration = Duration::from_secs(1);

/// How long one loop step runs before the default log names it
/// ([`LoopWatch::held`]).
pub const HOLD: Duration = Duration::from_millis(100);

/// The most often one kind of step is named for its holds.
const HOLD_LINE: Duration = Duration::from_secs(10);

/// [`HOLD`], or what a test on this thread set.
fn hold() -> Duration {
    #[cfg(test)]
    if let Some(set) = TEST_HOLD.with(std::cell::Cell::get) {
        return set;
    }
    HOLD
}

#[cfg(test)]
thread_local! {
    static TEST_HOLD: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    static TEST_STEPS: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Each step a loop on this thread began since the last call, in order.
#[cfg(test)]
pub(crate) fn take_steps() -> Vec<&'static str> {
    TEST_STEPS.with(|steps| std::mem::take(&mut *steps.borrow_mut()))
}

/// This thread's threshold for a hold; `None` is [`HOLD`] again.
#[cfg(test)]
pub(crate) fn set_hold(over: Option<Duration>) {
    TEST_HOLD.with(|h| h.set(over));
}

/// The kernel loop's step now (its start, each event, each step of `turn()`) and
/// since when, shared with one watchdog thread ([`LoopWatch::watch`]) that logs
/// `loop: stuck <N> s in <kind> <path>` once per step held past [`STUCK`]:
/// a loop that never returns writes no "held the loop" line of its own.
#[derive(Clone, Default)]
pub struct LoopWatch(std::sync::Arc<std::sync::Mutex<LoopStep>>);

#[derive(Default)]
struct LoopStep {
    kind: &'static str,
    /// The wire path, query dropped, `""` for none; its buffer is reused.
    path: String,
    since: Option<Instant>,
    named: bool,
    /// Each kind that ever held the loop past [`HOLD`].
    holds: std::collections::BTreeMap<&'static str, Holds>,
}

/// One kind's holds not yet logged, and when it last was.
#[derive(Default)]
struct Holds {
    said: Option<Instant>,
    count: usize,
    worst: Duration,
    /// The worst one's wire path, `""` for none.
    path: String,
}

impl LoopWatch {
    fn step(&self) -> std::sync::MutexGuard<'_, LoopStep> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The loop begins `kind` (on `path`, a wire request's) at `at`.
    pub fn enter(&self, kind: &'static str, path: Option<&str>, at: Instant) {
        #[cfg(test)]
        TEST_STEPS.with(|steps| steps.borrow_mut().push(kind));
        let mut step = self.step();
        step.kind = kind;
        step.path.clear();
        if let Some(path) = path {
            step.path
                .push_str(path.split('?').next().unwrap_or_default());
        }
        step.since = Some(at);
        step.named = false;
    }

    /// The loop's step is done at `at`, counted when it was a hold.
    pub fn leave(&self, at: Instant) {
        let step = &mut *self.step();
        let Some(since) = step.since.take() else {
            return;
        };
        let took = at.saturating_duration_since(since);
        if took < hold() {
            return;
        }
        let holds = step.holds.entry(step.kind).or_default();
        holds.count += 1;
        if holds.count == 1 || took > holds.worst {
            holds.worst = took;
            holds.path.clone_from(&step.path);
        }
    }

    /// A line for each kind with holds not yet logged, unless it had one less
    /// than [`HOLD_LINE`] before `now`: the worst one, and how many there were.
    pub fn held(&self, now: Instant) -> Vec<String> {
        let mut lines = Vec::new();
        for (kind, holds) in &mut self.step().holds {
            let said = (holds.said).is_some_and(|at| now.duration_since(at) < HOLD_LINE);
            if holds.count == 0 || said {
                continue;
            }
            let gap = if holds.path.is_empty() { "" } else { " " };
            lines.push(format!(
                "loop: held {} ms by {kind}{gap}{}, the worst of {}",
                holds.worst.as_millis(),
                holds.path,
                holds.count
            ));
            *holds = Holds {
                said: Some(now),
                ..Holds::default()
            };
        }
        lines
    }

    /// The line for a step held `after` or longer at `now`, once per step;
    /// `None` while the loop turns.
    pub fn stuck(&self, now: Instant, after: Duration) -> Option<String> {
        let mut step = self.step();
        let held = now.saturating_duration_since(step.since?);
        if step.named || held < after {
            return None;
        }
        step.named = true;
        let gap = if step.path.is_empty() { "" } else { " " };
        Some(format!(
            "loop: stuck {} s in {}{gap}{}",
            held.as_secs(),
            step.kind,
            step.path
        ))
    }

    /// The watchdog: a thread that looks every [`STUCK_POLL`] and logs each [`LoopWatch::stuck`] line.
    pub fn watch(&self) {
        let watch = self.clone();
        let spawned = std::thread::Builder::new()
            .name("loop-watch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(STUCK_POLL);
                    if let Some(line) = watch.stuck(Instant::now(), STUCK) {
                        log::warn!("{line}");
                    }
                }
            });
        if let Err(e) = spawned {
            log::warn!("loop: no watchdog: {e}");
        }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Where one request's root spent its time, over the fields its route built
/// (a field it never read is 0): `linked()` (its families when timed) and the
/// rest. `captures`
/// is the layout captures the request ran: the root's one per Desk when it
/// built the Desk rows, and the active tree's when it built that.
#[derive(Debug, Default, Clone, Copy)]
pub struct RootTiming {
    pub linked: Option<crate::entitlements::link::LinkedTiming>,
    pub linked_ms: f64,
    pub captures: usize,
    pub rest_ms: f64,
    pub total_ms: f64,
}

impl RootTiming {
    /// `total` split: `linked`, the rest whatever is left.
    #[must_use]
    pub fn of(linked: Duration, captures: usize, total: Duration) -> Self {
        Self {
            linked: None,
            linked_ms: ms(linked),
            captures,
            rest_ms: ms(total.saturating_sub(linked)),
            total_ms: ms(total),
        }
    }
}

/// The steps a Desk's tree is built in (the kernel's `tree_staged`), in order.
#[derive(Debug, Clone, Copy)]
pub enum Stage {
    FromDesk,
    Indicators,
    Path,
    TradingObjects,
    Data,
    Series,
    Watchlist,
    Zone,
    Undo,
}

impl Stage {
    const NAMES: [&'static str; 9] = [
        "from_desk",
        "indicators",
        "path",
        "trading_objects",
        "data",
        "series",
        "watchlist",
        "zone",
        "undo",
    ];
}

/// One tree build's ms per [`Stage`].
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TreeStages(pub [f64; Stage::NAMES.len()]);

impl TreeStages {
    #[must_use]
    pub fn ms(&self, stage: Stage) -> f64 {
        self.0[stage as usize]
    }
}

/// `from_desk:4.10,indicators:0.30`: the stages over 0.05 ms, in build order;
/// empty when none is.
impl std::fmt::Display for TreeStages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut first = true;
        for (name, ms) in Stage::NAMES.iter().zip(self.0) {
            if ms > 0.05 {
                write!(f, "{}{name}:{ms:.2}", if first { "" } else { "," })?;
                first = false;
            }
        }
        Ok(())
    }
}

/// Times a tree build: each [`Lap::lap`] charges its stage the time since the
/// clock started or the last lap.
pub struct StageClock {
    now: Box<dyn Fn() -> Instant>,
    last: std::cell::Cell<Instant>,
    stages: std::cell::Cell<TreeStages>,
}

impl StageClock {
    #[must_use]
    pub fn new() -> Self {
        Self::reading(Instant::now)
    }

    /// A clock whose laps are measured on `now`'s readings.
    fn reading(now: impl Fn() -> Instant + 'static) -> Self {
        Self {
            last: std::cell::Cell::new(now()),
            now: Box::new(now),
            stages: std::cell::Cell::new(TreeStages::default()),
        }
    }

    #[must_use]
    pub fn stages(&self) -> TreeStages {
        self.stages.get()
    }

    fn charge(&self, stage: Stage) {
        let now = (self.now)();
        let mut stages = self.stages.get();
        stages.0[stage as usize] += ms(now - self.last.replace(now));
        self.stages.set(stages);
    }
}

impl Default for StageClock {
    fn default() -> Self {
        Self::new()
    }
}

/// `.lap(&clock, stage)` after a builder step, in the chain, passing it on.
pub(crate) trait Lap: Sized {
    #[must_use]
    fn lap(self, clock: &StageClock, stage: Stage) -> Self {
        clock.charge(stage);
        self
    }
}

impl<T> Lap for T {}

/// `GET /`'s body after its tree: the root's own values assembled (`fields`,
/// past the fields [`RootTiming`] counts), the active Desk's node without its
/// drawn values (`desk`), and the bytes written, those values among them
/// (`serialize`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct BodyTiming {
    pub fields_ms: f64,
    pub desk_ms: f64,
    pub serialize_ms: f64,
}

impl BodyTiming {
    #[must_use]
    pub fn of(fields: Duration, desk: Duration, serialize: Duration) -> Self {
        Self {
            fields_ms: ms(fields),
            desk_ms: ms(desk),
            serialize_ms: ms(serialize),
        }
    }
}

/// One wire answer on the loop: its root, its tree and what that copied, the
/// answer itself.
#[derive(Debug, Default, Clone, Copy)]
pub struct WireTiming {
    pub root: RootTiming,
    pub tree_ms: f64,
    /// `None` when the route built no tree: no Desk, or a route that reads none.
    pub cost: Option<crate::tree::TreeCost>,
    /// [`Self::tree_ms`] by stage; `None` as [`Self::cost`] is.
    pub stages: Option<TreeStages>,
    /// [`Self::answer_ms`] split for `GET /`; `None` for any other route, or untimed.
    pub body: Option<BodyTiming>,
    pub answer_ms: f64,
    pub total_ms: f64,
}

impl WireTiming {
    /// The [`TIMING`] line. A reply still `pending` has no bytes yet: its
    /// connection thread waits on the work it handed off.
    #[must_use]
    pub fn line(&self, method: &str, path: &str, reply: &crate::wire::Reply) -> String {
        let root = &self.root;
        let linked = root.linked.map_or_else(
            || format!("linked={:.2}", root.linked_ms),
            |l| l.to_string(),
        );
        let cost = self
            .cost
            .map_or_else(|| "no tree".to_string(), |c| c.to_string());
        let sent = if reply.pending.is_some() {
            "pending=true".to_string()
        } else {
            format!("bytes={} pending=false", reply.body.len())
        };
        let stages = self
            .stages
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .map_or_else(String::new, |s| format!(" stages={s}"));
        let body = self.body.map_or_else(String::new, |b| {
            format!(
                " (fields={:.2} desk={:.2} serialize={:.2})",
                b.fields_ms, b.desk_ms, b.serialize_ms
            )
        });
        format!(
            "wire {method} {path} root={:.2} ({linked} captures={} rest={:.2}) tree={:.2} ({cost}){stages} answer={:.2}{body} total={:.2} ms {sent}",
            root.total_ms, root.captures, root.rest_ms, self.tree_ms, self.answer_ms, self.total_ms,
        )
    }
}

/// One `turn()`: the pipeline messages it drained, by kind, the drain's time,
/// what it carried to the next turn and conflated, its longest message, and
/// its poll and persist passes.
#[derive(Debug, Default, Clone)]
pub struct TurnTiming {
    pub drained: usize,
    pub kinds: Vec<(&'static str, usize)>,
    pub drain_ms: f64,
    pub carried: usize,
    pub conflated: usize,
    pub longest: Option<(&'static str, f64)>,
    pub reconcile_ms: f64,
    pub prefetch_ms: f64,
    pub poll_ms: f64,
    pub persist_ms: f64,
    pub turn_ms: f64,
}

impl TurnTiming {
    /// One more drained message of `kind`, applied in `took`.
    pub fn drained(&mut self, kind: &'static str, took: Duration) {
        self.drained += 1;
        match self.kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => self.kinds.push((kind, 1)),
        }
        let took = ms(took);
        if self.longest.is_none_or(|(_, longest)| took > longest) {
            self.longest = Some((kind, took));
        }
    }

    /// `warn` over [`frame`], else `debug`, and the line; `None` for a turn
    /// within budget while [`TIMING`] is off, so nothing is built.
    #[must_use]
    pub fn report(&self, on: bool) -> Option<(log::Level, String)> {
        let over = self.turn_ms > ms(frame());
        if !over && !on {
            return None;
        }
        let kinds = self
            .kinds
            .iter()
            .map(|(kind, n)| format!("{kind}x{n}"))
            .collect::<Vec<_>>()
            .join(",");
        let longest = self.longest.map_or_else(
            || "none".to_string(),
            |(kind, took)| format!("{kind} {took:.2}"),
        );
        let line = format!(
            "turn {:.2} ms drained={} [{kinds}] drain={:.2} carried={} conflated={} longest={longest} reconcile={:.2} prefetch={:.2} poll={:.2} persist={:.2}",
            self.turn_ms,
            self.drained,
            self.drain_ms,
            self.carried,
            self.conflated,
            self.reconcile_ms,
            self.prefetch_ms,
            self.poll_ms,
            self.persist_ms,
        );
        Some(if over {
            (log::Level::Warn, format!("{line}, over the 16 ms budget"))
        } else {
            (log::Level::Debug, line)
        })
    }

    /// [`Self::report`], logged. An over-budget turn warns on the first and
    /// every 100th (as [`LatencyHistogram`] does, `over_budget` counting them);
    /// the rest are `debug`.
    pub fn log(&self, over_budget: &mut u64) {
        match self.report(timing_on()) {
            Some((log::Level::Warn, line)) => {
                *over_budget += 1;
                if *over_budget == 1 || over_budget.is_multiple_of(100) {
                    log::warn!(target: TIMING, "{line}");
                } else {
                    log::debug!(target: TIMING, "{line}");
                }
            }
            Some((_, line)) => log::debug!(target: TIMING, "{line}"),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_is_within_budget_up_to_its_target() {
        for (target, samples) in [
            (100, &[(50, true), (100, true)][..]),
            (50, &[(100, false)][..]),
        ] {
            let h = LatencyHistogram::new("test", target);
            for &(ms, within) in samples {
                let took = Duration::from_millis(ms);
                assert_eq!(h.record(took), within, "{ms} ms of {target}");
            }
        }
    }

    /// A step held past the threshold is named once, path without its query;
    /// a step that cleared, or one still inside it, is never named.
    #[test]
    fn a_stuck_loop_step_is_named_once_and_a_cleared_one_never() {
        let (watch, at) = (LoopWatch::default(), Instant::now());
        let after = |secs| at + Duration::from_secs(secs);
        watch.enter("Wire", Some("/read/routes?q=x"), at);
        assert_eq!(watch.stuck(after(9), STUCK), None);
        assert_eq!(
            watch.stuck(after(12), STUCK).as_deref(),
            Some("loop: stuck 12 s in Wire /read/routes")
        );
        assert_eq!(watch.stuck(after(60), STUCK), None);

        watch.enter("recorder", None, after(61));
        watch.leave(after(62));
        assert_eq!(watch.stuck(after(600), STUCK), None);

        watch.enter("recorder", None, after(601));
        assert_eq!(
            watch.stuck(after(611), STUCK).as_deref(),
            Some("loop: stuck 10 s in recorder")
        );
    }

    /// A step under the threshold is never named. One over it is named at
    /// once, and its kind then again after ten seconds at the soonest, with
    /// how many there were since and the worst; another kind waits on no one.
    #[test]
    fn a_hold_is_a_line_a_kind_every_ten_seconds_with_a_count_and_the_worst() {
        let (watch, at) = (LoopWatch::default(), Instant::now());
        let after = |ms| at + Duration::from_millis(ms);
        let step = |kind, path, from, took| {
            watch.enter(kind, path, after(from));
            watch.leave(after(from + took));
        };
        step("Wire", Some("/read/ui"), 0, 99);
        assert_eq!(watch.held(after(99)), Vec::<String>::new());

        step("Wire", Some("/read/desks?q=x"), 100, 250);
        assert_eq!(
            watch.held(after(350)),
            ["loop: held 250 ms by Wire /read/desks, the worst of 1"]
        );
        step("Wire", Some("/verb/a"), 400, 100);
        step("Wire", Some("/verb/b"), 600, 700);
        step("recorder", None, 1_300, 150);
        step("Wire", Some("/verb/c"), 1_500, 300);
        assert_eq!(
            watch.held(after(10_349)),
            ["loop: held 150 ms by recorder, the worst of 1"]
        );
        assert_eq!(
            watch.held(after(10_350)),
            ["loop: held 700 ms by Wire /verb/b, the worst of 3"]
        );
        assert_eq!(watch.held(after(60_000)), Vec::<String>::new());
    }

    /// A turn over the frame warns with what it drained by kind; one within
    /// it is a debug line only while the timing target is on, else nothing.
    #[test]
    fn a_turn_reports_warn_over_the_frame_else_debug_when_on() {
        let mut turn = TurnTiming::default();
        turn.drained("AtomicLoad", Duration::from_millis(9));
        turn.drained("BarUpdate", Duration::from_millis(1));
        turn.drained("BarUpdate", Duration::from_millis(2));
        turn.carried = 4;
        turn.conflated = 5;
        turn.reconcile_ms = 6.0;
        turn.prefetch_ms = 0.5;
        turn.turn_ms = 17.0;
        let (level, line) = turn.report(false).expect("over the frame always reports");
        assert_eq!(level, log::Level::Warn);
        assert!(
            line.contains("drained=3 [AtomicLoadx1,BarUpdatex2]"),
            "{line}"
        );
        assert!(
            line.contains("carried=4 conflated=5 longest=AtomicLoad 9.00"),
            "{line}"
        );
        assert!(
            line.contains("reconcile=6.00 prefetch=0.50 poll=0.00 persist=0.00"),
            "{line}"
        );
        turn.turn_ms = 3.0;
        assert!(turn.report(false).is_none());
        assert_eq!(
            turn.report(true).map(|(level, _)| level),
            Some(log::Level::Debug)
        );
    }

    /// A reconciler's line names it, its time and the charts it ran over.
    #[test]
    fn a_reconciler_line_names_it_its_time_and_the_charts() {
        let load = ChartLoad {
            panes: 3,
            bars: 29_859,
            indicators: 4,
        };
        assert_eq!(
            reconciler_line("indicators", Duration::from_micros(61_250), load),
            "reconcile indicators 61.25 ms panes=3 bars=29859 indicators=4"
        );
    }

    /// A pending reply has no bytes yet; a settled one names its length.
    /// `GET /`'s timed line splits its answer into the root's fields, the
    /// Desk's node and the serializing; any other line carries none of them.
    #[test]
    fn a_wire_line_names_bytes_or_pending_and_splits_get_roots_answer() {
        let reply = crate::wire::Reply::json(200, &serde_json::json!({ "a": 1 }));
        let later = crate::wire::Reply::later(std::sync::mpsc::sync_channel(1).1);
        let read = WireTiming {
            root: RootTiming::of(Duration::from_millis(3), 3, Duration::from_millis(4)),
            ..WireTiming::default()
        };
        assert!((read.root.rest_ms - 1.0).abs() < 1e-9, "{read:?}");
        let unsplit = WireTiming {
            answer_ms: 36.0,
            total_ms: 36.5,
            ..WireTiming::default()
        };
        let root = WireTiming {
            body: Some(BodyTiming::of(
                Duration::from_micros(1_250),
                Duration::from_micros(4_500),
                Duration::from_micros(30_250),
            )),
            ..unsplit
        };
        for (timing, method, path, reply, line) in [
            (
                read,
                "GET",
                "/read/ui",
                &reply,
                "wire GET /read/ui root=4.00 (linked=3.00 captures=3 rest=1.00) tree=0.00 (no tree) answer=0.00 total=0.00 ms bytes=7 pending=false",
            ),
            (
                read,
                "POST",
                "/verb/link",
                &later,
                "wire POST /verb/link root=4.00 (linked=3.00 captures=3 rest=1.00) tree=0.00 (no tree) answer=0.00 total=0.00 ms pending=true",
            ),
            (
                root,
                "GET",
                "/",
                &reply,
                "wire GET / root=0.00 (linked=0.00 captures=0 rest=0.00) tree=0.00 (no tree) answer=36.00 (fields=1.25 desk=4.50 serialize=30.25) total=36.50 ms bytes=7 pending=false",
            ),
            (
                unsplit,
                "GET",
                "/read/ui",
                &reply,
                "wire GET /read/ui root=0.00 (linked=0.00 captures=0 rest=0.00) tree=0.00 (no tree) answer=36.00 total=36.50 ms bytes=7 pending=false",
            ),
        ] {
            assert_eq!(timing.line(method, path, reply), line);
        }
    }

    /// A timed tree's line splits it by stage, only the stages over 0.05 ms;
    /// with none over, or untimed, it has no `stages` field.
    #[test]
    fn a_wire_line_splits_the_tree_by_stage() {
        let mut stages = TreeStages::default();
        stages.0[Stage::FromDesk as usize] = 4.1;
        stages.0[Stage::Path as usize] = 0.01;
        stages.0[Stage::TradingObjects as usize] = 0.3;
        let mut timing = WireTiming {
            tree_ms: 4.41,
            stages: Some(stages),
            ..WireTiming::default()
        };
        let reply = crate::wire::Reply::json(200, &serde_json::json!({ "a": 1 }));
        let line = timing.line("GET", "/read/desk/1/chart/view", &reply);
        assert!(
            line.contains(
                " tree=4.41 (no tree) stages=from_desk:4.10,trading_objects:0.30 answer="
            ),
            "{line}"
        );
        timing.stages = Some(TreeStages::default());
        let line = timing.line("GET", "/", &reply);
        assert!(!line.contains("stages="), "{line}");
        timing.stages = None;
        assert!(!timing.line("GET", "/", &reply).contains("stages="));

        let at = std::rc::Rc::new(std::cell::Cell::new(Instant::now()));
        let clock = StageClock::reading({
            let at = at.clone();
            move || at.get()
        });
        at.set(at.get() + Duration::from_millis(2));
        let built = 7.lap(&clock, Stage::FromDesk).lap(&clock, Stage::Undo);
        assert_eq!(built, 7);
        let laps = clock.stages();
        assert_eq!(laps.ms(Stage::FromDesk), 2.0, "{laps:?}");
        assert_eq!(laps.ms(Stage::Undo), 0.0, "{laps:?}");
    }

    #[test]
    fn over_budget_turn_warning_is_throttled() {
        let logged = crate::fake::logged();
        let marker = "ThrottleProbe";
        let mut turn = TurnTiming::default();
        turn.drained(marker, Duration::from_millis(20));
        turn.turn_ms = 1e9;
        let before = logged
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains(marker))
            .count();
        let mut over = 0;
        for _ in 0..105 {
            turn.log(&mut over);
        }
        let emitted = logged
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains(marker))
            .count()
            - before;
        assert!(
            emitted == 2,
            "the first and the 100th of 105 over-budget turns warn, got {emitted}"
        );
    }
}
