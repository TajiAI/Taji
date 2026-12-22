//! The kernel: one process that owns the state, served over the wire
//! (`TAJI_WIRE`) to the agent's MCP bridge and to `taji ui`. A binary composes
//! it, `taji_open::kernel().run()` (`taji-open`); the plugin seam
//! (`docs/architecture/plugins.md`) hangs off [`Kernel`].

use crate::wire::Code;
use crate::{data, telemetry};

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use taji_brokerage::Subject;
use taji_chart::{ChartEngine, ChartEngineGuard, ChartPane, Pane, PaneId};
use taji_indicators::manifest::Manifest;
use taji_pane_layout::{Desks, PaneLayout};
use taji_script::Report;

use crate::customs::Scratch;
use taji_types::DeskId;

use taji_types::Timeframe;
use taji_types::Venue;
use taji_types::px;

use crate::entitlements::link;
use crate::entitlements::vault::{self, VaultState};
use crate::entitlements::{CeremonyOutcome, Credentials, DisconnectOutcome, disconnect_ceremony};
use crate::undo_arbitration::Viewed;
use crate::wire::LinkVerb;
use data::{DataMessage, UserEvent};

/// A link ceremony, not yet run: the record it seals and the work that ends
/// in its outcome.
type Ceremony = (String, CeremonyWork);
type CeremonyWork = std::pin::Pin<Box<dyn std::future::Future<Output = CeremonyOutcome> + Send>>;

/// A live link held while the device proves the person is there: the verb
/// `link_ceremony` begins once the proof lands, and the record it links.
struct Proving {
    record: String,
    verb: LinkVerb,
}

/// Wall clock in Unix seconds.
fn now_utc_secs() -> i64 {
    taji_types::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The account row a link mints, so the next boot binds what was just linked.
/// `number` is the venue's own and stops here: the row keeps its last four and
/// a hash of it, which is what the arm binds through.
///
/// Non-fatal: a row that would not write leaves the credential sealed and the
/// account unlisted, which the next link rewrites.
fn mint_account_row(
    brokerage: taji_trading::Brokerage,
    live: bool,
    number: &str,
    kind: &str,
    record: &str,
) {
    match taji_trading::accounts::mint(
        &taji_persist::state_dir(),
        vault::session().as_deref(),
        brokerage,
        live,
        number,
        kind,
        record,
    ) {
        Ok(row) => log::info!("account {} linked as {}", row.alias, row.id),
        Err(e) => log::warn!(
            "accounts: the {} row would not be written ({e})",
            brokerage.wire()
        ),
    }
}

/// A ceremony commit's stages on the loop, one [`telemetry::TIMING`] line
/// each while it debugs, `link <record> commit <stage> <ms> ms`, every one
/// since the stage before.
struct CommitStages<'a> {
    record: &'a str,
    last: Option<Instant>,
}

impl<'a> CommitStages<'a> {
    fn begun(record: &'a str, at: Instant) -> Self {
        Self {
            record,
            last: telemetry::timing_on().then_some(at),
        }
    }

    fn stage(&mut self, stage: &str) {
        let Some(last) = self.last else {
            return;
        };
        let now = Instant::now();
        telemetry::timing_line(&format!(
            "link {} commit {stage} {:.2} ms",
            self.record,
            now.duration_since(last).as_secs_f64() * 1000.0
        ));
        self.last = Some(now);
    }
}

/// A `link` verb's refusal word as its reply, in its code's status.
fn link_refusal(code: Code) -> crate::wire::Reply {
    crate::wire::Reply::refusal(code, code.as_str().replace('_', " "))
}

/// A vault derive's refusal: its word, or what to do about a file gone or
/// damaged. `not_sealed` is the verb's word for no vault.
fn vault_refusal(
    err: crate::entitlements::vault::UnlockError,
    not_sealed: Code,
) -> crate::wire::Reply {
    use crate::entitlements::vault::UnlockError;
    let lost = |how: &str| {
        let file = vault::VAULT_FILE;
        crate::wire::Reply::refusal(
            Code::Vault,
            format!(
                "the vault file {file} is {how}: restore it from a backup, or use Forget \
                 everything and link again"
            ),
        )
    };
    link_refusal(match err {
        UnlockError::Missing => return lost("missing"),
        UnlockError::Damaged => return lost("damaged"),
        UnlockError::WrongPassword => Code::WrongPassword,
        UnlockError::NotSealed => not_sealed,
        UnlockError::Locked => Code::Locked,
        UnlockError::NoDevice => Code::NoDevice,
        UnlockError::Device(word) => word,
        UnlockError::Vault => Code::Vault,
    })
}

/// Reopens a loaded tail whose period still runs: `set_data` marks it
/// closed, which would drop every live `update_bar`.
pub(crate) fn reopen_forming(engine: &mut ChartEngine, key: Option<&data::SubscriptionKey>) {
    if let (Some(key), Some(last)) = (key, engine.bars().last())
        && crate::data::forming(
            &key.symbol,
            key.timeframe,
            key.session,
            last.time,
            now_utc_secs(),
        )
    {
        engine.reopen_tail();
    }
}

/// A live bar on the engine: a closed one appends, a forming one replaces the tail.
pub(crate) fn apply_snapshot(engine: &mut ChartEngine, s: &taji_types::BarSnapshot) {
    if s.is_closed {
        engine.append_bar(s.bar);
    } else {
        engine.update_bar(s.bar);
    }
}

/// Mutable access to the `ChartEngine` wrapped inside
/// `ChartPane` in the pane workspace. Returned `ChartEngineGuard` auto-bumps
/// `ChartPane.version` on drop so every direct-mutation data-ingestion
/// callsite is version-consistent without a manual `mark_data_dirty()` call.
///
/// This is a free function (not an `App` method) so callers expose the
/// field-level borrow of `self.desks` to rustc's NLL analysis; a
/// `&mut self` method would opaquely borrow all fields for the guard's
/// lifetime, blocking legitimate disjoint access to `self.pipeline`, etc.
///
/// `flags` is required (no hidden default). Pass
/// `DirtyReasons::DATA` for data-ingestion mutations (`set_data`,
/// `append_bar`, `set_display_tz`, etc.),
/// `DirtyReasons::VIEWPORT` for viewport-only changes.
/// Pass `DirtyReasons::empty()` for the rare read-only `&mut` borrow that
/// must not invalidate the workspace cache.
fn chart_engine_mut(
    pw: Option<&mut PaneLayout>,
    id: Option<PaneId>,
    flags: taji_chart::DirtyReasons,
) -> Option<ChartEngineGuard<'_>> {
    pw?.chart_pane_mut(id?).map(|p| p.engine_mut(flags))
}

/// What `ui/display_tz` did to the engines — three cases, kept distinct
/// because two of them are "no axis moved" for entirely different reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TzWriteOutcome {
    /// The target pane's `ChartEngine` took the zone. The normal case.
    Wrote(PaneId),
    /// The target is no longer a chart pane in this desk — closed, or the
    /// desk switched.
    /// **Deliberately not re-resolved to some other pane.**
    TargetGone(PaneId),
    /// There is no target at all: the desk has no primary chart pane.
    NoTarget,
}

/// Write `tz` into the TARGET pane's engine — the whole of `ui/display_tz`'s
/// engine-side effect.
///
/// Extracted for one reason: no test in this workspace constructs an `App`,
/// and the defect it closes is entirely about WHICH pane gets written. Against a real `PaneLayout` this fn
/// is drivable, so "pane A focused, target B ⇒ B's axis moves and A's does
/// not" is an executable assertion rather than a visual-smoke catch.
///
/// `target` is passed in, never resolved here — that is the point. A version
/// of this that reached for the focused pane when `target` names a pane that
/// has closed would silently move an axis the user did not ask about, which is
/// the same class of defect as the one it replaced.
///
/// `DirtyReasons::DATA` matches every other `set_display_tz` call site (the
/// axis labels are re-derived from bars).
fn default_tz() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

fn tz_name(tz: &jiff::tz::TimeZone) -> &str {
    tz.iana_name().unwrap_or("America/New_York")
}

fn apply_display_tz(
    grid: Option<&mut PaneLayout>,
    target: Option<PaneId>,
    tz: jiff::tz::TimeZone,
) -> TzWriteOutcome {
    let Some(pane) = target else {
        return TzWriteOutcome::NoTarget;
    };
    match chart_engine_mut(grid, Some(pane), taji_chart::DirtyReasons::DATA) {
        Some(mut engine) => {
            engine.set_display_tz(tz);
            TzWriteOutcome::Wrote(pane)
        }
        None => TzWriteOutcome::TargetGone(pane),
    }
}

/// `ui/display_tz`'s whole commit: move the app-level selection, then
/// write the TARGET pane's engine — the second unconditionally on the first.
fn commit_display_tz(
    display_tz: &mut jiff::tz::TimeZone,
    grid: Option<&mut PaneLayout>,
    target: Option<PaneId>,
    tz: jiff::tz::TimeZone,
) -> TzWriteOutcome {
    *display_tz = tz.clone();
    apply_display_tz(grid, target, tz)
}

/// Read-only access to the `ChartEngine`. Returned `Ref` auto-derefs to
/// `&ChartEngine`. Same field-level-borrow rationale as `chart_engine_mut`.
fn chart_engine_ref(
    pw: Option<&PaneLayout>,
    id: Option<PaneId>,
) -> Option<std::cell::Ref<'_, ChartEngine>> {
    pw?.chart_pane(id?).map(|p| p.engine_ref())
}

/// The least a history floor's deep-history ask reads; the trigger re-fires
/// where the store yields fewer.
const PREFETCH_CHUNK_BARS: usize = 500;
/// A daily or coarser chart asks for older history while fewer held bars than
/// this lie left of the viewport: a first load's year fills few pixels.
const PREFETCH_LEAD_BARS: usize = 3 * PREFETCH_CHUNK_BARS;
/// The most deep-history chunks one wire `set_visible_range` may load before
/// it is answered `range_unavailable`.
const WIRE_RANGE_CHUNKS: u8 = 8;
/// What the Desk a fresh boot lays lists, in order.
const FIRST_WATCHLIST: [&str; 4] = [
    "equity:SPY",
    "equity:QQQ",
    "crypto:BTC/USD",
    "crypto:ETH/USD",
];

/// What the window says a pane shows: the bars its plot holds in its default
/// frame (`set_width`, kept with the pane's view; 0 until a window says), and
/// whether its last move was a pan (`set_visible_range`'s `pan`).
#[derive(Debug, Clone, Copy, Default)]
struct Shown {
    visible: usize,
    pan: bool,
}

impl Shown {
    fn paint(self, warm: u32) -> data::Paint {
        data::Paint {
            visible: self.visible,
            warm,
        }
    }
}

/// The bars a pane's view asks for past its oldest: an intraday chart only
/// once a pan brings its left edge within a viewport of that bar (a zoom never
/// reads), or while it holds too few bars to fill a screen, so a chart left
/// alone reads nothing past its reach.
fn older_wanted(engine: &ChartEngine, tf: Timeframe, shown: Shown) -> Option<usize> {
    if !tf.is_intraday() {
        return engine
            .leftmost_visible_gap(PREFETCH_LEAD_BARS)
            .map(|_| PREFETCH_LEAD_BARS);
    }
    if engine.bars().is_empty() {
        return None;
    }
    let viewport = viewport_bars(engine, shown);
    let (left, _) = engine.viewport().visible_time_range();
    let near = shown.pan && !engine.auto_anchored_to_latest() && left < viewport as f64;
    (near || engine.bars().len() < shown.paint(0).shown())
        .then_some(data::HELD_VIEWPORTS * viewport)
}

/// The bars `chart` asks past its oldest to hold the sessions its bound
/// indicators warm up over ([`crate::history_floor`]); `None` with that many
/// held, and on a daily or coarser chart, where a bar is a session.
fn floor_wanted(chart: &taji_chart::ChartPane, engine: &ChartEngine) -> Option<usize> {
    use crate::history_floor::{
        distinct_et_sessions, estimated_bars_per_session, history_floor_action,
    };
    let tf = chart.binding().timeframe;
    let floor = warm_sessions(chart);
    if !tf.is_intraday() || floor == 0 {
        return None;
    }
    let times: Vec<i64> = engine.bars().iter().map(|bar| bar.time).collect();
    let need = history_floor_action(
        distinct_et_sessions(&times),
        Some(floor),
        estimated_bars_per_session(tf),
    )?;
    Some(PREFETCH_CHUNK_BARS.max(need as usize))
}

/// The bars `engine`'s window spans, at least the screen `shown` holds in its
/// default frame: one zoomed in a few bars wide would ask reads too small to
/// stay ahead of its next pan.
fn viewport_bars(engine: &ChartEngine, shown: Shown) -> usize {
    let (left, right) = engine.viewport().visible_time_range();
    (right - left).max(shown.paint(0).shown() as f64) as usize
}

/// The turn a wire act on `scope`'s token stamps: a fresh one on the agent's
/// token, which makes what it draws or adds the agent's; `None` on any other,
/// the user's.
fn agent_turn(scope: taji_plugin::Scope) -> Option<taji_types::TurnId> {
    (scope == taji_plugin::Scope::Agent).then(taji_types::TurnId::new)
}

/// A pane rejection in the engine's own words, for the wire's 400: the runtime
/// code as the tool answer spells it (`would_close_user_panes`,
/// `range_unavailable`) with the message that carries the numbers, or the
/// schema violations' own codes, messages and did-you-mean.
fn pane_refusal(rejection: &crate::agent_dispatch::PaneRejection) -> String {
    /// A serde enum's own word — how the answer spells it, and what a client
    /// branches on.
    fn word(code: &impl serde::Serialize) -> String {
        serde_json::to_value(code)
            .ok()
            .and_then(|word| word.as_str().map(str::to_string))
            .unwrap_or_else(|| "rejected".to_string())
    }
    match rejection {
        crate::agent_dispatch::PaneRejection::Runtime { code, message } => {
            format!("{}: {message}", word(code))
        }
        crate::agent_dispatch::PaneRejection::Schema(rejection) => rejection
            .violations
            .iter()
            .map(|violation| {
                let hint =
                    (violation.suggestion.as_deref()).map_or(String::new(), |s| format!(" ({s})"));
                format!("{}: {}{hint}", word(&violation.code), violation.message)
            })
            .collect::<Vec<_>>()
            .join("; "),
    }
}

/// The layout crate's place for a wire position.
fn pane_position(position: taji_chart_objects::AgentPanePosition) -> taji_pane_layout::Position {
    use taji_chart_objects::AgentPanePosition as P;
    use taji_pane_layout::Position;
    match position {
        P::Left => Position::Left,
        P::Right => Position::Right,
        P::Above => Position::Above,
        P::Below => Position::Below,
        P::Tab => Position::Tab,
    }
}

/// Default `(item, timeframe)` — `TAJI_SYMBOL` (one item, `equity:AAPL`) and
/// `TAJI_TIMEFRAME` (an interval word, `Timeframe::from_word`) env override,
/// else `equity:SPY` / daily. The cold-boot fallback (no restore plan / no
/// restored subscription) and a desk's birth pane share one resolution.
///
/// # Errors
/// `TAJI_SYMBOL` is not one item; [`app`] refuses to boot on it.
fn env_binding() -> Result<(Subject, Timeframe), String> {
    let symbol = std::env::var("TAJI_SYMBOL").unwrap_or_else(|_| "equity:SPY".into());
    let symbol = taji_brokerage::parse_item(&symbol).map_err(|why| format!("TAJI_SYMBOL {why}"))?;
    let tf_str = std::env::var("TAJI_TIMEFRAME").unwrap_or_else(|_| "D".into());
    Ok((
        symbol,
        Timeframe::from_word(&tf_str).unwrap_or(Timeframe::Daily),
    ))
}

/// `TAJI_DEV_UNLOCK=1` (`App::dev_unlock`): on only when the state in use is
/// not the person's own, judged on the resolved dir (an empty `TAJI_STATE_DIR`
/// resolves to theirs, as does one naming it).
fn dev_unlock(
    asked: Option<&std::ffi::OsStr>,
    state: &std::path::Path,
    own: &std::path::Path,
) -> bool {
    let Some(asked) = asked else {
        return false;
    };
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if real(state) == real(own) {
        log::warn!("TAJI_DEV_UNLOCK ignored: the state dir is the person's own");
        return false;
    }
    asked == "1"
}

/// [`env_binding`], checked at boot.
fn default_symbol_timeframe_from_env() -> (Subject, Timeframe) {
    env_binding().expect("TAJI_SYMBOL was checked at boot")
}

/// The binding a new desk's chart opens on: the active desk's primary chart's,
/// else the desk's fallback (a layout may hold no chart), or the env default
/// with no desk.
fn new_desk_binding(active: Option<&taji_pane_layout::Desk>) -> taji_chart::ChartBinding {
    match active {
        Some(desk) => desk
            .primary_chart_pane_id
            .and_then(|id| desk.layout.as_grid()?.chart_pane(id))
            .map_or_else(
                || desk.resolve_extra_pane_binding(),
                |pane| pane.binding().clone(),
            ),
        _ => {
            let (symbol, timeframe) = default_symbol_timeframe_from_env();
            taji_chart::ChartBinding::new(symbol, timeframe)
        }
    }
}

/// What a fresh chart pane is bound with: Volume at its defaults,
/// where `host`'s catalog has it. Restored and
/// snapshot panes keep their records.
fn default_indicator(
    host: &taji_indicators_host::IndicatorHost,
    pane_id: PaneId,
) -> Option<taji_chart_objects::AgentCommand> {
    let def = host.def("volume")?;
    Some(taji_chart_objects::AgentCommand::AddIndicator(
        taji_chart_objects::AddIndicatorCmd {
            pane_id,
            definition: def.id(),
            params: (def.defaults)(),
        },
    ))
}

/// Maximum size of a single log file (`taji.log`, `ui.log`, `window.log`)
/// before rotating to `<file>.1`, keeping one previous file.
pub(crate) const LOG_CAP: u64 = 10 * 1024 * 1024;

/// `path` opened for append, first rolled to `<path>.1` when it has reached
/// `cap`: for a log a child process writes itself, so growth is bounded per open.
pub(crate) fn open_append_capped(
    path: &std::path::Path,
    cap: u64,
) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= cap) {
        let _ = std::fs::rename(path, CappedLog::rotated(path));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// An append-only log file that rotates to `<path>.1` when writes would cross
/// `cap` (and optionally on open), naming an account by its last four alone.
pub(crate) struct CappedLog {
    path: std::path::PathBuf,
    cap: u64,
    file: Option<std::fs::File>,
}

impl CappedLog {
    pub(crate) fn open(
        path: std::path::PathBuf,
        cap: u64,
        rotate_on_open: bool,
    ) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let file = if rotate_on_open {
            let _ = std::fs::rename(&path, Self::rotated(&path));
            std::fs::File::create(&path)?
        } else {
            open_append_capped(&path, cap)?
        };
        Ok(Self {
            path,
            cap,
            file: Some(file),
        })
    }

    fn rotated(path: &std::path::Path) -> std::path::PathBuf {
        let mut p = path.as_os_str().to_os_string();
        p.push(".1");
        std::path::PathBuf::from(p)
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        self.file = None;
        let _ = std::fs::rename(&self.path, Self::rotated(&self.path));
        self.file = Some(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?,
        );
        Ok(())
    }
}

impl std::io::Write for CappedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let needs_rotate = self
            .file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.len() > 0 && m.len().saturating_add(buf.len() as u64) > self.cap);
        if needs_rotate || self.file.is_none() {
            self.rotate()?;
        }
        let line = String::from_utf8_lossy(buf);
        self.file
            .as_mut()
            .expect("rotate populates file")
            .write_all(taji_brokerage::number::masked(&line).as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

/// `info` unless `RUST_LOG` says otherwise, to `file` when it opens, else
/// stderr: a detached spawn's stderr goes nowhere. `rotate` keeps the previous
/// run's as `<file>.1`, so a crash's log survives the relaunch; both modes
/// roll to `<file>.1` once a file reaches [`LOG_CAP`].
fn init_log(file: Option<std::path::PathBuf>, rotate: bool) {
    let mut log =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    // The loop's timing lines (`telemetry::TIMING`): RUST_LOG=info,crate::timing=debug.
    // The exit line is what the window reads to tell a quit from a crash, whatever RUST_LOG says.
    log.filter_module("crate::exit_trace", log::LevelFilter::Info);
    // Tungstenite's handshake trace prints the request's headers, keys included, whatever RUST_LOG says.
    log.filter_module("tungstenite::handshake::client", log::LevelFilter::Info);
    if let Some(path) = file {
        match CappedLog::open(path.clone(), LOG_CAP, rotate) {
            Ok(file) => {
                log.target(env_logger::Target::Pipe(Box::new(file)));
            }
            Err(e) => eprintln!("{} would not open ({e}); logging to stderr", path.display()),
        }
    }
    log.init();
}

/// Why a boot ends where `path`, its `what`, was not written.
fn unwritten(what: &str, path: &std::path::Path, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::StorageFull => taji_trading::hub::store::disk_full(path),
        _ => format!("taji: {what} {}: {e}", path.display()),
    }
}

/// Why a boot must not go on over `lock`, with its exit code: 0 where another
/// Taji owns the state dir, 1 where the lock itself errored, which leaves no
/// single-instance protection to boot on.
fn lock_refusal<L>(
    lock: &std::io::Result<Option<L>>,
    state_dir: &std::path::Path,
) -> Option<(i32, String)> {
    match lock {
        Ok(Some(_)) => None,
        Ok(None) => Some((0, format!("another Taji owns {}", state_dir.display()))),
        Err(e) => Some((1, unwritten("state dir lock", state_dir, e))),
    }
}

/// This process's package full name, or `None` when it has none or the call
/// failed. `GetCurrentPackageFullName` answers `APPMODEL_ERROR_NO_PACKAGE` for
/// an unpackaged process, and the name is at most `PACKAGE_FULL_NAME_MAX_LENGTH`
/// characters plus the null (learn.microsoft.com, appmodel.h
/// GetCurrentPackageFullName and Identity constants, fetched 2026-09-24).
#[cfg(windows)]
fn package_full_name() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Storage::Packaging::Appx::{
        GetCurrentPackageFullName, PACKAGE_FULL_NAME_MAX_LENGTH,
    };
    let mut buf = [0u16; PACKAGE_FULL_NAME_MAX_LENGTH as usize + 1];
    let mut len = PACKAGE_FULL_NAME_MAX_LENGTH + 1;
    // SAFETY: `len` is `buf`'s length in UTF-16 units, and both outlive the call.
    let rc = unsafe { GetCurrentPackageFullName(&mut len, buf.as_mut_ptr()) };
    (rc == ERROR_SUCCESS).then(|| {
        let chars = usize::try_from(len).unwrap_or(0).saturating_sub(1);
        String::from_utf16_lossy(&buf[..chars.min(buf.len())])
    })
}

/// Why a boot under package identity `package` must not go on: a kernel the
/// Store (MSIX) Claude app's bridge started may inherit Claude's identity, and
/// a packaged process's new files under `%LOCALAPPDATA%` land in the package's
/// private store, which uninstalling the package deletes (learn.microsoft.com,
/// msix/desktop/desktop-to-uwp-behind-the-scenes, fetched 2026-11-25). Taji
/// itself is unpackaged, so any identity here is borrowed.
#[cfg(any(windows, test))]
fn package_refusal(package: Option<&str>) -> Option<String> {
    package.map(|name| {
        format!(
            "taji: this process runs with package identity {name}, so its state would land in that package's private store and go with it on uninstall; start Taji with `taji ui` or from outside the app"
        )
    })
}

/// `<state dir>/version`: read before touching the state dir, written once
/// verified. Refuses a state dir stamped by a newer major.minor so an older
/// build cannot drop newer desk fields or hide desks; a patch rolls back.
fn state_version_gate(state_dir: &std::path::Path, own: &str) -> Result<(), String> {
    let path = state_dir.join("version");
    let unreadable = || {
        format!(
            "taji: {} does not read as a version, so Taji {own} won't start on this folder: delete \
             that file if this is the newest Taji that has used the folder",
            path.display()
        )
    };
    match std::fs::read_to_string(&path) {
        Ok(raw) => {
            let recorded = raw.trim();
            if recorded == own {
                return Ok(());
            }
            match (major_minor(recorded), major_minor(own)) {
                (Some(rec), Some(cur)) if rec > cur => {
                    return Err(format!(
                        "taji: state dir {} was written by Taji {recorded}, which is newer than this kernel ({own}); upgrade Taji or set TAJI_STATE_DIR to another directory",
                        state_dir.display()
                    ));
                }
                (Some(_), Some(_)) => {}
                _ => {
                    return Err(unreadable());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(unreadable()),
        Err(e) => {
            return Err(format!("taji: state dir version {}: {e}", path.display()));
        }
    }
    taji_persist::write_owner_only(&path, format!("{own}\n").as_bytes())
        .map_err(|e| unwritten("state dir version", &path, &e))
}

/// `x.y.z`, a prerelease's `-rc.1` aside, as its major and minor; `None` for
/// anything else.
fn major_minor(version: &str) -> Option<[u64; 2]> {
    let release = version.split(['-', '+']).next()?;
    let numbers: Option<Vec<u64>> = release.split('.').map(|part| part.parse().ok()).collect();
    match numbers?[..] {
        [major, minor, _] => Some([major, minor]),
        _ => None,
    }
}

/// The kernel a binary runs: `Kernel::new().add(Mine::default).run()`. `run`
/// reads the process's arguments itself, so every build carries the
/// subcommands (`taji ui`, `taji quit`) and the headless boot alike; each
/// plugin added is constructed, in add order, only on the headless boot, after
/// its log and the bundle's lay, and built once the loop exists
/// (`crate::plugin`).
#[derive(Default)]
pub struct Kernel {
    plugins: Vec<Constructor>,
    ties: Option<&'static taji_brokerage::data_request::Ties>,
    no_adapter: Option<&'static [taji_plugin::vendor::offer::NoAdapter]>,
}

/// A plugin's constructor, which [`Kernel::run`] calls on the boot.
type Constructor = Box<dyn FnOnce() -> std::sync::Arc<dyn taji_plugin::Plugin> + Send>;

impl Kernel {
    pub fn new() -> Self {
        // Before any connect: two reqwests put two rustls providers in the
        // tree, and rustls panics at the first TLS handshake unless one is chosen.
        crate::tls::install_provider();
        Self::default().add(|| crate::sessions::Sessions)
    }

    /// A plugin this build carries, by its constructor, in the order added:
    /// a subcommand, the sandbox's canary and a kernel that leaves before
    /// booting construct none.
    #[must_use]
    #[expect(
        clippy::should_implement_trait,
        reason = "a builder step, not addition"
    )]
    pub fn add<P: taji_plugin::Plugin>(
        mut self,
        plugin: impl FnOnce() -> P + Send + 'static,
    ) -> Self {
        self.plugins
            .push(Box::new(move || std::sync::Arc::new(plugin())));
        self
    }

    /// The build's order among vendors where facts leave them equal
    /// (`taji_trading::hub::ties`); unset, the kernel orders none.
    #[must_use]
    pub fn ties(mut self, ties: &'static taji_brokerage::data_request::Ties) -> Self {
        self.ties = Some(ties);
        self
    }

    /// The vendors the build audits and has no adapter for
    /// (`taji_trading::hub::ties::no_adapter`); unset, `data/coverage` lists none.
    #[must_use]
    pub fn no_adapter(mut self, rows: &'static [taji_plugin::vendor::offer::NoAdapter]) -> Self {
        self.no_adapter = Some(rows);
        self
    }

    fn name_tables(&self) {
        if let Some(ties) = self.ties {
            taji_trading::hub::ties::name(ties);
        }
        if let Some(rows) = self.no_adapter {
            taji_trading::hub::ties::name_no_adapter(rows);
        }
    }

    /// Each plugin added, constructed in add order: what a composing crate's
    /// test builds without booting.
    #[must_use]
    pub fn plugins(self) -> Vec<std::sync::Arc<dyn taji_plugin::Plugin>> {
        self.name_tables();
        self.plugins.into_iter().map(|plugin| plugin()).collect()
    }

    pub fn run(self) -> std::process::ExitCode {
        self.name_tables();
        let args: Vec<String> = std::env::args().skip(1).collect();
        app(&args, self.plugins);
        crate::exit_trace::leave(0)
    }
}

/// `ui`'s `floor`, probed once at boot: a host's floor does not move while
/// the kernel runs.
static FLOOR: std::sync::OnceLock<Option<crate::wire::FloorGap>> = std::sync::OnceLock::new();

fn floor_gap() -> Option<crate::wire::FloorGap> {
    use taji_host::sandbox::{WINDOWS_UPDATE, WINDOWS_UPDATE_URL, floor_gap};
    floor_gap().map(|needs| crate::wire::FloorGap {
        needs,
        update: WINDOWS_UPDATE.to_string(),
        url: WINDOWS_UPDATE_URL.to_string(),
    })
}

/// The sandbox gate for a process with a network grant or without
/// (`network`), with this binary as its canary (`taji __canary`), which reads
/// itself to start. Run on its own thread and runtime: a source's first worker
/// asks from inside the kernel's, and a quit shutting that one down would
/// stop the gate's timers and reads while the worker waits here. `entered`
/// is called on that thread as it begins.
fn canary_gate(
    state_dir: &std::path::Path,
    network: bool,
    entered: impl FnOnce() + Send,
) -> taji_host::Gate {
    let exe = std::env::current_exe().map_err(|e| format!("no sandbox: this binary: {e}"))?;
    let canary = [exe.to_string_lossy().into_owned(), "__canary".into()];
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                entered();
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("no sandbox: its runtime: {e}"))?
                    .block_on(taji_host::sandbox::gate(
                        &canary,
                        &[exe],
                        state_dir,
                        network,
                    ))
            })
            .join()
            .unwrap_or_else(|_| Err("no sandbox: its canary panicked".into()))
    })
}

/// `TAJI_WIRE`'s listener: `None` unset; `Err` (one line for stderr) for a word that is no port or a port that is taken.
fn wire_listener(asked: Option<&std::ffi::OsStr>) -> Result<Option<std::net::TcpListener>, String> {
    let Some(asked) = asked else {
        return Ok(None);
    };
    let port = asked
        .to_str()
        .and_then(|word| word.parse::<u16>().ok())
        .ok_or_else(|| format!("TAJI_WIRE={} is not a port", asked.to_string_lossy()))?;
    std::net::TcpListener::bind(("127.0.0.1", port))
        .map(Some)
        .map_err(|e| {
            format!("cannot listen on 127.0.0.1:{port} ({e}): set TAJI_WIRE to a free port")
        })
}

fn boot_line(pid: u32, rust_log: Option<&str>) -> String {
    format!(
        "taji {} {}/{} booted pid={pid} (RUST_LOG={})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        rust_log.unwrap_or("<unset>"),
    )
}

fn app(args: &[String], plugins: Vec<Constructor>) {
    if let Some(said) = args.first().and_then(|verb| crate::subcommands::told(verb)) {
        use std::io::Write as _;
        // A reader that closed the pipe has read enough.
        let _ = writeln!(std::io::stdout(), "{said}");
        return;
    }
    // The sandbox's canary, run by `canary_gate` inside it: before the log and
    // the signal thread open descriptors it would count as inherited.
    if args.first().is_some_and(|verb| verb == "__canary") {
        taji_host::sandbox::canary_child(&args[1..]);
    }
    // Before `init_log`: `taji mcp` speaks MCP on stdout.
    if let Some(verb) = args.first()
        && matches!(verb.as_str(), "mcp" | "link" | "register")
    {
        crate::subcommands::bun_verb(verb, &args[1..]);
    }
    // Every window appends to one `<state dir>/ui.log`: `ui_open` spawns it
    // with no stdio.
    let ui_log = || Some(taji_persist::state_dir().join("ui.log"));
    if let Some(verb) = args.first() {
        init_log(if verb == "ui" { ui_log() } else { None }, false);
        crate::exit_trace::install("taji ui");
        std::process::exit(crate::subcommands::run(verb, &args[1..]));
    }
    if std::env::var_os("TAJI_HEADLESS").is_none() {
        init_log(ui_log(), false);
        crate::exit_trace::install("taji ui");
        std::process::exit(crate::subcommands::run("ui", &[]));
    }
    // Before the vault can open, and past every subcommand, which stays dumpable.
    let hardened = taji_host::harden::harden();
    if let Err(why) = env_binding() {
        eprintln!("{why}");
        std::process::exit(2);
    }
    #[cfg(windows)]
    if let Some(why) = package_refusal(package_full_name().as_deref()) {
        eprintln!("{why}");
        std::process::exit(1);
    }
    // One Taji per state dir: a second kernel leaves before it binds anything,
    // and before it opens the log, which is the owner's.
    let state_dir = taji_persist::state_dir();
    let state_lock = crate::instance::acquire(&state_dir);
    if let Some((code, why)) = lock_refusal(&state_lock, &state_dir) {
        eprintln!("{why}");
        if code == 0 {
            return;
        }
        std::process::exit(code);
    }
    if let Err(why) = state_version_gate(&state_dir, crate::VERSION) {
        eprintln!("{why}");
        std::process::exit(1);
    }
    // The wire's port is taken before anything else is: a kernel that cannot
    // listen has no client, so it leaves holding nothing.
    let wire = wire_listener(std::env::var_os("TAJI_WIRE").as_deref())
        .and_then(|listener| {
            listener
                .map(|listener| {
                    let port = listener
                        .local_addr()
                        .map_err(|e| format!("wire: no local address ({e})"))?
                        .port();
                    Ok((listener, port))
                })
                .transpose()
        })
        .unwrap_or_else(|why| {
            eprintln!("taji: {why}");
            std::process::exit(1)
        });
    if let Some((_, port)) = &wire {
        taji_host::proxy::never(*port);
    }
    // `TAJI_WIRE=0`'s true port, for every reader and child that inherits it.
    if let Some((_, port)) = &wire {
        // SAFETY: no thread or runtime runs yet, so nothing reads the
        // environment while it is written.
        unsafe { std::env::set_var("TAJI_WIRE", port.to_string()) };
    }
    // And one per store root: DuckDB holds `taji.duckdb` for one process.
    let store = crate::boot::opens_store_at_boot(std::env::var_os("TAJI_SNAPSHOT").as_deref())
        .then(taji_trading::hub::store::Store::open);
    if let Some(store) = &store {
        match store.connect() {
            Ok(()) => {}
            Err(taji_trading::hub::store::Open::Held(_)) => {
                eprintln!("another Taji owns {}", store.root.display());
                return;
            }
            Err(taji_trading::hub::store::Open::Failed(why)) => {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
    }
    let wire = wire.map(
        |(listener, port)| match crate::wire::mint_tokens(&state_dir, port) {
            Ok(tokens) => (tokens, listener),
            Err(e) => {
                eprintln!("{}", unwritten("wire tokens", &state_dir, &e));
                std::process::exit(1)
            }
        },
    );
    init_log(Some(state_dir.join("taji.log")), true);
    crate::exit_trace::install("taji");
    if let Some(store) = &store
        && let Err(why) = taji_trading::hub::listings::embed(store)
    {
        log::warn!("listings: the embedded bake did not load: {why}");
    }

    // Every log file must be attributable to a process at a
    // glance: concurrent instances produced indistinguishable logs.
    log::info!(
        "{}",
        boot_line(
            std::process::id(),
            std::env::var("RUST_LOG").ok().as_deref()
        )
    );
    // A kernel that cannot harden still runs: its memory stays open to the user's other programs.
    if let Err(why) = hardened {
        log::warn!("harden: {why}; this kernel's memory is readable by programs running as you");
    }
    let _state_lock = state_lock;
    // Before a plugin seats its indicator scripts or a Desk's versions load, so each compiles through it.
    crate::customs::cache(&state_dir);
    // An install's skill and whatever else its bundle carries, laid into the
    // Taji home before the wire serves; a lay means the agents Taji is
    // connected to hold an older skill, re-copied once the platforms are listed.
    // Then what an install set aside, removed.
    crate::boot::step(crate::boot::Step::Laying);
    let laid = crate::resources::lay_bundled();
    crate::resources::sweep_set_aside();

    // The trading + venue-ceremony runtime. The pipeline spawns its OWN runtime
    // on a separate thread (data::spawn_data_pipeline). Multi-thread so `tokio::spawn`
    // from the kernel loop dispatches even though the main thread never awaits.
    let tokio_rt = crate::exit_trace::BoundedRuntime::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("invariant: the trading tokio runtime is always constructible"),
    );
    let tokio_handle = tokio_rt.handle().clone();
    // Keep the runtime alive for the process lifetime — it's moved into
    // a local that outlives the kernel loop.
    // (Drop of tokio_rt shuts down the runtime, cancels its tasks and waits a bounded time.)

    let (proxy, lanes) = crate::data::wake_lanes();
    crate::exit_trace::quit_on_signal({
        let proxy = proxy.clone();
        move || {
            let _ = proxy.send_event(UserEvent::Signaled);
        }
    });
    let crate::data::Lanes {
        events,
        users,
        asked,
    } = lanes;

    // `TAJI_SNAPSHOT=<dir>` — this launch reads a recorded Desk off disk
    // instead of the world: nothing kept below, no subscription, no arm, and the
    // recording is the whole stack in `start` (`crate::tree::boot_from_snapshot`).
    let snapshot_dir = std::env::var_os("TAJI_SNAPSHOT");

    // The Desks are directories (`crate::desks_dir`), never read on a snapshot
    // boot, whose recording is the whole stack.
    let desks_root = crate::desks_dir::desks_dir()
        .filter(|_| crate::boot::opens_store_at_boot(snapshot_dir.as_deref()));

    // The compiled-in tier's door, then every plugin built with the loop's
    // wake in hand: a claim the core or another plugin holds ends the boot
    // here, before anything is served.
    // Every change under the active Desk, stamped in one place, on the loop
    // or off it. It exists whether or not the wire listens.
    let changes = crate::wire::ws::Stamper::booted();
    let native = std::sync::Arc::new(crate::native::Native::new(desks_root.clone()));
    let events_log = crate::wire::events::Events::new(changes.clone());
    let mut registry = crate::plugin::Registry::new(&proxy, Some(&state_dir));
    for plugin in plugins {
        registry.add(plugin(), &proxy, Some(&native));
    }
    // Python, for `TAJI_PLUGINS`'s Python rows and the sources' workers, both
    // behind the sandbox gate for a process with a network grant and the one
    // for a process without, each run at its first need and kept once
    // decided; what a SIGKILLed kernel left running is killed first.
    taji_host::reap(&state_dir);
    tokio_handle.spawn_blocking(|| FLOOR.get_or_init(floor_gap));
    let python = crate::python::runtime();
    let gate = {
        let state_dir = state_dir.clone();
        let kept: std::sync::Arc<[taji_host::sandbox::Kept; 2]> = std::sync::Arc::default();
        move |network: bool| {
            kept[usize::from(network)].get(|| canary_gate(&state_dir, network, || {}))
        }
    };
    registry.workers(std::sync::Arc::new(crate::python::Workers::new(
        python.clone(),
        state_dir.clone(),
        gate.clone(),
    )));
    // Then `TAJI_PLUGINS`'s process plugins, each admitted or a refused row,
    // whose asks the wire answers once it is served below; then the bundled
    // ones, which a `TAJI_PLUGINS` id overrides unless the package's own
    // `plugins/` holds it, read whatever `TAJI_BUNDLED` names.
    let wired = crate::wire::ws::Wired::default();
    let strategy_lanes = crate::strategies::lane::Lanes::default();
    let listed = registry.listed();
    if let Some(package) = crate::paths::packaged("plugins") {
        registry.reserve(&package);
    }
    if let Some(dir) = std::env::var_os("TAJI_PLUGINS") {
        registry.host(
            std::path::Path::new(&dir),
            &state_dir,
            &python,
            &proxy,
            gate.clone(),
            strategy_lanes.asks(crate::wire::ws::process_asks(
                wired.clone(),
                desks_root.clone(),
                listed.clone(),
            )),
        );
    }
    if let Some(dir) = crate::plugin::bundled_dir() {
        registry.bundle(
            &dir,
            &state_dir,
            &python,
            &proxy,
            gate.clone(),
            strategy_lanes.asks(crate::wire::ws::process_asks(
                wired.clone(),
                desks_root.clone(),
                listed.clone(),
            )),
        );
    }
    let plugins = std::sync::Arc::new(registry);
    // Weakly: each process's asks hold the lanes.
    let reach = std::sync::Arc::downgrade(&plugins);
    strategy_lanes.reach(std::sync::Arc::new(move |id| {
        let process = reach.upgrade()?.process(id)?;
        Some(crate::strategies::park::call(process))
    }));
    // Then the installed ones, seated idle, before the skill is laid.
    let installed = crate::install::Installed::open(
        plugins.clone(),
        crate::install::Host {
            state: state_dir.clone(),
            store: taji_trading::hub::store::Store::open(),
            python: python.clone(),
            gate: std::sync::Arc::new(gate.clone()),
            asks: strategy_lanes.asks(crate::wire::ws::process_asks(
                wired.clone(),
                desks_root.clone(),
                listed.clone(),
            )),
            resolve: taji_host::proxy::system,
        },
    );
    strategy_lanes.measure_by(crate::strategies::told(
        &state_dir,
        std::sync::Arc::downgrade(&plugins),
        desks_root.clone(),
    ));
    strategy_lanes.framed_by({
        let proxy = proxy.clone();
        std::sync::Arc::new(move || {
            for path in ["strategies", "link"] {
                let changed = taji_trading::ModelEvent::Changed { path: path.into() };
                let _ = proxy.send_event(UserEvent::Trading(changed));
            }
        })
    });
    if plugins.any() {
        log::info!("plugins: {}", plugins.line());
    }
    let plugins_laid = crate::resources::lay_plugins(&plugins);
    // The active Desk and zone the last launch kept in the settings, read and
    // kept beside the Desks: neither under `TAJI_STATELESS=1` nor on a
    // snapshot boot.
    let kept = desks_root
        .is_some()
        .then(|| crate::wire::settings::Settings::install(&taji_persist::state_dir()));
    let restore_plan = match kept {
        Some(settings) => crate::restore_plan::RestorePlan::from_settings(settings),
        None => {
            match snapshot_dir.as_deref() {
                Some(dir) => log::info!(
                    "snapshot boot: {} — nothing kept",
                    std::path::Path::new(dir).display()
                ),
                None => log::info!("persist boot: TAJI_STATELESS=1 — fresh boot, nothing kept"),
            }
            crate::restore_plan::RestorePlan::default()
        }
    };

    if let Some(root) = desks_root.as_deref() {
        crate::desks_dir::unflatten(root);
        crate::desks_dir::set_aside_unread(root);
    }
    let mut loaded_desks = desks_root
        .as_deref()
        .map(crate::desks_dir::load)
        .unwrap_or_default();
    restore_plan.order(&mut loaded_desks);
    for (id, path) in crate::boot::unseated_desks(
        snapshot_dir.as_deref(),
        crate::desks_dir::desks_dir().as_deref(),
    ) {
        native.desk_unrestored(id, path);
    }
    if let Some(root) = desks_root.as_deref() {
        log::info!(
            "persist boot: {} desk(s) under {}",
            loaded_desks.len(),
            root.display()
        );
    }

    // The eager re-lock: the TTL ends the vault session
    // whether or not anything touches the vault. First, the device probe
    // (it may wait on the helper): `link` says the device once it lands.
    {
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            crate::entitlements::device::probe();
            if proxy.send_event(UserEvent::VaultChanged).is_err() {
                return;
            }
            loop {
                std::thread::sleep(vault::TICK);
                if vault::tick(taji_types::clock::system_now()) {
                    log::info!("vault locked: TTL");
                    if proxy.send_event(UserEvent::VaultChanged).is_err() {
                        return;
                    }
                }
            }
        });
    }

    // The trading root, on the sim arm, at boot. Both
    // the sim arm needs nothing external. A snapshot boot
    // (`TAJI_SNAPSHOT`) skips it: a recording is read, never traded from.
    crate::boot::step(crate::boot::Step::Trading);
    let trading = if snapshot_dir.is_some() {
        log::info!("snapshot boot: no arm");
        crate::trading::TradingState::inert()
    } else {
        let proxy = proxy.clone();
        let wake = proxy.clone();
        let mut trading = crate::trading::TradingState::boot(
            &tokio_handle,
            move |event| {
                let _ = proxy.send_event(UserEvent::Trading(event));
            },
            None,
            plugins.vendors().clone(),
            crate::strategies::Strategies::over(
                &state_dir,
                crate::entitlements::vault::session().as_deref(),
                crate::strategies::running(&state_dir, std::sync::Arc::downgrade(&plugins)),
            )
            .with_lanes(strategy_lanes.clone()),
            move |woke| {
                let _ = wake.send_event(UserEvent::TradingWake(woke));
            },
        );
        // An armed child's sandbox is the one a process without a network grant gets.
        trading.children_under(
            std::sync::Arc::new(move || gate(false)),
            tokio_handle.clone(),
        );
        trading.hear_children(installed.armed_health());
        trading.hear_holds(events_log.clone());
        trading
    };
    native.seat_plane(trading.plane());

    let pipeline = data::spawn_data_pipeline(trading.plane(), Some(proxy.clone()));

    // No desk until the user or the wire makes one; `start` restores any
    // the desks directory holds.
    let desks = Desks::empty();

    // The nodes `/ws/live` frames carry whole, filled by the loop only while
    // the wire listens.
    let carried = crate::wire::ws::Carried::default();
    trading.plane().frame(changes.clone(), carried.clone());

    // A joined read's candidate landing behind it frames `get/<product>`, so
    // the window refetches it. The seated hub is taken again each second: a
    // relink seats a new one.
    {
        let plane = trading.plane();
        let changes = changes.clone();
        tokio_handle.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            let mut seated: Option<(usize, tokio::sync::broadcast::Receiver<_>)> = None;
            loop {
                let held = plane.held();
                let at = held
                    .as_ref()
                    .map(|hub| std::sync::Arc::as_ptr(hub) as usize);
                if seated.as_ref().map(|(was, _)| *was) != at {
                    seated = held.map(|hub| (std::sync::Arc::as_ptr(&hub) as usize, hub.landed()));
                }
                let Some((_, landed)) = seated.as_mut() else {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    continue;
                };
                match tokio::time::timeout(std::time::Duration::from_secs(1), landed.recv()).await {
                    Ok(Ok(product)) => {
                        let path = format!("get/{}", product.wire());
                        let _ = changes.send(taji_trading::ModelEvent::Changed { path });
                    }
                    Ok(Err(RecvError::Closed)) => seated = None,
                    Ok(Err(RecvError::Lagged(_))) | Err(_) => {}
                }
            }
        });
    }

    // The agent platforms this machine has and the bridge they run: the
    // wire's three verbs act on it and the root's `agent` reads it.
    let agents = std::sync::Arc::new(crate::wire::agents::Agents::boot(&taji_persist::state_dir()));

    // The newer release the `update_url` setting's page names, which the root's `update` reads.
    let update = std::sync::Arc::new(crate::update::Update::new(taji_persist::state_dir()));

    // `TAJI_WIRE=<port>` — the tree over TCP, for a second client, bound at
    // boot. Unset means no listener.
    // The sockets' indicator streams; with no wire, nothing joins them.
    let mut indicator_sinks = std::sync::Arc::new(crate::indicators::Sinks::default());
    let mut small = None;
    let mut installed_settings = kept;
    let recorded = crate::recorder::Listing::default();
    if let Some((tokens, listener)) = wire {
        match listener.local_addr() {
            Ok(addr) => log::info!("wire: listening on {addr}"),
            Err(e) => log::info!("wire: listening ({e})"),
        }
        let asks = proxy.clone();
        let renewing = proxy.clone();
        let switched = proxy.clone();
        let cache = taji_trading::hub::store::Store::open();
        let listing = recorded.clone();
        // The history plane these reads answer through, which follows
        // every re-seat of the root.
        let plane = trading.plane();
        let wire_changes = changes.clone();
        small = Some(carried.clone());
        let wire_small = carried.clone();
        let state = taji_persist::state_dir();
        let settings = crate::wire::settings::Settings::install(&state);
        installed_settings = Some(settings);
        let sounds = crate::wire::sounds::Sounds::load(&state);
        // The platforms' list, read once off the boot path: a child
        // the listener never waits on, framed `agent` when it lands;
        // every registered row not running this bridge registered with
        // it; then the skill again for every platform running this
        // bridge, when this boot laid a new one or moved a plugin's files.
        {
            let (agents, changes) = (agents.clone(), changes.clone());
            std::thread::spawn(move || {
                let _ = agents.detect(&changes);
                agents.repair(&changes);
                if (laid || plugins_laid)
                    && let Ok(home) = crate::home::taji_home()
                {
                    crate::wire::agents::skill_resync(&home);
                }
            });
        }
        // Asked only where a client can read the answer.
        crate::update::watch(update.clone(), changes.clone(), &tokio_handle);
        let agents = agents.clone();
        let wire_agents = agents.clone();
        let agent_changes = changes.clone();
        let seated = plane.clone();
        let owned: std::sync::Arc<dyn taji_trading::hub::HistoryPlane> = plane.clone();
        let streamed = owned.clone();
        let views = crate::views::Host::new(
            move || seated.models(),
            plane.clone(),
            changes.clone(),
            tokio_handle.clone(),
        );
        indicator_sinks = views.indicators().clone();
        let market = match snapshot_dir.as_deref() {
            Some(dir) => pipeline
                .subscriber()
                .recorded(crate::tree::recorded_bars(std::path::Path::new(dir))),
            None => pipeline.subscriber(),
        };
        let local = tokens.of(taji_plugin::Scope::Local).to_string();
        let playbook_plugins = plugins.clone();
        let data_plugins = plugins.clone();
        let answer = crate::wire::serve(
            listener,
            tokens,
            state.clone(),
            plugins.clone(),
            move || settings.one_click(),
            move |request| {
                // Deep history, the agent platforms and the venue-held
                // account reads are answered HERE, on the connection
                // session: a store read, a `taji-register` run or a paged
                // vendor fetch would
                // block the kernel loop every other request bounces
                // through. Nothing else skips the app.
                if let Some(reply) =
                    crate::wire::cache::intercept(&request, &state, &cache, &wire_changes)
                {
                    return reply;
                }
                if let Some(reply) = crate::recorder::intercept(&request, &listing, &cache) {
                    return reply;
                }
                if let Some(reply) =
                    crate::wire::sounds::intercept(&request, &sounds, &wire_changes)
                {
                    return reply;
                }
                if let Some(reply) =
                    crate::wire::settings::intercept(&request, settings, &wire_changes, &wire_small)
                {
                    if request.method == "POST" && reply.status == 200 {
                        plane.switch_data();
                    }
                    // The hub routes as the switch says first, so the
                    // charts' reload reads through it.
                    if crate::wire::settings::switches_data(&reply) {
                        let _ = switched.send_event(UserEvent::DataSwitched);
                    }
                    return reply;
                }
                if let Some(reply) =
                    crate::wire::agents::intercept(&request, &agents, &agent_changes)
                {
                    return reply;
                }
                if let Some(reply) = crate::report::intercept(&request, &state) {
                    return reply;
                }
                if let Some(reply) = crate::playbooks::intercept(&request, &playbook_plugins) {
                    return reply;
                }
                if let Some(reply) = crate::wire::data::intercept(
                    &request,
                    &cache,
                    &owned,
                    now_utc_secs(),
                    &|product| data_plugins.written(product),
                ) {
                    return reply;
                }
                if let Some(reply) =
                    crate::wire::options::intercept(&request, plane.as_ref(), now_utc_secs())
                {
                    return reply;
                }
                if let Some(reply) =
                    crate::wire::seasonals::intercept(&request, plane.as_ref(), now_utc_secs())
                {
                    return reply;
                }
                ask_loop(&asks, request)
            },
            move |left, chat| {
                let _ = renewing.send_event(UserEvent::Renewed {
                    left: left.to_string(),
                    chat,
                });
            },
            changes.clone(),
            events_log.clone(),
            carried,
            wire_agents,
            market,
            views,
            tokio_handle.clone(),
        )
        .answer();
        // Set once, here: nothing else sets it.
        let _ = wired.set((local, answer, streamed));
    }
    // Each `[process] start = "boot"` plugin starts now, after the wire that answers its asks.
    plugins.run(&tokio_handle);

    let indicator_host = plugins.indicators();
    crate::customs::load(&indicator_host.customs, &loaded_desks);
    let studies = crate::study::runs::Runs::framing(changes.clone());
    let recorder =
        crate::recorder::Recorder::new(taji_types::clock::now(), recorded, changes.clone());
    let reaper =
        crate::written::reaper::Reaper::new(crate::written::reaper::Policy::default(), &changes);
    let loop_watch = telemetry::LoopWatch::default();
    loop_watch.watch();
    let mut app = App {
        native,
        events: events_log,
        changes,
        small,
        settings: installed_settings,
        plugins,
        installed,
        quit_requested: false,
        desks,
        last_persisted_desks: HashMap::new(),
        kv_refused: HashMap::new(),
        desks_root,
        agents,
        update,
        series: HashMap::new(),
        watch_feeds: HashMap::new(),
        dailies: DailyPass::default(),
        cells: crate::reach::Cells::default(),
        trades_as: HashMap::new(),
        loaded_desks,
        last_persist: Instant::now(),
        last_poll: Instant::now(),
        recorder,
        over_budget_turns: 0,
        restore_plan: Some(restore_plan),
        tokio_handle,
        wake: proxy,
        display_tz: default_tz(),
        stage: crate::wire::Stage::Paper,
        cursor: crate::wire::Crosshair::default(),
        point: crate::wire::Pointer::default(),
        takeaways: crate::wire::Takeaways::default(),
        sources: crate::wire::ToolSources::default(),
        pipeline,
        users,
        asked,
        backlog: VecDeque::new(),
        persist_pending: VecDeque::new(),
        last_reconcile: Instant::now(),
        deep_history_in_flight: None,
        panned: HashSet::new(),
        deep_history_exhausted: HashSet::new(),
        deep_history_refused: HashMap::new(),
        load_refused: HashMap::new(),
        frozen_refused: HashMap::new(),
        pending_wire_range: None,
        previews: crate::preview_lease::Leases::default(),
        time_to_drawable_pending: None,
        reveal_context: None,
        deep_history_started_at: None,
        indicators: crate::indicators::Store::new(indicator_host.clone()),
        indicator_host,
        indicator_sinks,
        pane_edits: HashMap::new(),
        agent_props: HashMap::new(),
        undo_framed: std::cell::RefCell::default(),
        trading,
        strategy_lanes,
        tickets: std::collections::BTreeMap::new(),
        draft_quotes: std::collections::BTreeMap::new(),
        link_slots: crate::entitlements::LinkSlots::default(),
        linking: crate::entitlements::linking::Linking::default(),
        vaulting: crate::entitlements::linking::Vaulting::default(),
        proving: None,
        dev_unlock: dev_unlock(
            std::env::var_os("TAJI_DEV_UNLOCK").as_deref(),
            &taji_persist::state_dir(),
            &taji_persist::own_state_dir(),
        ),
        link_memo: std::cell::RefCell::default(),
        ticket_memo: std::cell::RefCell::default(),
        bar_handles: std::cell::RefCell::default(),
        link_wakes: (Instant::now(), 0),
        held: crate::wire::Held::default(),
        studies,
        reaper,
        ended_drafts: std::collections::BTreeSet::new(),
        loop_watch,
    };

    app.indicators.set_subscriber(app.pipeline.subscriber());
    let plane = app.trading.plane();
    let products = plane.clone();
    let watches = plane.clone();
    app.indicators
        .set_read_actions(std::sync::Arc::new(move |symbol, from, read| {
            let now =
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
            crate::indicators::read_actions(symbol, from, read, plane.as_ref(), now)
        }));
    app.indicators.set_read_products(read_products(
        products,
        taji_brokerage::read::Lane::Interactive,
    ));
    app.indicators
        .set_watch_products(std::sync::Arc::new(move |item, product, words| {
            crate::indicators::watch_product(item, product, words, watches.as_ref())
        }));
    app.loop_watch.enter("start", None, Instant::now());
    app.start();
    app.dev_unlock_at_boot();
    app.loop_watch.leave(Instant::now());
    let reason = loop {
        if let Some(reason) = app.pass(&events) {
            break reason;
        }
    };
    app.stop();
    crate::exit_trace::exiting("taji", reason);
}

/// [`crate::indicators::read_product`] over `plane` on `lane`, as of the
/// kernel's clock at each read.
fn read_products(
    plane: std::sync::Arc<crate::trading::Plane>,
    lane: taji_brokerage::read::Lane,
) -> crate::indicators::ReadProducts {
    std::sync::Arc::new(move |item, product, words, from| {
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        crate::indicators::read_product(item, product, words, from, plane.as_ref(), lane, now)
    })
}

/// `request` answered on the loop: posted on the user lane, the connection
/// thread blocked until the loop replies.
fn ask_loop(asks: &crate::data::Wake, request: crate::wire::Request) -> crate::wire::Reply {
    let (reply, answer) = std::sync::mpsc::sync_channel(1);
    if asks.send_event(UserEvent::Wire { request, reply }).is_err() {
        return crate::wire::Reply::refusal(Code::AppGone, "the app is gone");
    }
    answer
        .recv()
        .unwrap_or_else(|_| crate::wire::Reply::refusal(Code::AppGone, "no answer"))
}

/// User-lane events a pass or a slice serves at most.
const USER_BURST: usize = 32;
/// Background events a pass handles after its first, before its turn.
const BACKGROUND_BURST: usize = 64;
/// Messages a slice of the drain applies before the user lane is served.
const SLICE_MSGS: usize = 16;
/// How long a slice of the drain runs before the user lane is served.
const SLICE: Duration = Duration::from_millis(4);
/// How long a turn's drain runs before the rest carries to the next turn.
/// Not a ceiling: one message runs whole (custom-script history recomputes
/// share `indicators`' `SCRIPT_HISTORY_BUDGET` per message, carrying
/// remaining stale scripts to the next turn), as does one Desk's `write_if_changed`.
const TURN_BUDGET: Duration = Duration::from_millis(8);
/// The longest an idle loop sleeps past its deadlines' check.
const IDLE_WAIT: Duration = Duration::from_millis(100);
/// How old a persist pass is when it writes every Desk left, waiting user
/// events or not.
const PERSIST_CEILING: Duration = crate::persist_capture::PERSIST_INTERVAL.saturating_mul(2);

/// Whether a slice ends after its `n`th message, `elapsed` in: a history
/// moved a series whole, so the user lane goes next.
fn slice_ends(history: bool, n: usize, elapsed: Duration) -> bool {
    history || n >= SLICE_MSGS || elapsed >= SLICE
}

/// How long the loop sleeps for its next event: not at all unless `idle`
/// (no backlog, no user event waiting), else until `deadline`, at most
/// [`IDLE_WAIT`].
fn deadline_of(deadline: Instant, now: Instant, idle: bool) -> Duration {
    if idle {
        deadline.saturating_duration_since(now).min(IDLE_WAIT)
    } else {
        Duration::ZERO
    }
}

/// A message that moves its series' bars whole.
fn is_history(msg: &DataMessage) -> bool {
    matches!(
        msg,
        DataMessage::AtomicLoad { .. }
            | DataMessage::DeepHistory { .. }
            | DataMessage::HistoricalExtension { .. }
    )
}

/// How long a symbol no provider streams waits before it is asked again, so a
/// venue linked later is picked up without a relaunch.
const WATCH_REASK: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether a read last `asked` then is asked now: never asked, or [`WATCH_REASK`] ago.
fn reask_due(asked: Option<Instant>) -> bool {
    asked.is_none_or(|at| at.elapsed() >= WATCH_REASK)
}

/// What a continuous chart pane trades as ([`taji_trading::hub::trades_as`]),
/// as last read, and the read in flight.
struct TradesAsRead {
    item: Subject,
    /// The provider the pane's bars last came from; `None` before any, the
    /// ranking's then.
    provider: Option<taji_brokerage::ProviderId>,
    held: Option<Result<taji_trading::hub::TradesAs, String>>,
    /// The read on its own thread: a vendor round trip, and the app thread
    /// never waits on one.
    read: Option<std::sync::mpsc::Receiver<Result<taji_trading::hub::TradesAs, String>>>,
    /// `None` until first asked.
    asked: Option<Instant>,
    /// Whether its bars were refused as no provider serving a continuous
    /// ([`taji_brokerage::ReadError::no_continuous`]): the pane then charts
    /// the contract it trades as.
    refused: bool,
    /// The contract the pane's series is bound to, under its own key.
    charted: Option<taji_brokerage::Instrument>,
}

impl TradesAsRead {
    fn new(item: Subject) -> Self {
        Self {
            item,
            provider: None,
            held: None,
            read: None,
            asked: None,
            refused: false,
            charted: None,
        }
    }

    /// The held contract, where the pane should chart it and does not yet.
    fn rebinds(&self) -> Option<&taji_brokerage::Instrument> {
        match &self.held {
            Some(Ok(held)) if self.refused && self.charted.as_ref() != Some(&held.instrument) => {
                Some(&held.instrument)
            }
            _ => None,
        }
    }
}

/// One symbol's hold on the hub's quote upstream, shared by every desk's
/// watches and watchlists on it.
struct WatchFeed {
    held: Result<taji_trading::hub::Feed, String>,
    spot: Option<rust_decimal::Decimal>,
    /// The newest trade time `spot` took ([`crate::watches::latest_spot`]).
    spot_at: i64,
    /// `None` until first asked.
    asked: Option<Instant>,
    /// A watchlist row's previous close, volume and session close
    /// ([`DailyPass`]'s).
    daily: crate::watchlist::Daily,
    /// A moving watch's closed bars, by interval word.
    windows: HashMap<crate::watches::Span, crate::watches::Window>,
}

/// A watch feed's symbol and the session its ticks keep.
type FeedKey = (Subject, taji_brokerage::EquitySession);

/// A watchlist row's quotes: every session's.
const LISTED: taji_brokerage::EquitySession = taji_brokerage::EquitySession::H24;

/// A minute: how often the listed rows are passed over again, the grain of an
/// open session's volume.
const DAILY_REREAD: Duration = Duration::from_secs(60);

/// The listed rows' daily figures, read on one thread at a time through one
/// [`crate::watchlist::DailyReader`]: a vendor round trip, which the app
/// thread never waits on.
#[derive(Default)]
struct DailyPass {
    reader: std::sync::Arc<std::sync::Mutex<crate::watchlist::DailyReader>>,
    /// The rows (and the provider streaming each) the last pass was over, and
    /// when it began.
    rows: std::collections::BTreeMap<Subject, Option<String>>,
    at: Option<Instant>,
    /// The running pass's rows as they land.
    landing: Option<std::sync::mpsc::Receiver<(Subject, Option<crate::watchlist::Daily>)>>,
}

impl DailyPass {
    /// Puts the rows the running pass has read into their feeds.
    fn land(&mut self, feeds: &mut HashMap<FeedKey, WatchFeed>) {
        use std::sync::mpsc::TryRecvError;
        while let Some(landing) = &self.landing {
            match landing.try_recv() {
                Ok((item, daily)) => {
                    if let Some(feed) = feeds.get_mut(&(item, LISTED)) {
                        feed.daily = daily.unwrap_or_default();
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.landing = None,
            }
        }
    }

    /// A pass over `rows`, unless one runs: at once when a row or its
    /// streaming provider is new (a provider linked mid-day is asked at once),
    /// else every [`DAILY_REREAD`].
    fn ask(
        &mut self,
        rows: std::collections::BTreeMap<Subject, Option<String>>,
        plane: &std::sync::Arc<crate::trading::Plane>,
    ) {
        if rows.is_empty() {
            self.rows.clear();
            return;
        }
        let fresh = self.at.is_some_and(|at| at.elapsed() < DAILY_REREAD);
        if self.landing.is_some() || (fresh && rows == self.rows) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (reader, plane, passed) = (self.reader.clone(), plane.clone(), rows.clone());
        std::thread::spawn(move || {
            let mut reader = reader.lock().expect("never poisoned");
            for (item, source) in passed {
                let daily = reader.read(
                    &item,
                    source,
                    plane.as_ref(),
                    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()),
                );
                if tx.send((item, daily)).is_err() {
                    return;
                }
            }
        });
        (self.rows, self.at, self.landing) = (rows, Some(Instant::now()), Some(rx));
    }
}

impl WatchFeed {
    /// Takes the newest spot the upstream sent; a lapse drops the hold.
    fn drain(&mut self) {
        if let Ok(ticks) = &mut self.held {
            match crate::watches::latest_spot(ticks, &mut self.spot_at) {
                Ok(Some(spot)) => self.spot = Some(spot),
                Ok(None) => {}
                Err(why) => {
                    self.held = Err(why);
                    self.asked = Some(Instant::now());
                }
            }
        }
    }

    fn quote(&self) -> crate::watchlist::Quote {
        let (source, refused) = match &self.held {
            Ok(ticks) => (Some(ticks.provider().wire().to_string()), None),
            Err(why) => (None, Some(why.clone())),
        };
        crate::watchlist::Quote {
            last: self.spot,
            last_at: (self.spot_at != i64::MIN).then_some(self.spot_at / 1_000_000_000),
            prev_close: self.daily.prev_close,
            volume: self.daily.volume,
            session_close: self.daily.session_close,
            extended_from: self.daily.extended_from,
            source,
            refused,
        }
    }
}

/// What `desks/new` checks its recipe against, owned, so the check runs off
/// the turn ([`App::new_desk_by`]).
pub struct Founding {
    name: Option<String>,
    instructions: Option<String>,
    recipe: crate::recipe::Recipe,
    played: Option<(String, Vec<crate::study::stat::Assumed>)>,
    plain: bool,
    dry: bool,
    world: crate::plugin::readiness::World,
    host: taji_indicators_host::IndicatorHost,
    chart: (Subject, Timeframe),
    settings: Option<&'static crate::wire::settings::Settings>,
    now: i64,
}

// `UserEvent` is `Debug`; the world and the host are not.
impl std::fmt::Debug for Founding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Founding")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Founding {
    fn check(
        &self,
        check: impl FnOnce(
            &crate::recipe::Recipe,
            &crate::recipe::Ground,
        ) -> Result<crate::recipe::Checked, Vec<crate::recipe::Refusal>>,
    ) -> Result<crate::recipe::Checked, Vec<crate::recipe::Refusal>> {
        check(
            &self.recipe,
            &crate::recipe::Ground {
                world: &self.world,
                host: &self.host,
                chart: self.chart.clone(),
                settings: self.settings,
                now: self.now,
            },
        )
    }
}

struct App {
    /// `POST /verb/ui/quit` has been answered. The loop exits after the reply
    /// is sent, so `stop()` runs the same final flush a quit does.
    quit_requested: bool,
    /// Runtime root. `Desks` carries one or more
    /// product `Desk`s; the active workspace owns the `PaneLayout`
    /// which holds the `ChartPane`.
    desks: Desks,
    /// The kept globals read at boot, parked in `main()` and
    /// CONSUMED on the first `start()` realization that restores desks
    /// (`Option::take`).
    restore_plan: Option<crate::restore_plan::RestorePlan>,
    /// The Desks read off the desks directory at boot, consumed by the first
    /// `start()`: when there are any, `start` rebuilds the `Desks` from them
    /// (via the `from_record` family). Empty (fresh / stateless / every
    /// directory skipped) boots with no Desk.
    loaded_desks: Vec<crate::desks_dir::LoadedDesk>,
    /// Where the Desks' directories live (`crate::desks_dir::desks_dir`);
    /// `None` under `TAJI_STATELESS=1` and on a snapshot boot, when nothing
    /// about a Desk is written.
    desks_root: Option<std::path::PathBuf>,
    /// The agent platforms and the bridge they run (`wire::agents`): the
    /// wire's verbs act on it, the root's `agent` reads it.
    agents: std::sync::Arc<crate::wire::agents::Agents>,
    /// The newer release the `update_url` setting's page names (`crate::update`): its ask writes it,
    /// the root's `update` reads it.
    update: std::sync::Arc<crate::update::Update>,
    /// What each Desk's `series` rows resolved to. The rows themselves live on
    /// the Desk (and so on disk); this is the dataset version each one is
    /// reading, rebound at boot and whenever the name gains a newer one.
    series: HashMap<DeskId, Vec<(taji_pane_layout::SeriesRecord, crate::series::Bound)>>,
    /// Every plugin, added at boot or seated after it (`crate::plugin`): the
    /// wire dispatches their verbs and nodes off it, the loop their events.
    plugins: std::sync::Arc<crate::plugin::Registry>,
    /// The plugins installed from the registry (`crate::install`).
    installed: std::sync::Arc<crate::install::Installed>,
    /// The compiled-in tier's door, which every plugin's `build` was handed.
    native: std::sync::Arc<crate::native::Native>,
    /// The events log, which plugins' rows land in from the boot on and the
    /// wire reads when it listens.
    events: std::sync::Arc<crate::wire::events::Events>,
    /// Every unfired watch's symbol, held on the hub's quote upstream.
    /// By symbol and the session its ticks keep, `None` every session's.
    watch_feeds: HashMap<FeedKey, WatchFeed>,
    /// The listed rows' daily figures, read through one `Days`.
    dailies: DailyPass,
    /// The listed rows' product cells, landed in `studies`' reach.
    cells: crate::reach::Cells,
    /// What each continuous chart pane trades as, by pane id
    /// ([`Self::poll_trades_as`]).
    trades_as: HashMap<u32, TradesAsRead>,
    /// What each Desk's `desk.json`, `layout.json` and `notes.jsonl` last held
    /// ([`crate::desks_dir::write_if_changed`]'s slots), so an idle steady state
    /// writes nothing. An entry is dropped when its desk is deleted.
    last_persisted_desks: HashMap<DeskId, [String; 3]>,
    /// Each kept global's value the settings last refused, not asked again
    /// until the value moves ([`Self::persist_kv`]).
    kv_refused: HashMap<String, String>,
    /// Drives [`crate::persist_capture::is_persist_due`] from `turn`,
    /// which also wakes the loop by the next deadline.
    last_persist: Instant,
    /// Drives [`crate::persist_capture::is_poll_due`] from `turn`.
    last_poll: Instant,
    recorder: crate::recorder::Recorder,
    /// Turns over the frame budget so far: [`telemetry::TurnTiming::log`] warns on the first and every 100th.
    over_budget_turns: u64,
    /// Every change under the active Desk — trading re-rooted and chart —
    /// and what `/ws/live` subscribes to.
    changes: crate::wire::ws::Stamper,
    /// The `link` and `ui` nodes [`Self::changed`] stores for `/ws/live`'s
    /// frames to carry; `None` while the wire does not listen.
    small: Option<crate::wire::ws::Carried>,
    /// The installed settings, which the kernel reads the last session chosen
    /// from and keeps it, the active Desk and the zone in; `None` with neither
    /// a wire nor anything kept (`TAJI_STATELESS=1`, a snapshot boot).
    settings: Option<&'static crate::wire::settings::Settings>,
    /// Handle to the tokio runtime created at startup. The main thread is NOT
    /// a tokio async context, so every spawn from the kernel loop goes through
    /// this handle.
    tokio_handle: tokio::runtime::Handle,
    /// Cloned into spawned tasks so they post `UserEvent`s back to the loop.
    wake: crate::data::Wake,
    /// The app-level zone selection: `ui/display_tz` and the persisted kv.
    display_tz: jiff::tz::TimeZone,
    /// The window's stage, set by the account picked in the book chip; `Paper` at every launch, never persisted.
    stage: crate::wire::Stage,
    /// `ui/cursor`, as the window last posted it; never persisted.
    cursor: crate::wire::Crosshair,
    /// `ui/point`, the agent's last point; never persisted.
    point: crate::wire::Pointer,
    /// Each Desk's takeaway, `ui/takeaway` the newest; never persisted.
    takeaways: crate::wire::Takeaways,
    /// `ui/sources`, the tools the agent last said it read; never persisted.
    sources: crate::wire::ToolSources,
    pipeline: data::PipelineHandle,
    /// The user lane ([`data::Lanes::users`]): served before the background
    /// events and between the pipeline's messages.
    users: mpsc::Receiver<UserEvent>,
    /// User events posted and not yet served ([`data::Lanes::asked`]).
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Pipeline messages taken in and not yet applied, carried across turns.
    backlog: VecDeque<DataMessage>,
    /// The Desks a persist pass begun has yet to write.
    persist_pending: VecDeque<DeskId>,
    /// When the reconcilers last ran.
    last_reconcile: Instant,
    /// The subscription a `LoadDeepHistory` was sent on, by its request id,
    /// until its last `DeepHistory` (no `more`) arrives; in flight only while
    /// a pane still holds it ([`Self::scrolling`]). At most one ask is
    /// outstanding.
    deep_history_in_flight: Option<u64>,
    /// The panes whose last move was a pan ([`Shown`]).
    panned: HashSet<PaneId>,
    /// The series whose `DeepHistory { exhausted: true }` was received. Each
    /// is off the prefetch triggers; reset on symbol/timeframe switch.
    deep_history_exhausted: HashSet<data::SubscriptionKey>,
    /// The hub's words for the last chunk it refused, per series. Holds that
    /// series off the scroll and floor triggers until a wire range asks again —
    /// a refusal is not exhaustion, but re-asking every turn would hammer a
    /// rate-limited vendor.
    deep_history_refused: HashMap<data::SubscriptionKey, String>,
    /// The hub's words for each refused first load, by the subscription's
    /// request id; a load landing on that id, or the pane subscribing afresh
    /// under a new one, ends it.
    load_refused: HashMap<u64, String>,
    /// The words for each frozen window pane's refused load, with the binding
    /// it was asked under: such a pane holds no subscription, so
    /// [`Self::load_refused`] cannot key it by request id. A newer binding or
    /// a reveal ends it.
    frozen_refused: HashMap<PaneId, (taji_chart::ChartBinding, String)>,
    /// The one range a wire client asked to see behind the loaded extent,
    /// waiting on the deep-history load it started: `(desk, pane, start_utc,
    /// end_utc, chunks dispatched)`. One slot for the whole App — a second such
    /// ask is refused 409 while this one is armed.
    pending_wire_range: Option<(DeskId, taji_chart::PaneId, i64, i64, u8)>,
    /// The window's open indicator previews ([`crate::preview_lease`]).
    previews: crate::preview_lease::Leases,
    /// Latency span for a switch's first reveal. Armed in `apply_switch` on
    /// the cold-load path; finished in `reveal_chart`. Records into
    /// `TIME_TO_DRAWABLE_LATENCY`.
    time_to_drawable_pending: Option<telemetry::ManualSpanTimer>,
    /// The session a cache-miss subscribe was dispatched in, which gates the
    /// primary pane's reveal and labels the telemetry spans. `None` on cache
    /// hits and between subscribes.
    reveal_context: Option<taji_types::Session>,
    /// Latency span for deep-history round-trip. Armed when LoadDeepHistory
    /// is sent; finished when the DeepHistory message arrives and the
    /// merge_historical completes. Records into `DEEP_HISTORY_CHUNK_LATENCY`.
    deep_history_started_at: Option<telemetry::ManualSpanTimer>,

    /// The catalog every plugin registered and every Desk's customs: what a
    /// binding validates, streams and pins against
    /// (`ChartCommand::AddIndicator`'s apply path takes its `IndicatorRegistry`).
    indicator_host: taji_indicators_host::IndicatorHost,
    /// The streamed indicator instances, and the adapter's diffs.
    indicators: crate::indicators::Store,
    /// `/ws/market`'s `indicators` streams, pushed once a turn.
    indicator_sinks: std::sync::Arc<crate::indicators::Sinks>,
    /// Each chart pane's `view.panes` undo, by Desk and pane; not persisted.
    pane_edits: crate::undo_arbitration::Edits,
    /// The props of each pane and answer the agent wrote, by Desk and pane, as
    /// it last wrote them or was last told them: what `set_props` refuses its
    /// write over a hand's by, once. Not persisted.
    agent_props: HashMap<(DeskId, PaneId), serde_json::Value>,
    /// Each Desk's undo answer as its last `desk/<id>/undo` frame stated it
    /// ([`crate::undo_arbitration::identity`]), absent where none would act.
    /// A `RefCell` as `bar_handles`: `changed` is `&self`.
    undo_framed: std::cell::RefCell<HashMap<String, crate::undo_arbitration::Identity>>,

    /// The trading root, the mode, and the order/position lines. Boots
    /// on the sim arm at app start; a boot failure leaves every verb inert and
    /// the chart untouched.
    trading: crate::trading::TradingState,
    /// What arms a strategy and draws its arm form.
    strategy_lanes: crate::strategies::lane::Lanes,

    /// What each bound row's ticket holds between pushes, by handle: the
    /// symbol and spot it opened on, the last advisory verdict, and the token
    /// that keeps a stale one off the face. The draft itself is the model's.
    /// The native surface's own is the book's.
    tickets: std::collections::BTreeMap<String, crate::trading::ticket::TicketState>,
    /// Each open ticket's hold on its quotes, by handle.
    draft_quotes: std::collections::BTreeMap<String, crate::trading::ticket::DraftQuotes>,

    /// The link ceremony in flight, with the token its
    /// `UserEvent::LinkCeremonyResult` must still hold to land: a cancel
    /// aborts it, so a probe still running cannot land after; the marker is written only on this token-gated main thread.
    link_slots: crate::entitlements::LinkSlots,
    /// The link lock: the one ceremony in flight, its blocked caller, and the
    /// last one's outcome (`link.linking`, `link.last`).
    linking: crate::entitlements::linking::Linking,
    /// The vault verb deriving on a blocking thread, its blocked caller and
    /// the token its `UserEvent::VaultDerived` must still hold to land.
    vaulting: crate::entitlements::linking::Vaulting,
    /// The live link whose device proof holds `vaulting`.
    proving: Option<Proving>,
    /// `TAJI_DEV_UNLOCK`: a device unlock keeps the device's secret, and
    /// opens from it ([`vault::Derive::UnlockDevice`]).
    dev_unlock: bool,
    /// `link`'s disk half ([`crate::entitlements::link::Skeleton`]), `None`
    /// until a read fills it; [`Self::linked`] overlays the live half on it.
    /// The memo is only as correct as its dirty set: every writer of a
    /// skeleton field takes it ([`Self::dirty_link`]) —
    /// - the vault (marker, device slot, TTL) and the device's kind:
    ///   `link_verb`'s every verb, and the lock thread's `VaultChanged`;
    /// - the venues' records and markers (method, source, sealed, tier,
    ///   refresh_by), the account rows (`mint_account_row` in the ceremony
    ///   arms, approve, alias, unlink) and the data keys: `AppVerb::Link`
    ///   at entry, `LinkCeremonyResult`, `link_frame`, `failed("link")` and
    ///   `changed("link")`, which every link verb and ceremony arm ends on;
    /// - the sim row a reboot's `Ground::now` mints: `credential_changed`,
    ///   `after_vault_opened`, `TradingWake`;
    /// - `prefer.json`, the data budget: `link_verb`;
    /// - every row's `strategies` and `allocated_usd`: the `link` frame
    ///   each change of the strategies makes (`TradingWake`, and the
    ///   strategies' own off the loop through the `Trading` arm).
    ///
    /// The `data.<provider>` switches and the grants have off-loop writers, so
    /// they are never in it ([`crate::entitlements::link::overlay`]);
    /// `DataSwitched` takes it all the same.
    link_memo: std::cell::RefCell<Option<crate::entitlements::link::Skeleton>>,
    /// Each chart pane's bars as the last tree converted them, so `tree_of`
    /// copies only a pane whose engine moved. A `RefCell` because `tree_of`
    /// is `&self`; the App is loop-only, so no borrow outlives one build.
    bar_handles: std::cell::RefCell<crate::tree::BarHandles>,
    /// Each staged row's ticket face as a model last composed it, beside the
    /// `trading/<id>/draft` node it composed: through a carry
    /// reboot's flight no model composes one, and a row kept bound shows this
    /// while its rendered book holds that draft. A `RefCell` as `bar_handles`.
    ticket_memo: std::cell::RefCell<
        std::collections::BTreeMap<String, (serde_json::Value, serde_json::Value)>,
    >,
    /// The `changed link` frames trading wakes sent since the instant, counted
    /// only while `crate::timing` debugs; logged and reset each minute.
    link_wakes: (Instant, u32),
    /// Requests that wait out a trading flight, their callers blocked on
    /// their connection threads.
    held: crate::wire::Held<std::sync::mpsc::SyncSender<crate::wire::Reply>>,
    /// Every study run since boot, with its progress.
    studies: crate::study::runs::Runs,
    /// When unused written plugins were last swept ([`Self::sweep_written`]).
    reaper: crate::written::reaper::Reaper,
    /// Drafts whose last answer ended, not yet dismissed ([`Self::dismiss_ended`]).
    ended_drafts: std::collections::BTreeSet<String>,
    /// The step this loop is in, for the watchdog `app` starts.
    loop_watch: telemetry::LoopWatch,
}

impl App {
    /// Validating -> (spawned) the venue's check on what was typed; the
    /// ceremony returns the validated credential and the **main-thread**
    /// `LinkCeremonyResult` commit stores it in the vault. Builds what the
    /// link proves right here, by how the venue links, long enough to move it
    /// into the ceremony: a pair, a Gateway's address or none, a login's
    /// record (here, where the vault's session reads the device id already
    /// sealed), or a public client's grant given. Every link is checked
    /// through the venue's `auth`; one with no auth is refused `method`.
    fn link_venue(
        venue: Venue,
        env: taji_trading::Env,
        typed: crate::wire::Typed,
        auth: Option<std::sync::Arc<dyn taji_plugin::vendor::Auth>>,
    ) -> Result<Ceremony, Code> {
        use crate::entitlements::ceremony::{Proving, login_record};
        use taji_plugin::vendor::LinkMethod;
        let facts = taji_trading::venues::facts(venue);
        let pair = || {
            let word = |name| typed.get(name).map(str::to_owned);
            Some(Credentials::new(word("key")?, word("secret")?))
        };
        let proving = match facts.link.map(|link| link.method) {
            Some(LinkMethod::Gateway) => Proving::Gateway(pair()),
            Some(LinkMethod::Key) => Proving::Pair(pair().ok_or(Code::Key)?),
            Some(LinkMethod::Login) => {
                let words: Vec<(&str, &str)> = (typed.0.iter())
                    .map(|(name, value)| (*name, value.as_str()))
                    .collect();
                Proving::Login(login_record(venue, env, &words))
            }
            // A public client's pair is a grant given: `key` the refresh
            // token, `secret` the client id, as `link/venue/start` mints them.
            Some(LinkMethod::Oauth) if facts.public_client => {
                Proving::grant_given(pair().ok_or(Code::Key)?)
            }
            _ => return Err(Code::Method),
        };
        let auth = auth.ok_or(Code::Method)?;
        // Before any dial: the commit seals what the venue answered, and a
        // closed vault would fail it `storage_failed` only after the probe.
        if vault::state() != VaultState::Unlocked {
            return Err(Code::Vault);
        }
        let record = taji_trading::config::key_record(env, venue).unwrap_or(venue.wire());
        // What is proved MOVES into the ceremony; nothing about it survives
        // on `App`.
        Ok((
            record.to_string(),
            Box::pin(crate::entitlements::ceremony::link(
                venue, env, auth, proving,
            )),
        ))
    }

    /// The other ceremony: the venue's own sign-in page, on a loopback
    /// listener this process owns, as its `auth` declares it. The listener is
    /// bound and the URL composed HERE, on the main thread, so
    /// `link.linking.url` carries it from the start and the kernel opens it (a
    /// refresh token given has neither); only the wait, the exchange and the
    /// venue's check go to the pool. The record rides back to the token-gated
    /// commit for the same reason the pasted pair does.
    fn link_oauth(
        venue: Venue,
        key: Option<String>,
        secret: Option<String>,
        callback: Option<String>,
        refresh_token: Option<String>,
        auth: Option<std::sync::Arc<dyn taji_plugin::vendor::Auth>>,
    ) -> Result<(Ceremony, Option<String>), Code> {
        if vault::state() != VaultState::Unlocked {
            return Err(Code::Vault);
        }
        let ceremony =
            crate::entitlements::oauth::begin(venue, auth, key, secret, callback, refresh_token)?;
        let url = ceremony.url().map(str::to_string);
        let work: CeremonyWork = Box::pin(crate::entitlements::oauth::finish(ceremony));
        Ok(((venue.wire().to_string(), work), url))
    }

    /// A process plugin's `[sign_in]`: its declared sign-in on the user's own
    /// app, the record it answers sealed by the commit.
    fn link_plugin(
        provider: taji_brokerage::ProviderId,
        client_id: String,
        client_secret: String,
    ) -> Result<(Ceremony, String), Code> {
        if vault::state() != VaultState::Unlocked {
            return Err(Code::Vault);
        }
        let decl = crate::plugin::sign_in(provider).ok_or(Code::Method)?;
        let declared = crate::entitlements::oauth::begin_declared(
            &decl,
            provider.wire(),
            client_id,
            client_secret,
        )?;
        let url = declared.url().to_string();
        let work = Box::pin(async move {
            match declared.finish().await {
                Ok(record) => CeremonyOutcome::PluginLinked {
                    provider,
                    record: std::sync::Arc::new(record),
                },
                Err(word) => CeremonyOutcome::Failed(word),
            }
        });
        Ok(((provider.wire().to_string(), work), url))
    }

    /// A public client's sign-in: the vault checked and the loopback bound
    /// here, on the main thread; the client registered for that loopback, the
    /// consent screen opened (its URL onto `link.linking.url`), the exchange
    /// and the venue's check go to the pool.
    fn link_start(
        &self,
        venue: Venue,
        auth: Option<std::sync::Arc<dyn taji_plugin::vendor::Auth>>,
    ) -> Result<Ceremony, Code> {
        use crate::entitlements::{linking::stage, oauth};
        let auth = auth.ok_or(Code::Method)?;
        let begun = oauth::begin_registered(&auth.sign_in().ok_or(Code::Method)?)?;
        let proxy = self.wake.clone();
        Ok((
            venue.wire().to_string(),
            Box::pin(async move {
                let client_id = match auth.client(begun.redirect_uri()).await {
                    Some(Ok(client_id)) => client_id,
                    Some(Err(word)) => return CeremonyOutcome::Failed(word.into()),
                    None => return CeremonyOutcome::Failed(Code::Method),
                };
                stage("client registered");
                let declared = begun.registered(client_id);
                let url = declared.url().to_string();
                crate::opener::open(&url);
                stage("browser opened");
                let _ = proxy.send_event(UserEvent::LinkUrl(url));
                let tokens = match declared.tokens().await {
                    Ok(tokens) => tokens,
                    Err(word) => return CeremonyOutcome::Failed(word),
                };
                let proving = crate::entitlements::ceremony::Proving::Tokens(tokens);
                let env = crate::entitlements::record_env(venue);
                crate::entitlements::ceremony::link(venue, env, auth, proving).await
            }),
        ))
    }

    /// Re-detect on a linked venue, by how it links: `auth.again` on the pair
    /// sealed under the first of its records that holds one, or on the tokens of its sealed sign-in.
    /// A Gateway or a login re-detects nothing: its credential is proved by the
    /// accounts read its arm performs at every boot.
    fn redetect(
        venue: Venue,
        auth: Option<std::sync::Arc<dyn taji_plugin::vendor::Auth>>,
    ) -> Result<Ceremony, Code> {
        use taji_plugin::vendor::LinkMethod;
        // The vault read is this thread's: the pool has no session password.
        let work: CeremonyWork = match taji_trading::venues::facts(venue).link.map(|l| l.method) {
            Some(LinkMethod::Key) => {
                let auth = auth.ok_or(Code::Method)?;
                let (env, creds) = crate::entitlements::ceremony::read_sealed_pair(venue)
                    .ok_or(Code::StorageFailed)?;
                let proving = crate::entitlements::ceremony::Proving::Pair(creds);
                Box::pin(crate::entitlements::ceremony::redetect(
                    venue, env, auth, proving,
                ))
            }
            Some(LinkMethod::Oauth) => {
                let auth = auth.ok_or(Code::Method)?;
                let tokens = crate::entitlements::ceremony::read_sealed_tokens(venue)
                    .ok_or(Code::StorageFailed)?;
                let proving = crate::entitlements::ceremony::Proving::Tokens(tokens);
                Box::pin(crate::entitlements::ceremony::redetect(
                    venue,
                    crate::entitlements::record_env(venue),
                    auth,
                    proving,
                ))
            }
            Some(LinkMethod::Gateway | LinkMethod::Login) | None => return Err(Code::Method),
        };
        Ok((venue.wire().to_string(), work))
    }

    /// The revoke of `venue`'s sealed sign-in at the vendor, for an unlink to
    /// run once the record is deleted: read now, while it is still sealed.
    /// `None` unless the venue signs in by OAuth and one is sealed.
    fn revoke(
        venue: Venue,
        auth: Option<std::sync::Arc<dyn taji_plugin::vendor::Auth>>,
    ) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        use taji_plugin::vendor::LinkMethod;
        let oauth = taji_trading::venues::facts(venue).link?.method == LinkMethod::Oauth;
        let tokens = crate::entitlements::ceremony::read_sealed_tokens(venue).filter(|_| oauth)?;
        Some(Box::pin(crate::entitlements::ceremony::revoke(
            venue, auth?, tokens,
        )))
    }

    /// A ceremony verb: take the lock, run the ceremony bounded, and answer the
    /// pending reply the connection thread blocks on until the commit sends
    /// the verdict. A refusal before the ceremony is the answer at once. A
    /// live `venue/{link,oauth,start}` on a vault with a device slot asks the
    /// device before the ceremony begins ([`Self::link_proven`]), so no port is
    /// bound and no certificate trusted ahead of the prompt, and every
    /// caller, the window, an approved agent and `taji link`, meets the same proof.
    fn link_ceremony(&mut self, verb: LinkVerb) -> crate::wire::Reply {
        // One sign-in can list live accounts beside paper ones under one
        // record, so any live record makes it live.
        let holds_live = |venue: Venue| {
            (taji_trading::venues::facts(venue).records)
                .iter()
                .any(|(env, _)| *env == taji_trading::Env::Live)
        };
        let live = match &verb {
            LinkVerb::Venue { venue, env, .. } if *env == taji_trading::Env::Live => Some((
                taji_trading::config::key_record(*env, *venue).unwrap_or(venue.wire()),
                "venue/link",
            )),
            LinkVerb::VenueOauth { venue, .. } if holds_live(*venue) => {
                Some((venue.wire(), "venue/oauth"))
            }
            LinkVerb::VenueStart { venue } if holds_live(*venue) => {
                Some((venue.wire(), "venue/start"))
            }
            _ => None,
        };
        // A closed vault is refused by the ceremony's start, before any prompt.
        if let Some((record, name)) = live
            && vault::state() == VaultState::Unlocked
            && vault::device_at(&vault::dir())
        {
            let derive = crate::entitlements::vault::Derive::ProveDevice;
            return match self.derive_off_loop(name, derive, crate::entitlements::vault::Derive::run)
            {
                Ok(pending) => {
                    self.proving = Some(Proving {
                        record: record.to_string(),
                        verb,
                    });
                    crate::wire::Reply::later(pending)
                }
                Err(refused) => refused,
            };
        }
        let (name, (record, work), url, bound) = match self.start_ceremony(verb) {
            Ok(started) => started,
            Err(code) => return crate::wire::Reply::refusal(code, code),
        };
        let pending = match self.linking.begin(name, &record, url.clone()) {
            Ok(pending) => pending,
            Err(_) => return self.linking.refusal().expect("the lock is held"),
        };
        self.run_ceremony(work, url, bound);
        crate::wire::Reply::later(pending)
    }

    /// `verb`'s ceremony begun: its verb name, record and work, the URL it
    /// opens and its bound. A sign-in's port is bound here.
    fn start_ceremony(
        &self,
        verb: LinkVerb,
    ) -> Result<(&'static str, Ceremony, Option<String>, Duration), Code> {
        use crate::entitlements::linking::{PROBE, SIGN_IN};
        match verb {
            LinkVerb::Venue { venue, env, typed } => {
                let auth = self.plugins.vendors().auth(venue.wire());
                Self::link_venue(venue, env, typed, auth)
                    .map(|work| ("venue/link", work, None, PROBE))
            }
            LinkVerb::VenueOauth {
                venue,
                key,
                secret,
                callback,
                refresh_token,
            } => {
                let auth = self.plugins.vendors().auth(venue.wire());
                Self::link_oauth(venue, key, secret, callback, refresh_token, auth)
                    .map(|(work, url)| ("venue/oauth", work, url, SIGN_IN))
            }
            LinkVerb::PluginOauth {
                provider,
                client_id,
                client_secret,
            } => Self::link_plugin(provider, client_id, client_secret)
                .map(|(work, url)| ("plugin/oauth", work, Some(url), SIGN_IN)),
            LinkVerb::VenueStart { venue } => {
                let auth = self.plugins.vendors().auth(venue.wire());
                self.link_start(venue, auth)
                    .map(|work| ("venue/start", work, None, SIGN_IN))
            }
            LinkVerb::VenueRedetect => {
                let vendors = self.plugins.vendors();
                self.linked_venue()
                    .ok_or(Code::StorageFailed)
                    .and_then(|venue| Self::redetect(venue, vendors.auth(venue.wire())))
                    .map(|work| ("venue/redetect", work, None, PROBE))
            }
            other => unreachable!("not a ceremony: {other:?}"),
        }
    }

    /// A live link's device proof landed: its ceremony begins on the caller
    /// the proof held, its bound counted from now. Refused, or the vault
    /// closed while the device asked, nothing is begun, dialed or sealed.
    fn link_proven(
        &mut self,
        held: crate::entitlements::linking::Deriving,
        proven: Result<(), Code>,
    ) {
        let Proving { record, verb } = self.proving.take().expect("a proof holds its link");
        let refused = match proven {
            Err(code) => Some(code),
            Ok(()) if vault::state() != VaultState::Unlocked => Some(Code::Vault),
            Ok(()) => None,
        };
        if let Some(code) = refused {
            log::info!("link {record}: the device refused ({})", code.as_str());
            held.answer(link_refusal(code));
            return;
        }
        log::info!("link {record}: the device proved");
        let (name, (record, work), url, bound) = match self.start_ceremony(verb) {
            Ok(started) => started,
            Err(code) => return held.answer(crate::wire::Reply::refusal(code, code)),
        };
        // No link begins while the proof holds the vault slot.
        self.linking
            .begin_answering(name, &record, url.clone(), held.into_answer())
            .expect("no link in flight");
        self.run_ceremony(work, url, bound);
    }

    /// The ceremony the link lock now holds, run bounded off the loop.
    fn run_ceremony(&mut self, work: CeremonyWork, url: Option<String>, bound: Duration) {
        if let Some(url) = url {
            crate::opener::open(&url);
            crate::entitlements::linking::stage("browser opened");
        }
        let proxy = self.wake.clone();
        self.link_slots
            .spawn(&self.tokio_handle, move |token| async move {
                let outcome = tokio::time::timeout(bound, work)
                    .await
                    .unwrap_or(CeremonyOutcome::Failed(Code::Timeout));
                let _ = proxy.send_event(UserEvent::LinkCeremonyResult { outcome, token });
            });
    }

    /// `link/venue/cancel`: the ceremony in flight ends `cancelled`, its
    /// blocked caller answered 409; 409 `idle` with none. A live link the
    /// device still proves takes the lock to end in it, and the proof that
    /// lands after holds no slot, so lands nothing.
    fn cancel_link(&mut self) -> Result<serde_json::Value, crate::wire::Reply> {
        if let Some(Proving { record, .. }) = self.proving.take() {
            crate::entitlements::device::dismiss();
            let held = self
                .vaulting
                .abandon()
                .expect("a proof holds the vault slot");
            self.linking
                .begin_answering(held.verb, &record, None, held.into_answer())
                .expect("no link in flight");
        }
        let record = self.linking.cancel()?;
        self.link_slots.abort();
        self.link_frame(&record, Some("cancelled"));
        Ok(crate::wire::to_wire(
            crate::entitlements::link::LinkCancelled { cancelled: record },
        ))
    }

    /// The named venue's credential leaves this device, `env`'s record alone
    /// or every env's, and its sign-in is revoked at the vendor, best effort. Synchronous (a local vault delete is a bounded blocking
    /// op, no network; every vault WRITE runs on the main thread). The vault records are deleted FIRST; the
    /// arms come down only on CONFIRMED deletion, and a refused delete answers
    /// `vault` with that record still sealed, the arms on any record deleted
    /// before it down.
    fn unlink_venue(&mut self, venue: Venue, env: Option<taji_trading::Env>) -> Result<(), Code> {
        let revoke = Self::revoke(venue, self.plugins.vendors().auth(venue.wire()));
        let outcome = disconnect_ceremony(venue, env);
        if let (DisconnectOutcome::Disconnected, Some(revoke)) = (&outcome, revoke) {
            self.tokio_handle.spawn(revoke);
        }
        let deleted: Vec<&str> = match &outcome {
            DisconnectOutcome::Unlinked => return Err(Code::Unlinked),
            DisconnectOutcome::Disconnected => env
                .as_ref()
                .map_or(
                    &[taji_trading::Env::Paper, taji_trading::Env::Live][..],
                    |env| std::slice::from_ref(env),
                )
                .iter()
                .filter_map(|env| taji_trading::config::key_record(*env, venue))
                .collect(),
            DisconnectOutcome::Failed(deleted) => deleted.clone(),
        };
        if !deleted.is_empty() {
            // The arms resting on the deleted records go too: the root
            // boots again over every other row's arm, these rows unbound,
            // and the panes ask the pipeline again on what is left.
            self.credential_changed(venue, &deleted);
            self.changed("link");
            self.resubscribe_chart_panes();
        }
        if matches!(outcome, DisconnectOutcome::Failed(_)) {
            log::warn!(
                "{} unlink: vault delete failed/denied — credential still at rest",
                venue.wire()
            );
            return Err(Code::Vault);
        }
        Ok(())
    }

    // ── The vault ceremony — the password every credential rests under ────

    /// The `link` node's verbs, whether the paste row or the wire asked. `Err`
    /// is the refusal in one word: the wire renders it 409 and the Sources row
    /// renders its own copy for it. A word is never a password, a key or a
    /// token.
    fn link_verb(&mut self, verb: LinkVerb) -> Result<serde_json::Value, Code> {
        use crate::entitlements::data_key;

        // Before the verb: a refusal may follow a write it already made.
        self.dirty_link();

        match verb {
            LinkVerb::Lock => {
                if vault::state() == VaultState::Unsealed {
                    return Err(Code::NotSealed);
                }
                vault::lock_session();
                self.changed("link");
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::VaultStanding {
                        state: VaultState::Locked,
                    },
                ))
            }
            LinkVerb::Forget => {
                vault::forget_everything().map_err(|_| Code::Vault)?;
                // `sources/grants.json` went with the markers; the hub's copy
                // goes too, else `link` reads a tier a relaunch would not.
                if let Some(hub) = self.trading.plane().held() {
                    hub.forget_every_grant();
                }
                self.changed("link");
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::VaultStanding {
                        state: VaultState::Unsealed,
                    },
                ))
            }
            LinkVerb::Ttl { hours } => {
                vault::set_ttl(hours).map_err(|_| Code::Vault)?;
                self.changed("link");
                Ok(crate::wire::to_wire(crate::entitlements::link::VaultTtl {
                    ttl_hours: hours,
                }))
            }
            // The sign-in in flight takes the pasted code; its own blocked
            // call answers the verdict.
            LinkVerb::VenueRedirect { url } => {
                crate::entitlements::oauth::paste(&url)?;
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::RedirectHanded { redirect: true },
                ))
            }
            LinkVerb::VenueUnlink { venue, env } => {
                self.unlink_venue(venue, env)?;
                self.changed("link");
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::VenueUnlinked { venue: () },
                ))
            }
            // The ceremonies and the derives answer a pending reply, and a
            // data key's refusal carries the vendor's words: `AppVerb::Link`
            // answers them all before this match.
            other @ (LinkVerb::Mint { .. }
            | LinkVerb::Unlock { .. }
            | LinkVerb::UnlockDevice
            | LinkVerb::EnrollDevice { .. }
            | LinkVerb::Rekey { .. }
            | LinkVerb::Prove { .. }
            | LinkVerb::Venue { .. }
            | LinkVerb::VenueOauth { .. }
            | LinkVerb::PluginOauth { .. }
            | LinkVerb::VenueStart { .. }
            | LinkVerb::VenueRedetect
            | LinkVerb::VenueCancel
            | LinkVerb::DataLink { .. }
            | LinkVerb::DataSignOut { .. }) => unreachable!("AppVerb::Link answers {other:?}"),
            LinkVerb::DataUnlink { provider } => {
                data_key::delete(provider).map_err(|_| Code::Vault)?;
                if let Some(hub) = self.trading.plane().held() {
                    hub.unlink_data(provider);
                }
                self.changed("link");
                self.resubscribe_chart_panes();
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::DataUnlinked { provider: () },
                ))
            }
            LinkVerb::DataReopen { provider } => {
                let hub = self.trading.plane().held();
                if !hub.is_some_and(|hub| hub.reopen(provider)) {
                    return Err(Code::NotReopenable);
                }
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::DataReopened {
                        reopened: provider.wire().to_string(),
                    },
                ))
            }
            LinkVerb::DataBudget { usd } => {
                crate::data::budget::set_device_at(&taji_persist::state_dir(), usd)
                    .map_err(|_| Code::DataBudget)?;
                self.changed("link");
                Ok(crate::wire::to_wire(crate::entitlements::link::BudgetSet {
                    data_budget: taji_brokerage::read::usd_string::text(usd),
                }))
            }
            // Consent to route unnamed to a live row: no arm is touched, the
            // row carries the open vault's MAC, and the next route reads it
            // off `link`.
            LinkVerb::AccountApprove { id, approved } => {
                let row = taji_trading::accounts::approve(
                    &taji_persist::state_dir(),
                    vault::session().as_deref(),
                    &id,
                    approved,
                )?;
                log::info!("account {} approved: {}", row.id, row.approved);
                self.changed("link");
                // The row as `link.accounts` reads it: the hash stays off the wire.
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::AccountChanged::of(&self.linked(), &row.id),
                ))
            }
            LinkVerb::AccountApprovals { id, on } => {
                // Off now, a restart before an unlock would forget an `approvals_on` no vault signed yet.
                if !on && self.trading.unsigned_approvals_on(&id) {
                    return Err(Code::Locked);
                }
                let row = taji_trading::accounts::set_approvals(
                    &taji_persist::state_dir(),
                    vault::session().as_deref(),
                    &id,
                    on,
                )?;
                log::info!("account {} approvals: {on}", row.id);
                self.trading.approvals_moved(&self.tokio_handle.clone());
                self.changed("link");
                Ok(crate::wire::to_wire(
                    crate::entitlements::link::AccountChanged::of(&self.linked(), &row.id),
                ))
            }
            // A name, not a binding: nothing routes by an alias, so no arm and
            // no vault is touched and the running root stays up.
            LinkVerb::AccountAlias { id, alias } => {
                let row = taji_trading::accounts::rename(&taji_persist::state_dir(), &id, &alias)?;
                log::info!("account {} is now {}", row.id, row.alias);
                self.changed("link");
                Ok(crate::wire::Changed::at("link").into())
            }
            // A preference, not a binding: the paper/live line is the live-intent rule's,
            // at the order.
            LinkVerb::Prefer { kind, class, value } => {
                let node = crate::entitlements::prefer::set_at(
                    &taji_persist::state_dir(),
                    &kind,
                    class,
                    &value,
                    &crate::entitlements::link::data_providers(),
                )?;
                self.changed("link");
                // A data pin moves what the charts read; an order route does not.
                if kind == "data" {
                    self.resubscribe_chart_panes();
                }
                Ok(crate::wire::to_wire(crate::entitlements::link::Preferred {
                    changed: crate::wire::Changed::at("link"),
                    prefer: node,
                }))
            }
        }
    }

    /// The venue the book's row is bound on, else the one `link` names —
    /// `None` when no venue is linked.
    fn linked_venue(&self) -> Option<Venue> {
        let book = self.trading.book.as_deref();
        match book.and_then(|book| self.trading.arm_of(book)) {
            Some(taji_trading::Arm::Venue { venue, .. }) => Some(venue),
            _ => crate::entitlements::linked_venue(),
        }
    }

    /// What the `link` node says right now, which is what a verb that changed
    /// it answers with — never a value composed here, so the answer and the
    /// node cannot disagree.
    fn linked(&self) -> serde_json::Value {
        let mut memo = self.link_memo.borrow_mut();
        let skeleton = memo.get_or_insert_with(|| {
            crate::entitlements::link::skeleton(self.plugins.vendors(), || {
                self.trading.strategies_listed()
            })
        });
        crate::entitlements::link::overlay(
            skeleton,
            &self.trading.bound(),
            self.trading.unbound(),
            &self.trading.states(),
            &self.trading.carried(),
            self.plugins.vendors(),
            // The hub's grants are the ones its probes seat; with no hub,
            // nothing seats any and the file is what the last one wrote.
            || {
                self.trading.plane().held().map_or_else(
                    || taji_trading::hub::grants::Grants::load(&taji_persist::state_dir()),
                    |hub| hub.grants(),
                )
            },
            || crate::wire::settings::data_off(&taji_persist::state_dir()),
            |p| {
                self.trading
                    .plane()
                    .held()
                    .is_some_and(|hub| hub.expired(p))
            },
            |p| {
                self.trading
                    .plane()
                    .held()
                    .is_some_and(|hub| hub.rotated(p))
            },
            |p, grants| {
                let hub = self.trading.plane().held();
                taji_trading::hub::link_tier(self.plugins.vendors(), hub.as_deref(), p, grants)
            },
            |p| {
                let hub = self.trading.plane().held();
                crate::entitlements::link::options_at(&taji_persist::state_dir(), p, hub.as_deref())
            },
        )
    }

    /// The data providers this device links, off `link`'s memo while it holds.
    fn data_linked(&self) -> Vec<taji_brokerage::ProviderId> {
        match &*self.link_memo.borrow() {
            Some(skeleton) => skeleton.data_linked().to_vec(),
            None => crate::entitlements::link::data_linked(),
        }
    }

    /// [`Self::linked`] with where its time went: the skeleton's families when
    /// this read filled it, the overlay's otherwise.
    fn linked_timed(&self) -> (serde_json::Value, crate::entitlements::link::LinkedTiming) {
        crate::entitlements::link::timed_linked(|| self.linked())
    }

    /// `link`'s disk half is stale: the next read fills it again, and the
    /// carried link with it, so no frame carries what the memo held.
    fn dirty_link(&self) {
        self.link_memo.take();
        if let Some(small) = &self.small {
            small.lock().expect("never poisoned").link = None;
        }
    }

    /// Whether a frame on `path` can move `link`'s skeleton: `link` itself,
    /// which every change of the strategies is framed as too.
    fn moves_link(path: &str) -> bool {
        path == "link"
    }

    /// Whether a frame on `path` moves `trading/book`: what moves `link`,
    /// whose rows (and their `allocated_usd`) it lists, or one of its own inputs.
    fn moves_book(path: &str) -> bool {
        Self::moves_link(path) || crate::wire::book::moves(path)
    }

    /// `venue`'s sealed `records` replaced or deleted: the rows a root, or a
    /// flight, bound on the old ones boot again on what the vault holds now,
    /// every other row carried.
    fn credential_changed(&mut self, venue: Venue, records: &[&str]) {
        self.dirty_link();
        let proxy = self.wake.clone();
        self.trading.reboot_on_credential_change(
            venue,
            records,
            &self.tokio_handle.clone(),
            move |event| {
                let _ = proxy.send_event(UserEvent::Trading(event));
            },
        );
    }

    /// `vault/{mint,unlock,unlock_device,enroll_device,rekey,prove}`: the Argon2id
    /// derive or the device's ask, and the write it guards, run on a blocking
    /// thread, the loop free meanwhile; the caller blocks on its connection
    /// until [`Self::vault_landed`] seats what the derive opened, before the
    /// boot that starts, as `Linking::finish` answers a link.
    fn vault_derive(&mut self, verb: LinkVerb) -> crate::wire::Reply {
        self.vault_derive_by(verb, crate::entitlements::vault::Derive::run)
    }

    /// `TAJI_DEV_UNLOCK`'s boot: a locked vault whose device secret is kept
    /// is unlocked as `vault/unlock_device` unlocks it, the boot it starts
    /// the unlock's own; no one waits on the answer.
    fn dev_unlock_at_boot(&mut self) {
        if self.dev_unlock
            && vault::state() == VaultState::Locked
            && vault::dev_unlock_kept(&vault::dir())
        {
            drop(self.vault_derive(LinkVerb::UnlockDevice));
        }
    }

    /// [`Self::vault_derive`] over `run`, the derive a blocking thread calls.
    fn vault_derive_by(
        &mut self,
        verb: LinkVerb,
        run: fn(crate::entitlements::vault::Derive, &std::path::Path) -> vault::Derived,
    ) -> crate::wire::Reply {
        use crate::entitlements::vault::Derive;
        use zeroize::Zeroizing;
        let (name, derive) = match verb {
            LinkVerb::Mint { password, device } => {
                if vault::state() != VaultState::Unsealed {
                    return link_refusal(Code::AlreadySealed);
                }
                let derive = Derive::Mint {
                    existing: vault::session(),
                    password: password.map(Zeroizing::new),
                    device,
                    dev: self.dev_unlock,
                };
                ("vault/mint", derive)
            }
            LinkVerb::Unlock { password } => (
                "vault/unlock",
                Derive::Unlock {
                    password: Zeroizing::new(password),
                },
            ),
            LinkVerb::UnlockDevice => (
                "vault/unlock_device",
                Derive::UnlockDevice {
                    dev: self.dev_unlock,
                },
            ),
            LinkVerb::EnrollDevice { password } => (
                "vault/enroll_device",
                Derive::EnrollDevice {
                    open: vault::session(),
                    password: password.map(Zeroizing::new),
                },
            ),
            LinkVerb::Rekey { current, password } => (
                "vault/rekey",
                Derive::Rekey {
                    open: vault::session(),
                    current: current.map(Zeroizing::new),
                    password: Zeroizing::new(password),
                },
            ),
            LinkVerb::Prove { password } => (
                "vault/prove",
                Derive::Prove {
                    open: vault::session(),
                    password: password.map(Zeroizing::new),
                },
            ),
            other => unreachable!("not a derive: {other:?}"),
        };
        self.derive_off_loop(name, derive, run)
            .map_or_else(|refused| refused, crate::wire::Reply::later)
    }

    /// `derive` run by `run` on a blocking thread holding the vault slot as
    /// `name`: the receiver its caller blocks on, 409 `vault_busy` while
    /// another holds it.
    fn derive_off_loop(
        &mut self,
        name: &'static str,
        derive: crate::entitlements::vault::Derive,
        run: fn(crate::entitlements::vault::Derive, &std::path::Path) -> vault::Derived,
    ) -> Result<std::sync::mpsc::Receiver<crate::wire::Reply>, crate::wire::Reply> {
        let dir = vault::dir();
        let (token, pending) = self.vaulting.begin(name, dir.clone())?;
        let proxy = self.wake.clone();
        self.tokio_handle.spawn_blocking(move || {
            let failed = derive.failed();
            // Unwound, the slot would hold until relaunch and the caller hang.
            let derived =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(derive, &dir)))
                    .unwrap_or(failed);
            let _ = proxy.send_event(UserEvent::VaultDerived { derived, token });
        });
        Ok(pending)
    }

    /// A derive's outcome, while its token holds the slot: what it opened
    /// seated (a mint's marker, then the session), everything a fresh unlock
    /// unblocks, the frame, then the blocked caller's answer — the verb's
    /// answer as it was when it ran here, then the locks that waited for it.
    /// An unlock a lock overtook stays locked: its vault is zeroized and
    /// dropped, its caller 409 `locked`, as an enrol's is.
    fn vault_landed(&mut self, derived: vault::Derived, token: u64) {
        use crate::entitlements::vault::Derived;
        let Some(mut held) = self.vaulting.settle(token) else {
            log::debug!("vault derive token={token} not in flight — dropped");
            return;
        };
        let derived = match derived {
            Derived::DeviceProven(proven) => return self.link_proven(held, proven),
            derived => derived,
        };
        let landed = Instant::now();
        self.dirty_link();
        let standing = || {
            crate::wire::to_wire(link::VaultStanding {
                state: vault::state(),
            })
        };
        // A proof changes nothing to frame.
        let proof = matches!(derived, Derived::Proven(_));
        let answered = match derived {
            // The mint holds the password too, so everything a fresh unlock
            // unblocks is unblocked here.
            Derived::Minted(minted) => minted
                .and_then(|(opened, password)| {
                    vault::seat_sealed(&held.dir, opened)?;
                    self.vault_opened(&held.dir);
                    Ok(crate::wire::to_wire(link::VaultMinted {
                        password: password.to_string(),
                    }))
                })
                .map_err(link_refusal),
            Derived::Unlocked(Ok(opened)) if held.locked => {
                opened.lock();
                Err(link_refusal(Code::Locked))
            }
            Derived::Unlocked(unlocked) => unlocked
                .map(|opened| {
                    vault::seat_unlocked(&held.dir, opened);
                    self.vault_opened(&held.dir);
                    crate::wire::to_wire(link::VaultStanding {
                        state: VaultState::Unlocked,
                    })
                })
                .map_err(|err| vault_refusal(err, Code::NotSealed)),
            Derived::Enrolled(_) | Derived::Proven(_) if held.locked => {
                Err(link_refusal(Code::Locked))
            }
            Derived::Enrolled(enrolled) => enrolled.map(|()| standing()).map_err(link_refusal),
            Derived::DeviceProven(_) => unreachable!("a link's proof lands on link_proven"),
            Derived::Rekeyed(done) | Derived::Proven(done) => done
                .map(|()| standing())
                .map_err(|err| vault_refusal(err, Code::Unsealed)),
        };
        if answered.is_ok() && !proof {
            self.changed("link");
        }
        let verb = held.verb;
        let locks = std::mem::take(&mut held.locks);
        held.answer(answered.map_or_else(
            |refused| refused,
            |body| crate::wire::Reply::json(200, &body),
        ));
        for lock in locks {
            let locked = self
                .link_verb(LinkVerb::Lock)
                .map_or_else(link_refusal, |body| crate::wire::Reply::json(200, &body));
            let _ = lock.try_send(locked);
        }
        log::info!(
            "{verb} answered {} ms after its derive landed",
            landed.elapsed().as_millis()
        );
    }

    /// The vault `dir` holds is open: [`Self::after_vault_opened`]. A kernel
    /// test's own vault boots over its own dir's rows, never the process's.
    fn vault_opened(&mut self, dir: &std::path::Path) {
        #[cfg(test)]
        if dir != taji_persist::state_dir() {
            self.dirty_link();
            let tokio = self.tokio_handle.clone();
            self.trading
                .vault_opened_at(taji_trading::accounts::read_all(dir), dir, &tokio);
            return;
        }
        #[cfg(not(test))]
        let _ = dir;
        self.after_vault_opened();
    }

    /// Everything a newly-open vault unblocks: the paper arm it was holding
    /// closed, the hub's data keys, the charts it was refusing to fill, and
    /// each Gateway sealed in it refused to every process plugin.
    fn after_vault_opened(&mut self) {
        self.dirty_link();
        // A typed Gateway name may wait on DNS, so it resolves off this thread.
        let sealed = vault::sealed_gateways(link::venues());
        (self.tokio_handle).spawn_blocking(move || crate::plugin::fence(&sealed));
        let proxy = self.wake.clone();
        self.trading
            .vault_opened(&self.tokio_handle.clone(), move |event| {
                let _ = proxy.send_event(UserEvent::Trading(event));
            });
        self.resubscribe_chart_panes();
    }

    /// The active desk's chart panes let go of their pipeline subscriptions.
    fn release_subscriptions(&mut self) {
        let Some(grid) = self.desks.active_mut().and_then(|d| d.layout.as_grid_mut()) else {
            return;
        };
        let panes: Vec<PaneId> = grid.panes_iter().map(|(id, _)| id).collect();
        for pane in panes {
            if let Some(chart) = grid.chart_pane_mut(pane) {
                chart.clear_pipeline_subscription();
            }
        }
    }

    /// Ask the pipeline again for every chart pane in the active desk.
    /// A venue or data key linked or unlinked, a provider's data switched,
    /// a class's data pinned or a vault opened mid-session changes what the
    /// pipeline can answer, and a pane that already loaded or refused has no
    /// other way to learn that — this is what makes a swap reach the chart
    /// without a relaunch.
    ///
    /// A fresh handle per pane drops the old one, whose late messages then
    /// route to no pane.
    fn resubscribe_chart_panes(&mut self) {
        self.resubscribe(None);
    }

    /// `pane` of `desk` loads again on its view's picks: on the active Desk
    /// now, on another when it is restored.
    fn reload_pane(&mut self, desk: DeskId, pane: PaneId) {
        if self.desks.active_id() != Some(desk) {
            return;
        }
        self.deep_history_exhausted.clear();
        self.deep_history_refused.clear();
        if let Some((desk, pane_id, ..)) = self.pending_wire_range.take() {
            let view = self.wire_view(desk, pane_id);
            self.failed(&view, "range_unavailable");
        }
        self.resubscribe(Some(pane));
    }

    /// [`Self::resubscribe_chart_panes`], or `only` that pane.
    fn resubscribe(&mut self, only: Option<PaneId>) {
        let panes: Vec<(PaneId, Subject, Timeframe, u32)> = self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .into_iter()
            .flat_map(PaneLayout::panes_iter)
            .filter(|(pane_id, _)| only.is_none_or(|only| only == *pane_id))
            .filter_map(|(pane_id, pane)| {
                let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                let binding = chart.binding();
                // A frozen window holds no subscription: its one load is the store's.
                binding.window.is_none().then(|| {
                    let warm = warm_sessions(chart);
                    (pane_id, binding.symbol.clone(), binding.timeframe, warm)
                })
            })
            .collect();
        // Each key loads afresh once; its other panes join that load.
        let mut reloaded = HashSet::new();
        for (pane_id, symbol, timeframe, warm) in panes {
            if let Some(desk) = self.desks.active_id() {
                self.stamp_session(desk, pane_id);
            }
            let key = self.pane_key(None, pane_id, &symbol, timeframe);
            let paint = self.shown_of(None, pane_id).paint(warm);
            let handle = if reloaded.insert(key.clone()) {
                self.pipeline.reload(key, paint)
            } else {
                self.pipeline.subscribe_from(key, None, paint)
            };
            if let Some(pane) = self
                .desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .and_then(|g| g.chart_pane_mut(pane_id))
            {
                pane.set_pipeline_subscription(Box::new(handle));
                pane.set_atomic_load_received(false);
                pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
            }
        }
    }

    // ── trading objects ───────────────────────────────────────────────────

    /// The chart pane a trading verb acts on — the one under `at` when there is
    /// one, else the focused pane — with its symbol and spot, which every
    /// caller needs anyway.
    fn trading_target(&self, at: Option<(f64, f64)>) -> Option<(PaneId, String, f64)> {
        let grid = self.desks.active().and_then(|desk| desk.layout.as_grid())?;
        let pane_id = at
            .and_then(|(x, y)| grid.pane_id_at_position(x as f32, y as f32))
            .or_else(|| grid.active_pane())?;
        let chart_pane = grid.chart_pane(pane_id)?;
        let spot = px::to_f64(chart_pane.engine_ref().last_bar()?.close);
        // Orders name the item's key.
        Some((pane_id, chart_pane.binding().symbol.key(), spot))
    }

    /// Refold `symbol` into its chart objects and mark every pane showing it
    /// dirty (the same sweep an annotation edit does — an inactive
    /// same-symbol pane gets no bump of its own).
    fn rebuild_trading_objects(&mut self, symbol: &str) {
        let Some(desk_id) = self.desks.active_id() else {
            return;
        };
        let spot = self.spot_of(symbol);
        self.trading.rebuild(symbol, desk_id, spot);
        // Every plan-leg (stop/target) and working-order price for this
        // symbol, so a pane's `auto_fit_price` keeps a far leg on screen
        // (`ChartEngine::set_price_pins`) instead of pinning it at the edge.
        let pins: Vec<f64> = self
            .trading
            .objects
            .get(symbol)
            .map(|state| {
                state
                    .objects
                    .values()
                    .filter_map(|obj| {
                        let any = obj.as_any();
                        any.downcast_ref::<crate::trading::objects::PlanLegLine>()
                            .map(|leg| leg.price)
                            .or_else(|| {
                                any.downcast_ref::<crate::trading::objects::OrderLine>()
                                    .map(|order| order.price)
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (_pid, pane) in self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .into_iter()
            .flat_map(PaneLayout::panes_iter)
        {
            if let Some(cp) = pane.as_any().downcast_ref::<taji_chart::ChartPane>()
                && cp.binding().symbol.key() == symbol
            {
                cp.mark_annotations_dirty();
                cp.set_price_pins(pins.clone());
            }
        }
    }

    // ── the exit plan ──────────────────────────────────────────────────────

    /// The last bar close on whichever pane shows `symbol`, in ANY Desk. Unlike
    /// [`Self::trading_target`] it does not need the pane focused: a plan is
    /// armed on one symbol and the trader is free to look at another. The app
    /// acquires no feed for this — a symbol no pane shows has no spot, and the
    /// plan simply waits.
    fn spot_of(&self, symbol: &str) -> Option<f64> {
        self.desks
            .all()
            .iter()
            .filter_map(|desk| desk.layout.as_grid())
            .flat_map(PaneLayout::panes_iter)
            .find_map(|(_pid, pane)| {
                let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                if chart.binding().symbol.key() != symbol {
                    return None;
                }
                chart
                    .engine_ref()
                    .last_bar()
                    .map(|bar| px::to_f64(bar.close))
            })
    }

    /// The dataset cache every registered name resolves against.
    fn dataset_cache(&self) -> std::path::PathBuf {
        taji_trading::hub::store::root()
    }

    /// One Desk pane's loaded bars, in the shape a bound series steps over.
    /// `None` is a pane this Desk has not got.
    fn pane_bars(&self, desk: DeskId, pane_id: u32) -> Option<Vec<taji_chart_objects::Bar>> {
        let pane = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)?
            .layout
            .as_grid()?
            .chart_pane(pane_id)?;
        Some(
            pane.engine_ref()
                .bars()
                .iter()
                .map(|b| taji_chart_objects::Bar {
                    time: b.time,
                    open: px::to_f64(b.open),
                    high: px::to_f64(b.high),
                    low: px::to_f64(b.low),
                    close: px::to_f64(b.close),
                    volume: px::to_f64(b.volume),
                })
                .collect(),
        )
    }

    /// Takes bound series `id` off the Desk and frames it: `desk/<id>/series`
    /// `remove`, and a chart remove naming one ([`crate::series::named_by`]).
    /// The `seq` its last frame carries.
    fn remove_series(&mut self, desk: DeskId, id: taji_chart_objects::ObjectId) -> Option<u64> {
        let bound = self.series.get_mut(&desk)?;
        let row = self.desks.get_mut(desk)?;
        let pane_id = crate::series::remove(bound, &mut row.series, id)?;
        Some(self.frame_series(desk, pane_id))
    }

    /// What a bound series moving changes: the Desk's list, and the pane's own
    /// indicator nodes, which are where the values read. The `seq` its last
    /// frame carries.
    fn frame_series(&self, desk: DeskId, pane_id: u32) -> u64 {
        let seq = self.changed(&format!("desk/{desk}/series"));
        let Some(row) = self.desks.all().iter().find(|row| row.id == desk) else {
            return seq;
        };
        self.changed(&crate::tree::Tree::chart_path_in(
            row,
            pane_id,
            "indicators",
        ))
    }

    /// `item`'s hold on the hub's quote upstream in `session`, opened when
    /// absent and re-asked once a refusal or a lapse is [`WATCH_REASK`] old.
    /// The open is synchronous and spawns; nothing here awaits.
    fn feed_for(
        &mut self,
        item: &Subject,
        session: taji_brokerage::EquitySession,
    ) -> &mut WatchFeed {
        let plane = self.trading.plane();
        let feed = self
            .watch_feeds
            .entry((item.clone(), session))
            .or_insert_with(|| WatchFeed {
                held: Err(String::new()),
                spot: None,
                spot_at: i64::MIN,
                asked: None,
                daily: crate::watchlist::Daily::default(),
                windows: HashMap::new(),
            });
        if feed.held.is_err() && reask_due(feed.asked) {
            feed.held = taji_trading::hub::HistoryPlane::stream(
                plane.as_ref(),
                &crate::watches::ask(item, session),
                &taji_trading::hub::quote_policy(),
            )
            .map_err(|refused| crate::wire::data::stream_refusal_words(&refused));
            feed.asked = Some(Instant::now());
        }
        feed
    }

    /// `watch` checked on `desk` as `watches/add` and `watches/edit` hold it
    /// ([`crate::watches::checked`]).
    fn checked_watch(
        &self,
        desk: DeskId,
        watch: &mut taji_pane_layout::Watch,
        named: bool,
        now: i64,
    ) -> Result<(), crate::wire::Reply> {
        let row = (self.desks.all().iter())
            .find(|row| row.id == desk)
            .ok_or_else(|| no_desk(desk))?;
        let dir = self.native.desk_dir(desk);
        let ground = crate::watches::Ground {
            host: &self.indicator_host,
            desk,
            chart: self.chart_interval(desk),
            session: &|trigger| self.chart_session(desk, trigger),
            time_based: self.chart_time_based(desk),
            annotations: &row.annotations,
            table: &|table| self.studies.reach().table(desk, dir.as_deref()?, table),
            now,
        };
        crate::watches::checked(watch, named, &ground).map_err(bad_ask)
    }

    /// A level watch's spot, source and refusal off its symbol's feed, opened
    /// if none is.
    fn feed_watch(&mut self, watch: &mut taji_pane_layout::Watch) {
        let Some((symbol, session)) = crate::watches::feed_of(&watch.trigger) else {
            return;
        };
        let feed = self.feed_for(&symbol, session);
        // A watch's spot is alert arithmetic, f64.
        watch.spot = feed.spot.map(px::to_f64);
        (watch.source, watch.refused) = match &feed.held {
            Ok(ticks) => (Some(ticks.provider().wire().to_string()), None),
            Err(why) => (None, Some(why.clone())),
        };
    }

    /// The poll cadence, on the app thread: every unfired watch
    /// against the newest quote its symbol's feed drained, and every listed
    /// symbol's last and previous close. A symbol no provider streams reads
    /// `refused` on its rows and never fires.
    fn poll_watches(&mut self) {
        let ids: Vec<DeskId> = self.desks.all().iter().map(|desk| desk.id).collect();
        for id in ids {
            if let Some(desk) = self.desks.get_mut(id)
                && crate::watches::drop_orphans(
                    &mut desk.watches,
                    &desk.annotations,
                    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                        .timestamp(),
                )
            {
                self.changed(&format!("desk/{id}/watches"));
            }
        }
        let listed: std::collections::HashSet<Subject> = self
            .desks
            .all()
            .iter()
            .flat_map(|desk| desk.watchlist.iter())
            .filter_map(|row| match row {
                taji_pane_layout::Listed::Item(item) => Some(item.clone()),
                taji_pane_layout::Listed::Section(_) => None,
            })
            .collect();
        let wanted: std::collections::HashSet<FeedKey> = self
            .desks
            .all()
            .iter()
            .flat_map(|desk| desk.watches.iter())
            .filter(|watch| watch.state == taji_pane_layout::State::Active)
            .filter_map(|watch| crate::watches::feed_of(&watch.trigger))
            .chain(listed.iter().map(|item| (item.clone(), LISTED)))
            .collect();
        let mut intervals: HashMap<FeedKey, std::collections::HashSet<crate::watches::Span>> =
            HashMap::new();
        for desk in self.desks.all() {
            for watch in &desk.watches {
                if let Some((_, span)) = crate::watches::window_of(watch)
                    && let Some(key) = crate::watches::feed_of(&watch.trigger)
                    && watch.state == taji_pane_layout::State::Active
                {
                    intervals.entry(key).or_default().insert(span);
                }
            }
        }
        // Dropping a `Feed` detaches its upstream.
        self.watch_feeds.retain(|key, _| wanted.contains(key));
        let cells_moved = self.cells.land(self.studies.reach());
        let cells = (self.desks.all().iter())
            .flat_map(taji_pane_layout::Desk::columns)
            .filter(|named| named.listed)
            .flat_map(|named| match named.column {
                taji_pane_layout::ColumnRef::Product(product) => (named.symbols.into_iter())
                    .map(|symbol| (product.clone(), symbol.clone()))
                    .collect(),
                taji_pane_layout::ColumnRef::Tool(_) => Vec::new(),
            });
        self.cells.ask(
            cells.collect::<Vec<_>>(),
            self.studies.reach(),
            || read_products(self.trading.plane(), taji_brokerage::read::Lane::Bulk),
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
            Instant::now(),
        );
        // An instant rings and an expiry lapses with no feed to drain.
        let timed = self.desks.all().iter().any(|desk| {
            desk.watches.iter().any(|watch| {
                matches!(
                    watch.state,
                    taji_pane_layout::State::Active | taji_pane_layout::State::Paused
                ) && (watch.alert.expires_utc.is_some()
                    || matches!(watch.trigger, taji_pane_layout::Trigger::Instant { .. }))
            })
        });
        if wanted.is_empty() && !timed {
            return;
        }
        let plane = self.trading.plane();
        let now_at = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now());
        // A symbol's spot, source and refusal.
        type Read = (Option<f64>, Option<String>, Option<String>);
        // Per (symbol, span): its answer or why it waits.
        type BySpan<T> =
            HashMap<(Subject, crate::watches::Span), Result<T, crate::watches::Unready>>;
        let mut reads: HashMap<FeedKey, Read> = HashMap::new();
        let mut moved_symbols = cells_moved;
        let mut closes: BySpan<Vec<f64>> = HashMap::new();
        let mut spaces: BySpan<(Vec<i64>, f64)> = HashMap::new();
        let mut passing = std::collections::BTreeMap::new();
        self.dailies.land(&mut self.watch_feeds);
        for key in wanted {
            let before = self.watch_feeds.get(&key).map(WatchFeed::quote);
            let (symbol, session) = key.clone();
            let feed = self.feed_for(&symbol, session);
            let asked = intervals.remove(&key).unwrap_or_default();
            feed.windows.retain(|span, _| asked.contains(span));
            for span in asked {
                let window = feed
                    .windows
                    .entry(span.clone())
                    .or_insert_with(|| crate::watches::Window::of(&span));
                let at = now_at.timestamp();
                let interval = span.interval.clone();
                if window.due(&symbol, &interval, at) {
                    let from = window.next_from(&symbol, &interval, at);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (plane, symbol, span) = (plane.clone(), symbol.clone(), span.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::watches::read_bars(
                            &symbol,
                            &span,
                            from,
                            &taji_persist::state_dir(),
                            plane.as_ref(),
                            at,
                        ));
                    });
                    window.reading(rx, at);
                }
                let key = (symbol.clone(), span);
                spaces.insert(key.clone(), window.space(&symbol, &interval, at));
                closes.insert(key, window.state(&symbol, &interval, at));
            }
            feed.drain();
            let (source, refused) = match &feed.held {
                Ok(ticks) => (Some(ticks.provider().wire().to_string()), None),
                Err(why) => (None, Some(why.clone())),
            };
            if session == LISTED && listed.contains(&symbol) {
                passing.insert(symbol.clone(), source.clone());
            }
            if session == LISTED && before.as_ref() != Some(&feed.quote()) {
                moved_symbols.insert(symbol);
            }
            reads.insert(key, (feed.spot.map(px::to_f64), source, refused));
        }
        self.dailies.ask(passing, &plane);
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let zone = crate::watches::zone(tz_name(&self.display_tz));
        let ids: Vec<DeskId> = self.desks.all().iter().map(|desk| desk.id).collect();
        let mut frames: Vec<String> = Vec::new();
        for id in ids {
            let time_based = self.chart_time_based(id);
            let dir = self.native.desk_dir(id);
            let Some(desk) = self.desks.get_mut(id) else {
                continue;
            };
            let mut moved = false;
            let mut notes: Vec<taji_pane_layout::Note> = Vec::new();
            for watch in &mut desk.watches {
                if crate::watches::expire(watch, now) {
                    notes.push(taji_pane_layout::Note {
                        at_utc: now,
                        author: format!("watch:{}", watch.id),
                        text: crate::watches::expired_text(watch),
                    });
                    frames.push(format!("desk/{id}/watches/{}", watch.id));
                    moved = true;
                }
                if watch.state != taji_pane_layout::State::Active {
                    continue;
                }
                let feed = match crate::watches::feed_of(&watch.trigger) {
                    Some(feed) => feed,
                    None => {
                        if let Some(text) = crate::watches::ring(watch, now, &zone) {
                            notes.push(taji_pane_layout::Note {
                                at_utc: now,
                                author: format!("watch:{}", watch.id),
                                text,
                            });
                            frames.push(format!("desk/{id}/watches/{}", watch.id));
                        }
                        continue;
                    }
                };
                let Some((spot, source, refused)) = reads.get(&feed) else {
                    continue;
                };
                if let Some(tool) = crate::watches::tool_of(&watch.trigger) {
                    let table = (dir.as_deref())
                        .and_then(|dir| self.studies.reach().table(id, dir, &tool.table));
                    // A table that no longer reads is said, and never fires.
                    let refused = match (refused.clone(), table.is_none()) {
                        (refused, false) => refused,
                        (None, true) => Some(format!("no stored table {}", tool.table)),
                        (Some(quotes), true) => {
                            Some(format!("{quotes}; no stored table {}", tool.table))
                        }
                    };
                    let judged = watch.tool;
                    let fired =
                        crate::watches::tool_trip(watch, table.as_deref(), *spot, now, &zone);
                    moved |=
                        watch.tool != judged || watch.source != *source || watch.refused != refused;
                    watch.spot = *spot;
                    watch.source.clone_from(source);
                    watch.refused = refused;
                    if fired.is_some() {
                        notes.push(taji_pane_layout::Note {
                            at_utc: now,
                            author: format!("watch:{}", watch.id),
                            text: crate::watches::fire_text(
                                watch,
                                *spot,
                                &self.indicator_host,
                                id,
                                dir.as_deref(),
                                &|product| self.plugins.written(product),
                            ),
                        });
                        frames.push(format!("desk/{id}/watches/{}", watch.id));
                    }
                    continue;
                }
                let key =
                    crate::watches::window_of(watch).map(|(symbol, span)| (symbol.clone(), span));
                let state = key
                    .as_ref()
                    .and_then(|key| closes.get(key))
                    .map(|state| state.as_ref().map(Vec::as_slice));
                let (level_before, of_before) = (watch.level, watch.of_value);
                let drawn = crate::watches::relevel(
                    watch,
                    &desk.annotations,
                    key.as_ref()
                        .and_then(|key| spaces.get(key))
                        .map(|space| space.as_ref().map(|(opens, at)| (opens.as_slice(), *at))),
                    time_based,
                    now,
                );
                let plots = crate::watches::slots(&self.indicators, watch);
                let (plotted, plot_closes) =
                    crate::watches::replot(watch, plots, *spot, &self.indicator_host, id);
                // A move's or a drawing's bars refused join the quotes'
                // refusal, both said; a short or lagging window waits.
                let (mut refused, mut waiting) = (refused.clone(), None);
                match state
                    .and_then(|state| crate::watches::unjudged(watch, state))
                    .or(drawn)
                    .or(plotted)
                {
                    Some(crate::watches::Unready::Refused(why)) => {
                        refused = Some(match refused {
                            Some(quotes) => format!("{quotes}; {why}"),
                            None => why,
                        });
                    }
                    Some(crate::watches::Unready::Waiting(why)) => waiting = Some(why),
                    None => {}
                }
                let bars = if crate::watches::plots(watch) {
                    plot_closes.as_slice()
                } else {
                    state.and_then(Result::ok).unwrap_or_default()
                };
                moved |= watch.source != *source
                    || watch.refused != refused
                    || watch.waiting != waiting
                    || watch.level != level_before
                    || watch.of_value != of_before;
                watch.spot = *spot;
                watch.source.clone_from(source);
                watch.refused = refused;
                watch.waiting = waiting;
                let Some(spot) = *spot else {
                    continue;
                };
                if crate::watches::trip(watch, spot, bars, now, &zone).is_none() {
                    continue;
                }
                notes.push(taji_pane_layout::Note {
                    at_utc: now,
                    author: format!("watch:{}", watch.id),
                    text: crate::watches::fire_text(
                        watch,
                        Some(spot),
                        &self.indicator_host,
                        id,
                        dir.as_deref(),
                        &|product| self.plugins.written(product),
                    ),
                });
                frames.push(format!("desk/{id}/watches/{}", watch.id));
            }
            if !notes.is_empty() {
                desk.notes.extend(notes);
                crate::desks_dir::cap_notes(&mut desk.notes);
                frames.push(format!("desk/{id}/notes"));
                moved = true;
            }
            if moved {
                frames.push(format!("desk/{id}/watches"));
            }
            if desk
                .watchlist
                .iter()
                .any(|row| matches!(row, taji_pane_layout::Listed::Item(item) if moved_symbols.contains(item)))
            {
                frames.push(format!("desk/{id}/watchlist"));
            }
        }
        for path in frames {
            self.changed(&path);
        }
    }

    /// Every Desk's continuous chart panes read what they trade as, one read
    /// at a time each, under the provider drawing the pane's bars: on first
    /// showing, once that provider changes or the held answer passes its
    /// `fresh_until`, and after a refusal every [`WATCH_REASK`]; before any
    /// bars, under the pane's pin. A landing frames the pane's view; a pane
    /// no provider serves bars of is bound to the contract it trades as, again
    /// at each new one; a pane no longer showing its roll is dropped, its read
    /// with it.
    fn poll_trades_as(&mut self) {
        let shown: HashMap<u32, (Subject, Option<taji_brokerage::ProviderId>)> = self
            .desks
            .all()
            .iter()
            .flat_map(|desk| {
                let panes = desk.layout.as_grid().into_iter();
                panes
                    .flat_map(PaneLayout::panes_iter)
                    .map(move |(pane_id, pane)| (desk, pane_id, pane))
            })
            .filter_map(|(desk, pane_id, pane)| {
                let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                let symbol = &chart.binding().symbol;
                let pin = desk.pane_views.get(&pane_id).and_then(|view| view.provider);
                matches!(symbol, Subject::Continuous { .. })
                    .then(|| (pane_id, (symbol.clone(), pin)))
            })
            .collect();
        self.trades_as
            .retain(|pane_id, read| shown.get(pane_id).map(|(item, _)| item) == Some(&read.item));
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let plane = self.trading.plane();
        let (mut moved, mut rebound) = (HashSet::new(), Vec::new());
        for (pane_id, (item, pin)) in shown {
            let read = self
                .trades_as
                .entry(pane_id)
                .or_insert_with(|| TradesAsRead::new(item));
            if let Some(contract) = read.rebinds() {
                read.charted = Some(contract.clone());
                rebound.push(pane_id);
                moved.insert(pane_id);
            }
            if let Some(rx) = &read.read {
                match rx.try_recv() {
                    Ok(landed) => {
                        read.held = Some(landed);
                        read.read = None;
                        moved.insert(pane_id);
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => read.read = None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                }
            }
            let due = match &read.held {
                Some(Ok(held)) => {
                    now >= held.fresh_until
                        || read.provider.is_some_and(|p| Some(p) != held.provider)
                }
                Some(Err(_)) | None => reask_due(read.asked),
            };
            if due {
                let (tx, rx) = std::sync::mpsc::channel();
                let (plane, item) = (plane.clone(), read.item.clone());
                let provider = read.provider.or(pin);
                std::thread::spawn(move || {
                    // The pin is the provider drawing the pane's bars.
                    let policy = taji_brokerage::Policy {
                        provider,
                        ..Default::default()
                    };
                    let read = taji_trading::hub::trades_as(plane.as_ref(), &item, &policy, now);
                    let landed = crate::block_on(read)
                        .map_err(|e| taji_trading::hub::reason(&e).to_string());
                    let _ = tx.send(landed);
                });
                read.read = Some(rx);
                read.asked = Some(Instant::now());
            }
        }
        for pane_id in rebound {
            self.resubscribe(Some(pane_id));
        }
        if moved.is_empty() {
            return;
        }
        let mut frames = Vec::new();
        for desk in self.desks.all() {
            for (pane_id, _) in desk
                .layout
                .as_grid()
                .into_iter()
                .flat_map(PaneLayout::panes_iter)
                .filter(|(pane_id, _)| moved.contains(pane_id))
            {
                frames.push(crate::tree::Tree::chart_path_in(desk, pane_id, "view"));
            }
        }
        for path in frames {
            self.changed(&path);
        }
    }

    /// A registered name gains a version when the agent registers it again,
    /// without telling the kernel — so the bound rows are compared here, where a 500 ms listing of the sidecars costs
    /// nothing and only Desks that hold rows are looked at.
    fn rebind_stale_series(&mut self) {
        if self.series.values().all(Vec::is_empty) {
            return;
        }
        let cache = self.dataset_cache();
        let mut stale: Vec<(DeskId, usize, taji_pane_layout::SeriesRecord)> = Vec::new();
        for (id, rows) in &self.series {
            for (at, (record, held)) in rows.iter().enumerate() {
                if crate::series::stale(&cache, &record.dataset, held) {
                    stale.push((*id, at, record.clone()));
                }
            }
        }
        let mut frames: Vec<String> = Vec::new();
        for (id, at, record) in stale {
            let Ok(bound) = crate::series::bind(&cache, &record.dataset, Some(&record.column))
            else {
                continue;
            };
            if let Some(rows) = self.series.get_mut(&id) {
                rows[at].1 = bound;
            }
            frames.push(format!("desk/{id}/series"));
        }
        for path in frames {
            self.changed(&path);
        }
    }

    // ── The ticket ───────────────────────────────────────────────────
    //
    // Every string on the ticket is authored in `crate::trading::ticket`; this
    // block only decides WHEN to re-ask the gate.

    /// `account`'s staged draft resets its ticket and re-asks the gate. Called
    /// only where the DRAFT changed, or a boot seated the one it kept.
    fn sync_ticket(&mut self, account: &str) {
        let Some((draft, _)) = self.trading.draft_of(account) else {
            return;
        };
        self.tickets
            .entry(account.to_string())
            .or_default()
            .reset(draft.rev);
        self.evaluate_ticket(account);
    }

    /// Re-quote each open ticket whose quotes ticked, off the ticks.
    fn requote_drafts(&mut self) {
        let plane = self.trading.plane();
        let requoted = crate::trading::ticket::requote(
            self.trading.models(),
            &mut self.draft_quotes,
            &mut self.tickets,
            plane.as_ref(),
            &self.tokio_handle,
            Instant::now(),
        );
        for account in requoted.faces {
            self.changed(&format!("trading/{account}/ticket"));
        }
        for account in requoted.reask {
            self.evaluate_ticket(&account);
        }
    }

    /// Ask the gate about `account`'s draft as it stands, on that row's own
    /// model. Debounced to one evaluation in flight per row; the answer arrives as
    /// [`UserEvent::TicketVerdict`].
    fn evaluate_ticket(&mut self, account: &str) {
        let Some(bridge) = self.trading.bridge.as_ref() else {
            return;
        };
        let Some(model) = bridge.model_of(account) else {
            return;
        };
        if model.draft().is_none() {
            return;
        }
        let Some(token) = self
            .tickets
            .entry(account.to_string())
            .or_default()
            .touched()
        else {
            return;
        };
        // The gate judges the draft the model holds, composed as the click arms it.
        let proxy = self.wake.clone();
        let account = account.to_string();
        bridge.evaluate_on(
            model,
            &self.tokio_handle,
            token,
            move |token, verdict, preview, asset| {
                let _ = proxy.send_event(UserEvent::TicketVerdict {
                    account: account.clone(),
                    token,
                    verdict,
                    preview: preview.map(Box::new),
                    asset,
                });
            },
        );
    }

    /// `account`'s whole face, or `Null` when nothing is staged there. `route`
    /// is what `trading/orders/<class>/route` answers for this draft named to
    /// this row, over the facts its last render read.
    fn ticket_payload_of(&self, account: &str) -> serde_json::Value {
        let Some((draft, size)) = self.trading.draft_of(account) else {
            return serde_json::Value::Null;
        };
        let order = draft.order(account);
        let node = crate::tree::TradingNode::live(
            self.trading.models().to_vec(),
            std::collections::BTreeMap::new(),
        );
        let holders = node.holders(&draft.symbol.key());
        let mut ask = taji_trading::route::RouteIntent::of(
            &order.kind,
            &holders,
            draft.live,
            Some(account.to_string()),
        );
        ask.pairs = draft.pairs.len();
        let ticket = self.tickets.get(account);
        let held = self.draft_quotes.get(account);
        let route = crate::wire::route_answer(
            &self.linked(),
            &holders,
            &ask,
            &|account| Some(node.read(&format!("trading/{account}/account"))?["money"].clone()),
            &ticket.map(|t| t.asset.clone()).unwrap_or_default(),
            &|account| crate::wire::sample_of(&node, account, ask.class),
        );
        let model = self
            .trading
            .models()
            .iter()
            .find(|m| m.account() == account);
        let drops = model.and_then(|m| {
            let symbol = &draft.symbol.key();
            let held = !m.symbol(symbol).position_qty.is_zero();
            crate::trading::ticket::drops(&draft, &m.protection(symbol), account, held)
        });
        crate::trading::ticket::payload(
            &order,
            &draft,
            size,
            ticket.and_then(|t| t.verdict.as_ref()),
            route,
            drops,
            &model.map(|m| m.funds(&draft.symbol)).unwrap_or_default(),
            taji_types::clock::now(),
            ticket.and_then(|t| t.preview.as_ref()),
            model.and_then(|m| m.broken(&draft.symbol.key())).as_ref(),
            held.and_then(|held| held.quote(&draft)),
            held.map_or_else(
                || {
                    draft.track.map(|anchor| crate::trading::ticket::TrackFace {
                        anchor,
                        held: Some(crate::trading::ticket::NO_QUOTE.to_string()),
                    })
                },
                |held| held.track(&draft),
            ),
            held.map_or_else(
                || crate::trading::ticket::ladder(&draft),
                |held| held.ticks(&draft),
            ),
        )
        .map(|ticket| {
            let proposed = self.agents.proposed(account);
            ticket.with_proposal(proposed.origin, proposed.instruments)
        })
        .map_or(serde_json::Value::Null, crate::wire::to_wire)
    }

    /// Every bound row's face that has one, by handle; through a flight, a
    /// kept row's as its model last composed it while its book (its model
    /// until the flight renders it, then the rendered one) holds that draft.
    fn ticket_payloads(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut faces = std::collections::BTreeMap::new();
        let mut memo = self.ticket_memo.borrow_mut();
        for model in self.trading.models() {
            let account = model.account().to_string();
            let face = self.ticket_payload_of(&account);
            if face.is_null() {
                memo.remove(&account);
                continue;
            }
            let draft = model
                .read(&format!("trading/{account}/draft"))
                .unwrap_or_default();
            memo.insert(account.clone(), (draft, face.clone()));
            faces.insert(account, face);
        }
        let keeping = self.trading.keeping().iter().map(|model| {
            let account = model.account().to_string();
            let draft = model.read(&format!("trading/{account}/draft"));
            (account, draft.unwrap_or_default())
        });
        let preserved = self.trading.preserved();
        let rendered = preserved
            .iter()
            .map(|(account, book)| (account.clone(), book["draft"].clone()));
        for (account, book) in keeping.chain(rendered) {
            if let Some((draft, face)) = memo.get(&account)
                && !faces.contains_key(&account)
                && book == *draft
            {
                faces.insert(account, face.clone());
            }
        }
        faces
    }

    /// Mark the model at the last close each unfrozen pane of the active Desk
    /// shows: the reference an order on that symbol is composed against.
    fn mark_panes(&self) {
        let Some(layout) = self.desks.active().and_then(|desk| desk.layout.as_grid()) else {
            return;
        };
        for (symbol, close, at) in pane_marks(layout, taji_types::clock::now()) {
            self.trading.mark(&symbol, close, at);
        }
    }

    /// The `undo` verb: one step on the active Desk's last-interacted pane
    /// ([`crate::undo_arbitration::step`]), then what the step moved is redrawn:
    /// the view node on a pane-stack step, the history floor on an indicator's,
    /// and every pane showing the symbol.
    fn handle_undo_redo(&mut self, redo: bool) -> Option<taji_chart_objects::UndoAct> {
        let desk_id = self.desks.active_id()?;
        let desk = self.desks.active_mut()?;
        let Some((target, act)) = crate::undo_arbitration::step(
            desk,
            &mut self.pane_edits,
            Some(&self.indicator_host),
            redo,
        ) else {
            log::info!(
                "undo: nothing to {} — no-op",
                if redo { "redo" } else { "undo" }
            );
            return None;
        };
        match target.scope {
            crate::undo_arbitration::UndoScope::Panes => {
                let node = self.wire_view(desk_id, target.pane);
                self.changed(&node);
            }
            // A step on a chart's bindings moves the origin the layout read names.
            crate::undo_arbitration::UndoScope::PaneObjects => {
                self.changed(&format!("desk/{desk_id}/layout"));
            }
            crate::undo_arbitration::UndoScope::Annotations => {}
        }
        // The active pane bumps itself in prebuild; other panes on the symbol need the bump.
        for (_pid, pane) in self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .into_iter()
            .flat_map(PaneLayout::panes_iter)
        {
            if let Some(cp) = pane.as_any().downcast_ref::<taji_chart::ChartPane>()
                && cp.binding().symbol == target.symbol
            {
                cp.mark_annotations_dirty();
            }
        }
        act
    }

    /// The wire's `delete`: the Desk leaves
    /// the stack, its directory goes, and what only it held is released. The last
    /// Desk goes too, leaving none.
    fn delete_desk(&mut self, id: DeskId) -> Result<(), taji_pane_layout::DesksError> {
        let panes = self
            .desks
            .all()
            .iter()
            .find(|desk| desk.id == id)
            .and_then(|desk| desk.layout.as_grid())
            .map(|grid| grid.panes_iter().map(|(id, _)| id).collect::<Vec<_>>())
            .unwrap_or_default();
        let answers = (self.desks.all().iter())
            .find(|desk| desk.id == id)
            .map(|desk| desk.answers.clone())
            .unwrap_or_default();
        self.desks.remove(id)?;
        self.answers_ended(answers);
        self.desk_moved(&taji_plugin::DeskMove::Deleted(id.to_string()));
        for pane in panes {
            self.panned.remove(&pane);
        }
        self.remove_desk_dir(id);
        self.pane_edits.retain(|(desk, _), _| *desk != id);
        self.agent_props.retain(|(desk, _), _| *desk != id);
        self.undo_framed.get_mut().remove(&id.to_string());
        self.series.remove(&id);
        self.bar_handles.get_mut().forget(id);
        crate::customs::forget(&self.indicator_host.customs, id);
        if let Some(settings) = self.settings {
            settings.sweep_desk(id, &self.changes);
        }
        Ok(())
    }

    /// Close ONE pane in the ACTIVE desk by id: `chart.remove_pane` and the
    /// wire's `close_pane`. Cleans the pane's provenance entry. Returns
    /// `false` (warn-logged) when the pane is not in the active desk.
    fn close_pane_by_id(&mut self, pane_id: PaneId) -> bool {
        let Some(desk) = self.desks.active_mut() else {
            return false;
        };
        let desk_id = desk.id;
        if let Err(e) = desk.close_pane(pane_id) {
            log::warn!("close_pane_by_id: pane {pane_id} not closed: {e}");
            return false;
        }
        desk.agent_pane_provenance.remove(&pane_id);
        desk.pane_views.remove(&pane_id);
        self.panned.remove(&pane_id);
        self.pane_edits.remove(&(desk_id, pane_id));
        self.agent_props.remove(&(desk_id, pane_id));
        if let Some(settings) = self.settings {
            settings.sweep_panes(desk_id, &[pane_id], &self.changes);
        }
        true
    }

    /// An intraday stock's or future's chart takes its own session once
    /// ([`born_session`]) and holds it from then: another chart's pick moves
    /// neither its view nor its key. A chart made new subscribed on that
    /// session already ([`subscribe_born`]).
    fn stamp_session(&mut self, desk: DeskId, pane: PaneId) {
        let settings = self.settings;
        let Some(row) = self.desks.get_mut(desk) else {
            return;
        };
        let Some(session) = row
            .layout
            .as_grid()
            .and_then(|g| g.chart_pane(pane))
            .and_then(|chart| born_session(chart.binding(), settings))
        else {
            return;
        };
        let view = row.pane_views.entry(pane).or_default();
        view.session.get_or_insert(session);
    }

    /// The subscription `pane` of `desk` holds for `symbol` at `tf`: a
    /// continuous no provider serves, its charted contract's
    /// ([`Self::poll_trades_as`]).
    fn pane_key(
        &self,
        desk: Option<DeskId>,
        pane: PaneId,
        symbol: &Subject,
        tf: Timeframe,
    ) -> data::SubscriptionKey {
        let charted = (self.trades_as.get(&pane))
            .filter(|read| read.item == *symbol)
            .and_then(|read| read.charted.clone())
            .map(Subject::Instrument);
        pane_key_in(
            &self.desks,
            desk,
            pane,
            charted.as_ref().unwrap_or(symbol),
            tf,
        )
    }

    /// The first paint of `pane` on `desk` (`None` the active one), over its
    /// [`warm_sessions`]: 0 with no such pane.
    fn pane_paint(&self, desk: Option<DeskId>, pane: PaneId) -> data::Paint {
        let row = match desk {
            Some(id) => self.desks.all().iter().find(|row| row.id == id),
            None => self.desks.active(),
        };
        let warm = (row.and_then(|row| row.layout.as_grid()))
            .and_then(|grid| grid.chart_pane(pane))
            .map_or(0, warm_sessions);
        self.shown_of(desk, pane).paint(warm)
    }

    /// What the window says `pane` on `desk` (`None` the active one) shows.
    fn shown_of(&self, desk: Option<DeskId>, pane: PaneId) -> Shown {
        let row = match desk {
            Some(id) => self.desks.all().iter().find(|row| row.id == id),
            None => self.desks.active(),
        };
        Shown {
            visible: (row.and_then(|row| row.pane_views.get(&pane))).map_or(0, |view| view.bars),
            pan: self.panned.contains(&pane),
        }
    }

    /// Read the chart pane's current binding (intent).
    /// Returns `None` only pre-`start()` when no pane has been inserted;
    /// every reader site below runs from `start()` onwards, so callers
    /// typically `.expect("invariant: active desk has a chart_pane_id after start")`.
    fn binding(&self) -> Option<&taji_chart::ChartBinding> {
        self.desks
            .active()
            .and_then(|desk| desk.layout.as_grid())?
            .chart_pane(self.desks.primary_chart_pane_id()?)
            .map(|p| p.binding())
    }

    /// Build a `make_pane` closure for a runtime [`Desks::add_pane`].
    ///
    /// Resolves a binding via [`Desk::resolve_extra_pane_binding`] (3-tier
    /// fallback: active ChartPane → first ChartPane in active Desk → SPY 5m
    /// default), mints a fresh pipeline `SubscriptionHandle` BEFORE
    /// constructing the closure (disjoint-field NLL: `&self.pipeline` releases
    /// before the orchestrator's `&mut self.desks` borrow), and returns
    /// a `FnOnce` ready to seat in [`taji_chart::ChartPane`].
    ///
    /// The new pane starts at [`taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad`];
    /// its subscription's `AtomicLoad` delivers bars and flips bootstrap to
    /// `Ready` via the AtomicLoad arm at `turn`. The placeholder ChartEngine
    /// dimensions get overwritten by the first `PaneEvent::Resize` the
    /// orchestrator's `recompute_and_dispatch_resizes` fires post-add.
    ///
    /// `None` with no active desk; otherwise always `Some(_)` (Tier 3 SPY
    /// default guarantees a binding even for a desk with no chart pane).
    fn make_grid_extra_pane_closure(&self) -> Option<impl FnOnce(PaneId) -> Box<dyn Pane> + use<>> {
        let binding = self.desks.active()?.resolve_extra_pane_binding();
        let new_handle = subscribe_born(&self.pipeline, self.settings, &binding);

        Some(move |id: PaneId| -> Box<dyn Pane> {
            let engine = ChartEngine::new(800.0, 600.0);
            let mut pane = ChartPane::new(id, engine, binding.clone());
            // ChartPane::new leaves `observed: None` (see pane_impl.rs); the
            // post-construction set_binding populates it.
            pane.set_binding(binding);
            pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
            pane.set_atomic_load_received(false);
            pane.set_pipeline_subscription(Box::new(new_handle));
            Box::new(pane)
        })
    }

    /// Unified switch entry point — shared by `switch_symbol` and
    /// `switch_timeframe`. Every switch is a cold load through the hub store.
    ///
    /// Owns the mutation of the chart pane's
    /// `binding` (via `set_binding` below), the sole source of
    /// truth for current (symbol, timeframe). `App.symbol`/`App.timeframe`
    /// fields are gone; readers go through `pane.binding()`.
    ///
    /// `target: PaneId` is the resolved pane to write
    /// the new binding to (the popover-commit
    /// fallback). Callers compute it via `self.popover_target_pane()` and
    /// short-circuit on `None`. Single-pane invariant: `target` always
    /// equals `self.desks.primary_chart_pane_id().expect()`; with several panes it can
    /// be any visible chart pane based on focus + last-active-center.
    fn apply_switch(&mut self, target: PaneId, symbol: Subject, tf: Timeframe) {
        // The binding before the switch, which the reach below compares
        // against; `set_binding` writes the new one.
        let (prior_sym, prior_tf) = {
            let b = self
                .desks
                .active()
                .and_then(|desk| desk.layout.as_grid())
                .and_then(|g| g.chart_pane(target))
                .expect("invariant: target PaneId resolved by popover_target_pane")
                .binding();
            (b.symbol.clone(), b.timeframe)
        };

        // `set_binding` writes the binding, mirrors it to observed
        // (immediate set), and triggers the bootstrap regression
        // (`Ready → AwaitingFirstAtomicLoad`) iff the new (symbol, tf) key
        // differs from the prior observed key — the skeleton re-shows while
        // the new subscription's first AtomicLoad is in flight, preventing
        // stale ticker data from reading under the new label.
        // `set_binding` is the sole writer of current (symbol, tf);
        // readers route through `pane.binding()`.
        if let Some(pane) = self
            .desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|g| g.chart_pane_mut(target))
        {
            pane.set_binding(taji_chart::ChartBinding::new(symbol.clone(), tf));
        }

        // Reset per-subscription state regardless of cache outcome.
        // The pending_bars buffer is per-pane on `ChartPane`;
        // clearing the target pane's buffer (not all panes') keeps
        // sibling panes' in-flight buffers intact.
        if let Some(pane) = self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|g| g.chart_pane(target))
        {
            pane.clear_pending_bars();
        }
        self.deep_history_exhausted.clear();
        self.deep_history_refused.clear();
        // The pane a wire range was loading for is bound to something else now.
        if let Some((desk, pane_id, ..)) = self.pending_wire_range.take() {
            let view = self.wire_view(desk, pane_id);
            self.failed(&view, "range_unavailable");
        }

        // Full cold load — skeleton + new subscribe.
        //
        // A timeframe switch within a tier (intraday, or daily and above) loads
        // from as far back as the pane was scrolled; across tiers it carries
        // nothing, so a daily reach never holds an intraday first paint.
        let reach = (symbol == prior_sym && data::carries_reach(prior_tf, tf))
            .then(|| {
                self.desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .and_then(|g| g.chart_pane(target))
                    .and_then(|p| p.engine_ref().bars().first().map(|b| b.time))
            })
            .flatten();
        // Clear chart bars immediately so the skeleton doesn't show
        // the previous TF/symbol candles behind its blank axes.
        if let Some(mut engine) = chart_engine_mut(
            self.desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut()),
            Some(target),
            taji_chart::DirtyReasons::DATA,
        ) {
            engine.set_data(Vec::new());
        }
        // Cold load — the pane stays
        // `AwaitingFirstAtomicLoad` until the first AtomicLoad lands.
        // Per-pane atomic_load_received resets alongside
        // the bootstrap regression — the pair captures "pane is
        // freshly subscribed, no data yet" for both the visible
        // skeleton and the BarUpdate buffer-vs-append guard.
        if let Some(pane) = self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|g| g.chart_pane(target))
        {
            pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
            pane.set_atomic_load_received(false);
        }

        // Capture the reveal-gating session at subscribe time; the
        // AtomicLoad handler reveals against it. US-equities only today
        // → exchange_tz is hard-coded NY; a multi-exchange future will
        // take it per symbol here.
        let now_utc_secs = taji_types::clock::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let exchange_tz = default_tz();
        self.reveal_context = Some(taji_types::classify_session(now_utc_secs, &exchange_tz));

        // A chart on another class holds that class's session, not its old one.
        if let Some(desk) = self.desks.active_id() {
            if prior_sym.class() != symbol.class()
                && let Some(view) = self
                    .desks
                    .get_mut(desk)
                    .and_then(|row| row.pane_views.get_mut(&target))
            {
                view.session = None;
            }
            self.stamp_session(desk, target);
        }
        let key = self.pane_key(None, target, &symbol, tf);
        let paint = self.pane_paint(None, target);
        let new_handle = self.pipeline.subscribe_from(key, reach, paint);
        // Handle ownership lives on the pane; its
        // `request_id` routes the pipeline's messages to it.
        if let Some(p) = self
            .desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|g| g.chart_pane_mut(target))
        {
            p.set_pipeline_subscription(Box::new(new_handle));
        } else {
            drop(new_handle);
        }
        // `time_to_drawable` stops in `reveal_chart`.
        self.time_to_drawable_pending = Some(telemetry::ManualSpanTimer::start());
        log::info!(
            target: "crate::switch",
            "switch {}/{} — full load (session={:?})",
            symbol, tf,
            self.reveal_context,
        );
    }

    /// Apply a validated [`PanePlan`]. An
    /// `Ok` answer means STRUCTURE applied, not data ready — new
    /// panes fill behind skeletons through the same cold-load/frozen paths
    /// every pane uses. Returns the pane ids the answer's
    /// `result.pane_ids` carries (`set_layout` = the layout's panes in slot
    /// order; `add_pane` = the new pane; `popup` = the pane it answers; the
    /// rest empty).
    ///
    /// Frozen-window extent validation happens HERE, before any state
    /// change (the plan validated structure only): every windowed slot
    /// resolves its effective `(symbol, timeframe)` against the
    /// pre-apply grid, probes the extent, and a refusal rejects the WHOLE
    /// command — never a half-applied layout with a broken exhibit.
    ///
    /// A pane it mints is the agent's, which its `remove_pane` may take, when
    /// `turn_id` names the agent's turn, the user's when `None`. An answer it
    /// opens names `chat`, the agent thread that asked.
    ///
    /// [`PanePlan`]: crate::agent_dispatch::PanePlan
    fn dispatch_agent_pane(
        &mut self,
        desk_id: taji_types::DeskId,
        turn_id: Option<taji_types::TurnId>,
        chat: Option<String>,
        plan: crate::agent_dispatch::PanePlan,
    ) -> Result<Vec<PaneId>, crate::agent_dispatch::PaneRejection> {
        use crate::agent_dispatch::{PanePlan, PaneRejection};
        match plan {
            PanePlan::SetLayout {
                preset,
                slots,
                active_slot,
            } => {
                // ── Resolve every slot's EFFECTIVE binding against the
                //    pre-apply grid (slots < current count = existing panes;
                //    beyond = freshly-minted GROW panes inheriting the
                //    active binding) and validate windows FIRST. ──────────
                let pre_ids = self
                    .desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .map_or_else(Vec::new, PaneLayout::pane_ids);
                // An `Empty` session's "session default"
                // for an unnamed slot is PINNED to the cold-boot
                // fallback, NOT `resolve_extra_pane_binding`'s Tier-3
                // SPY-5m extra-pane default (that fallback is legitimate
                // for growing an ALREADY-populated desk, but wrong for a
                // desk's very first — birth — pane).
                let inherit = match self.desks.active() {
                    Some(desk) if !desk.layout.is_empty() => desk.resolve_extra_pane_binding(),
                    _ => {
                        let (symbol, timeframe) = default_symbol_timeframe_from_env();
                        taji_chart::ChartBinding::new(symbol, timeframe)
                    }
                };
                #[allow(clippy::type_complexity)] // one-shot resolve buffer
                let mut resolved: Vec<(
                    u32,
                    Subject,
                    Timeframe,
                    Option<taji_types::HistoricalWindow>,
                    Option<String>,
                )> = Vec::with_capacity(slots.len());
                for spec in &slots {
                    let current = pre_ids
                        .get(spec.slot as usize)
                        .and_then(|&id| {
                            self.desks
                                .active()
                                .and_then(|desk| desk.layout.as_grid())?
                                .chart_pane(id)
                        })
                        .map(|cp| {
                            let b = cp.binding();
                            (b.symbol.clone(), b.timeframe)
                        });
                    let (cur_sym, cur_tf) =
                        current.unwrap_or((inherit.symbol.clone(), inherit.timeframe));
                    let symbol = spec.symbol.clone().unwrap_or(cur_sym);
                    let timeframe = spec.timeframe.unwrap_or(cur_tf);
                    if let Some(window) = spec.window {
                        self.validate_agent_window(
                            taji_chart_objects::agent_command::TOOL_SET_LAYOUT,
                            &symbol,
                            timeframe,
                            window,
                        )?;
                    }
                    resolved.push((
                        spec.slot,
                        symbol,
                        timeframe,
                        spec.window,
                        spec.window_label.clone(),
                    ));
                }

                // A slot too small for its kind, or a held pane squeezed under
                // its own, refuses the whole command before anything changes.
                let kinds: Vec<_> = slots
                    .iter()
                    .filter_map(|spec| Some((spec.slot as usize, spec.kind.clone()?)))
                    .collect();
                let blank = PaneLayout::create();
                self.desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .unwrap_or(&blank)
                    .preset_has_room(taji_pane_layout::Preset::from(preset), &kinds)
                    .map_err(|e| {
                        crate::agent_dispatch::pane_layout_rejection(
                            taji_chart_objects::agent_command::TOOL_SET_LAYOUT,
                            &e,
                        )
                    })?;

                // ── Birth branch: an `Empty` desk has no
                //    active pane for `set_preset` below to grow
                //    from — install a birth-specific first pane bound
                //    directly to slot 0's RESOLVED binding (from `resolved`
                //    when the agent named slot 0; the session default
                //    above otherwise), landing strictly AFTER `pre_ids` so
                //    the existing post-apply provenance loop stamps it
                //    exactly like every GROW pane — no explicit stamp, no
                //    double-write. Fresh subscription + `should_reveal:
                //    false` (`AwaitingFirstAtomicLoad`, skeleton-wait —
                //    every runtime pane creation's posture); this is
                //    deliberately NOT an instant reveal (that would violate
                //    the no-stale-reveal invariant on an unnamed-slot birth).
                //    Binding slot 0 here — its FINAL
                //    resolved symbol/timeframe — means the per-slot rebind
                //    loop below finds no mismatch for slot 0 and never
                //    double-subscribes it; panes 1..N−1 still take the
                //    ordinary GROW inherit-then-rebind path (out of scope).
                if self
                    .desks
                    .active()
                    .is_some_and(|desk| desk.layout.is_empty())
                {
                    let birth_binding = resolved
                        .iter()
                        .find(|(slot, ..)| *slot == 0)
                        .map(|(_, symbol, timeframe, ..)| {
                            taji_chart::ChartBinding::new(symbol.clone(), *timeframe)
                        })
                        .unwrap_or_else(|| inherit.clone());
                    let birth_id = self.desks.mint_pane_id();
                    let birth_engine = ChartEngine::new(800.0, 600.0);
                    let birth_handle =
                        subscribe_born(&self.pipeline, self.settings, &birth_binding);
                    self.desks.birth_from_empty(birth_id, move |id| {
                        let mut pane = ChartPane::new(id, birth_engine, birth_binding.clone());
                        pane.set_binding(birth_binding);
                        pane.set_bootstrap_state(
                            taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad,
                        );
                        pane.set_atomic_load_received(false);
                        pane.set_pipeline_subscription(Box::new(birth_handle));
                        Box::new(pane)
                    });
                }

                // ── Apply the preset (GROW pre-mints via Desks). ───
                let pipeline = &self.pipeline;
                let settings = self.settings;
                let make_binding = inherit.clone();
                let make_pane = |id: PaneId| -> Box<dyn Pane> {
                    let engine = ChartEngine::new(800.0, 600.0);
                    let mut pane = ChartPane::new(id, engine, make_binding.clone());
                    pane.set_binding(make_binding.clone());
                    pane.set_bootstrap_state(
                        taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad,
                    );
                    pane.set_atomic_load_received(false);
                    let handle = subscribe_born(pipeline, settings, &make_binding);
                    pane.set_pipeline_subscription(Box::new(handle));
                    Box::new(pane)
                };
                if let Err(e) = self
                    .desks
                    .set_preset(taji_pane_layout::Preset::from(preset), make_pane)
                {
                    return Err(crate::agent_dispatch::pane_layout_rejection(
                        taji_chart_objects::agent_command::TOOL_SET_LAYOUT,
                        &e,
                    ));
                }
                let post_ids = self
                    .desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .map_or_else(Vec::new, PaneLayout::pane_ids);
                let dropped: Vec<PaneId> = pre_ids
                    .iter()
                    .copied()
                    .filter(|id| !post_ids.contains(id))
                    .collect();
                for &pane in &dropped {
                    self.agent_props.remove(&(desk_id, pane));
                    if let Some(desk) = self.desks.active_mut() {
                        desk.pane_views.remove(&pane);
                    }
                }
                if !dropped.is_empty()
                    && let Some(settings) = self.settings
                {
                    settings.sweep_panes(desk_id, &dropped, &self.changes);
                }
                if let Some(turn_id) = turn_id
                    && let Some(desk) = self.desks.active_mut()
                {
                    for &id in &post_ids {
                        if !pre_ids.contains(&id) {
                            desk.agent_pane_provenance.insert(id, turn_id);
                        }
                    }
                }
                for &id in post_ids.iter().filter(|id| !pre_ids.contains(id)) {
                    self.stamp_session(desk_id, id);
                }
                for spec in &slots {
                    if let (Some(kind), Some(&target)) =
                        (spec.kind.clone(), post_ids.get(spec.slot as usize))
                    {
                        self.rekind(desk_id, target, kind, spec.symbol.clone(), spec.timeframe)
                            .map_err(|e| {
                                crate::agent_dispatch::pane_layout_rejection(
                                    taji_chart_objects::agent_command::TOOL_SET_LAYOUT,
                                    &e,
                                )
                            })?;
                    }
                }
                // ── Per-slot rebinds (live switch / frozen window). ───────
                for (slot, symbol, timeframe, window, window_label) in resolved {
                    let Some(&target) = post_ids.get(slot as usize) else {
                        // Layer B bounded slots by the preset's count; the
                        // applied grid matches it. Defensive skip.
                        continue;
                    };
                    let is_chart = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .is_some_and(|g| g.chart_pane(target).is_some());
                    if !is_chart {
                        continue;
                    }
                    match window {
                        Some(window) => {
                            self.apply_frozen_window(
                                target,
                                symbol,
                                timeframe,
                                window,
                                window_label,
                            );
                        }
                        None => {
                            let differs = self
                                .desks
                                .active()
                                .and_then(|desk| desk.layout.as_grid())
                                .and_then(|g| g.chart_pane(target))
                                .is_some_and(|cp| {
                                    let b = cp.binding();
                                    b.symbol != symbol
                                        || b.timeframe != timeframe
                                        || b.window.is_some()
                                });
                            if differs {
                                self.apply_switch(target, symbol, timeframe);
                            }
                        }
                    }
                }
                // ── Focus side-effect through the ONE agent-focus seam.
                if let Some(active) = active_slot
                    && let Some(&target) = post_ids.get(active as usize)
                {
                    let _ = self.agent_focus_pane(desk_id, target);
                }
                Ok(post_ids)
            }
            PanePlan::AddPane {
                anchor_pane_id,
                position,
                kind,
                symbol,
                timeframe,
                window,
                window_label,
                props,
            } => {
                let chart = kind == taji_pane_layout::PaneKindRecord::Chart;
                if let (Some(window), Some(symbol), Some(timeframe)) = (window, &symbol, timeframe)
                {
                    self.validate_agent_window(
                        taji_chart_objects::agent_command::TOOL_ADD_PANE,
                        symbol,
                        timeframe,
                        window,
                    )?;
                }
                let position = pane_position(position);
                let held = kind.clone();
                let closure: Box<dyn FnOnce(PaneId) -> Box<dyn Pane>> = if chart {
                    match self.make_grid_extra_pane_closure() {
                        Some(closure) => Box::new(closure),
                        None => {
                            return Err(crate::agent_dispatch::pane_layout_rejection(
                                taji_chart_objects::agent_command::TOOL_ADD_PANE,
                                &taji_pane_layout::PaneLayoutError::NoActivePane,
                            ));
                        }
                    }
                } else {
                    Box::new(move |id| Box::new(taji_pane_layout::KindPane { id, kind, props }))
                };
                let new_id = self
                    .desks
                    .add_pane(&held, anchor_pane_id, position, closure)
                    .map_err(|e| {
                        crate::agent_dispatch::pane_layout_rejection(
                            taji_chart_objects::agent_command::TOOL_ADD_PANE,
                            &e,
                        )
                    })?;
                if let Some(turn_id) = turn_id
                    && let Some(desk) = self.desks.active_mut()
                {
                    desk.agent_pane_provenance.insert(new_id, turn_id);
                }
                // The closure inherited the focused chart's binding: what
                // the plan names replaces it, rebinding only on a real difference.
                let inherited = self
                    .desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .and_then(|g| g.chart_pane(new_id))
                    .map(|cp| cp.binding().clone());
                let Some(inherited) = inherited else {
                    let _ = self.agent_focus_pane(desk_id, new_id);
                    return Ok(vec![new_id]);
                };
                let symbol = symbol.unwrap_or_else(|| inherited.symbol.clone());
                let timeframe = timeframe.unwrap_or(inherited.timeframe);
                match window {
                    Some(window) => {
                        self.apply_frozen_window(new_id, symbol, timeframe, window, window_label);
                    }
                    None if inherited.symbol != symbol || inherited.timeframe != timeframe => {
                        self.apply_switch(new_id, symbol, timeframe);
                    }
                    None => {}
                }
                self.stamp_session(desk_id, new_id);
                self.bind_default_indicator(desk_id, new_id);
                // The add verbs natively focus the new pane — route that
                // focus intent through the ONE agent-focus seam.
                let _ = self.agent_focus_pane(desk_id, new_id);
                Ok(vec![new_id])
            }
            PanePlan::AddAnswer { kind, props, lease } => {
                self.leased(desk_id, lease.as_ref())?;
                let now = now_utc_secs();
                // A draft revised is seated in the answer already showing it.
                if props.is_null()
                    && lease.is_none()
                    && self.drafted(&kind).is_some()
                    && let Some(desk) = self.desks.get_mut(desk_id)
                    && let Some(id) =
                        (desk.answers.iter().find(|a| a.kind == kind)).map(|a| a.pane_id)
                {
                    desk.answer_focus(id, now);
                    return Ok(vec![id]);
                }
                let (id, ended) = self
                    .desks
                    .answer_add(desk_id, kind, props, chat, lease, now)
                    .map_err(|e| {
                        crate::agent_dispatch::pane_layout_rejection(
                            taji_chart_objects::agent_command::TOOL_ADD_PANE,
                            &e,
                        )
                    })?;
                self.answers_ended(ended);
                Ok(vec![id])
            }
            PanePlan::FocusAnswer { pane_id } => {
                if let Some(desk) = self.desks.get_mut(desk_id) {
                    desk.answer_focus(pane_id, now_utc_secs());
                }
                Ok(Vec::new())
            }
            PanePlan::RemovePane { pane_id } => {
                if !self.close_pane_by_id(pane_id) {
                    return Err(PaneRejection::Schema(
                        taji_chart_objects::IngestRejection::single(
                            taji_chart_objects::agent_command::TOOL_REMOVE_PANE,
                            taji_chart_objects::SchemaViolation::new(
                                taji_chart_objects::ViolationCode::UnknownPane,
                                "/pane_id",
                                format!("pane {pane_id} could not be removed"),
                            ),
                        ),
                    ));
                }
                Ok(Vec::new())
            }
            PanePlan::SetKind {
                pane_id,
                kind,
                symbol,
                timeframe,
            } => {
                self.rekind(desk_id, pane_id, kind, symbol, timeframe)
                    .map_err(|e| {
                        crate::agent_dispatch::pane_layout_rejection(
                            taji_chart_objects::agent_command::TOOL_SET_KIND,
                            &e,
                        )
                    })?;
                Ok(Vec::new())
            }
            PanePlan::MovePane {
                pane_id,
                anchor_pane_id,
                position,
                layout,
            } => {
                let tool = taji_chart_objects::agent_command::TOOL_MOVE_PANE;
                let position = pane_position(position);
                match layout {
                    Some(to) => self.move_to_layout(desk_id, pane_id, to, anchor_pane_id, position),
                    None => self.desks.move_pane(pane_id, anchor_pane_id, position),
                }
                .map_err(|e| crate::agent_dispatch::pane_layout_rejection(tool, &e))?;
                Ok(Vec::new())
            }
            PanePlan::Resize { split, at } => {
                let tool = taji_chart_objects::agent_command::TOOL_RESIZE;
                let grid = self
                    .desks
                    .get_mut(desk_id)
                    .and_then(|desk| desk.layout.as_grid_mut())
                    .ok_or_else(|| {
                        crate::agent_dispatch::pane_layout_rejection(
                            tool,
                            &taji_pane_layout::PaneLayoutError::NoActivePane,
                        )
                    })?;
                grid.resize(split, at)
                    .map_err(|e| crate::agent_dispatch::pane_layout_rejection(tool, &e))?;
                Ok(Vec::new())
            }
            PanePlan::Popup {
                kind,
                symbol,
                timeframe,
                rect,
            } => {
                let answered = self.popup(desk_id, turn_id, kind, symbol, timeframe)?;
                if let Some(rect) = rect
                    && let Some(desk) = self.desks.get_mut(desk_id)
                {
                    desk.popup_rect = Some(rect);
                }
                Ok(answered)
            }
            PanePlan::FocusPane { pane_id } => {
                if self.agent_focus_pane(desk_id, pane_id) {
                    Ok(Vec::new())
                } else {
                    Err(PaneRejection::Schema(
                        taji_chart_objects::IngestRejection::single(
                            taji_chart_objects::agent_command::TOOL_FOCUS_PANE,
                            taji_chart_objects::SchemaViolation::new(
                                taji_chart_objects::ViolationCode::UnknownPane,
                                "/pane_id",
                                format!("pane {pane_id} could not be focused"),
                            ),
                        ),
                    ))
                }
            }
        }
    }

    /// Each of `lease`'s layers a layer of the catalog taking its params
    /// (`Layer::words`), else `add_pane`'s 400.
    fn leased(
        &self,
        desk: DeskId,
        lease: Option<&taji_pane_layout::Lease>,
    ) -> Result<(), crate::agent_dispatch::PaneRejection> {
        use taji_chart_objects::{IngestRejection, SchemaViolation, ViolationCode};
        let tool = taji_chart_objects::agent_command::TOOL_ADD_PANE;
        for (k, layer) in lease.iter().flat_map(|l| l.layers.iter().enumerate()) {
            let refused = |code, at: &str, why: String| {
                IngestRejection::single(
                    tool,
                    SchemaViolation::new(code, format!("/lease/layers/{k}/{at}"), why),
                )
            };
            match self.indicator_host.resolve(Some(desk), &layer.definition) {
                Ok(taji_indicators_host::Found::Layer(found)) => {
                    found
                        .words(&layer.params)
                        .map_err(|why| refused(ViolationCode::InvalidParams, "params", why))?;
                }
                _ => {
                    return Err(refused(
                        ViolationCode::UnknownIndicator,
                        "definition",
                        format!("{} is no layer of an enabled plugin", layer.definition),
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    /// `popup {kind}` on the active Desk: the pane it answers, a new popup
    /// built as `add_pane` builds a pane (a chart on `symbol`/`timeframe`,
    /// else the focused chart's), the agent's when `turn_id` names its turn.
    fn popup(
        &mut self,
        desk_id: DeskId,
        turn_id: Option<taji_types::TurnId>,
        kind: taji_pane_layout::PaneKindRecord,
        symbol: Option<Subject>,
        timeframe: Option<Timeframe>,
    ) -> Result<Vec<PaneId>, crate::agent_dispatch::PaneRejection> {
        let refused = |e| {
            crate::agent_dispatch::pane_layout_rejection(
                taji_chart_objects::agent_command::TOOL_POPUP,
                &e,
            )
        };
        let inherit = self
            .desks
            .active()
            .map(taji_pane_layout::Desk::resolve_extra_pane_binding)
            .ok_or(taji_pane_layout::PaneLayoutError::NoActivePane)
            .map_err(refused)?;
        let binding = taji_chart::ChartBinding::new(
            symbol.unwrap_or(inherit.symbol),
            timeframe.unwrap_or(inherit.timeframe),
        );
        let (pipeline, settings) = (&self.pipeline, self.settings);
        let mut built = false;
        let id = self
            .desks
            .popup(&kind, |id| -> Box<dyn Pane> {
                built = true;
                if kind != taji_pane_layout::PaneKindRecord::Chart {
                    return Box::new(taji_pane_layout::KindPane {
                        id,
                        kind: kind.clone(),
                        props: serde_json::Value::Null,
                    });
                }
                let handle = subscribe_born(pipeline, settings, &binding);
                let mut pane = ChartPane::new(id, ChartEngine::new(800.0, 600.0), binding.clone());
                pane.set_binding(binding);
                pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
                pane.set_atomic_load_received(false);
                pane.set_pipeline_subscription(Box::new(handle));
                Box::new(pane)
            })
            .map_err(refused)?;
        if built {
            if let Some(turn_id) = turn_id
                && let Some(desk) = self.desks.active_mut()
            {
                desk.agent_pane_provenance.insert(id, turn_id);
            }
            if kind == taji_pane_layout::PaneKindRecord::Chart {
                self.stamp_session(desk_id, id);
                self.bind_default_indicator(desk_id, id);
            }
        }
        Ok(vec![id])
    }

    /// `move_pane` into layout `to` of `desk`, which becomes the active one:
    /// every layout shelved, the pane carried over the records, `to` restored;
    /// into the active layout, the pane alone is built and placed live
    /// ([`taji_pane_layout::Desk::carry_live`]). A refusal changes nothing; on
    /// a `to` that will not restore, the layout that was active comes back.
    fn move_to_layout(
        &mut self,
        desk: DeskId,
        pane: PaneId,
        to: u32,
        anchor: Option<PaneId>,
        position: taji_pane_layout::Position,
    ) -> Result<(), taji_pane_layout::PaneLayoutError> {
        let row = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .ok_or(taji_pane_layout::PaneLayoutError::NoActivePane)?;
        if row.active_layout() == Some(to) {
            let display_tz = self.display_tz.clone();
            let host = &mut self.indicator_host;
            let mut rebind = |rec: &taji_pane_layout::persist::IndicatorRecord| {
                rebind_indicator(host, desk, rec)
            };
            let mut intents = Vec::new();
            self.desks.carry_live(
                desk,
                pane,
                anchor,
                position,
                |record| {
                    let (mut panes, built) = restored_panes(
                        desk,
                        std::slice::from_ref(record),
                        800.0,
                        600.0,
                        &display_tz,
                    );
                    intents = built;
                    panes.remove(&record.pane_id).ok_or_else(|| {
                        taji_pane_layout::PaneLayoutError::Restore(
                            to,
                            format!("pane {} did not build", record.pane_id),
                        )
                    })
                },
                &mut rebind,
            )?;
            self.start_restored(desk, &intents);
            self.changed(&format!("desk/{desk}/layouts"));
            return Ok(());
        }
        row.can_carry(pane, to, anchor, position)?;
        let from = row.active_layout();
        self.shelve_layout(desk);
        let carried = self
            .desks
            .carry(desk, pane, to, anchor, position)
            .and_then(|()| {
                self.unshelve_layout(desk, to).map_err(|e| {
                    log::warn!("layouts: desk {desk} layout {to} did not restore ({e})");
                    taji_pane_layout::PaneLayoutError::Restore(to, e.to_string())
                })
            });
        if carried.is_ok() {
            self.changed(&format!("desk/{desk}/layouts"));
        } else if let Some(from) = from
            && let Err(e) = self.unshelve_layout(desk, from)
        {
            log::error!("layouts: desk {desk} layout {from} did not come back ({e})");
        }
        carried
    }

    /// Make one pane of the active Desk show `kind`, in place. To a chart it
    /// takes `symbol`/`timeframe`, else the focused chart's; off a chart its
    /// indicators unbind and the primary moves to the first chart left.
    ///
    /// # Errors
    /// `NoRoom` when its stack spans less than `kind`'s least size; nothing
    /// changes.
    fn rekind(
        &mut self,
        desk_id: DeskId,
        pane_id: PaneId,
        kind: taji_pane_layout::PaneKindRecord,
        symbol: Option<Subject>,
        timeframe: Option<Timeframe>,
    ) -> Result<(), taji_pane_layout::PaneLayoutError> {
        use taji_pane_layout::PaneKindRecord;
        let Some(desk) = self.desks.active() else {
            return Ok(());
        };
        let Some(grid) = desk.layout.as_grid() else {
            return Ok(());
        };
        let Some(current) = grid.pane_kind(pane_id) else {
            return Ok(());
        };
        if current == kind {
            return Ok(());
        }
        grid.has_room_as(pane_id, &kind)?;
        self.agent_props.remove(&(desk_id, pane_id));
        if kind == PaneKindRecord::Chart {
            let inherit = grid
                .focused_chart_pane_or_primary(grid.active_pane(), desk.primary_chart_pane_id)
                .and_then(|id| grid.chart_pane(id))
                .map_or_else(
                    || desk.resolve_extra_pane_binding(),
                    |cp| cp.binding().clone(),
                );
            let binding = taji_chart::ChartBinding::new(
                symbol.unwrap_or(inherit.symbol),
                timeframe.unwrap_or(inherit.timeframe),
            );
            let handle = subscribe_born(&self.pipeline, self.settings, &binding);
            let mut pane = ChartPane::new(pane_id, ChartEngine::new(800.0, 600.0), binding.clone());
            pane.set_binding(binding);
            pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
            pane.set_atomic_load_received(false);
            pane.set_pipeline_subscription(Box::new(handle));
            if let Some(desk) = self.desks.active_mut() {
                let focused = desk.layout.as_grid_mut().is_some_and(|grid| {
                    grid.replace_pane(pane_id, Box::new(pane));
                    grid.active_pane() == Some(pane_id)
                });
                if focused || desk.primary_chart_pane_id.is_none() {
                    desk.set_primary_chart_pane_id(pane_id);
                }
            }
            self.stamp_session(desk_id, pane_id);
            self.bind_default_indicator(desk_id, pane_id);
            // `subscribe_born` reads no pin.
            if (self.desks.active())
                .and_then(|desk| desk.pane_views.get(&pane_id))
                .is_some_and(|view| view.provider.is_some())
            {
                self.resubscribe(Some(pane_id));
            }
            return Ok(());
        }
        let Some(desk) = self.desks.active_mut() else {
            return Ok(());
        };
        let Some(grid) = desk.layout.as_grid_mut() else {
            return Ok(());
        };
        grid.replace_pane(
            pane_id,
            Box::new(taji_pane_layout::KindPane {
                id: pane_id,
                kind,
                props: serde_json::Value::Null,
            }),
        );
        if current == PaneKindRecord::Chart {
            if desk.primary_chart_pane_id == Some(pane_id) {
                desk.primary_chart_pane_id = grid
                    .pane_ids()
                    .into_iter()
                    .chain(grid.popup())
                    .find(|&id| grid.chart_pane(id).is_some());
            }
            if let Some(view) = desk.pane_views.get_mut(&pane_id) {
                *view = taji_pane_layout::PaneView {
                    provider: view.provider,
                    ..taji_pane_layout::PaneView::default()
                };
            }
            trim_view(desk, pane_id);
        }
        Ok(())
    }

    /// THE single seam every agent-driven focus change routes through: the
    /// `chart.focus_pane` verb, `chart.set_layout`'s `active_slot`, and
    /// `chart.add_pane`'s native new-pane focus. Desk-scoped: focusing a
    /// background desk's pane updates that desk's active-pane state
    /// (visible on switch); a chart focused becomes the desk's chart
    /// ([`taji_pane_layout::Desk::focus`]). `false` = no such pane.
    fn agent_focus_pane(&mut self, desk_id: taji_types::DeskId, target: PaneId) -> bool {
        // `Empty` (a bare session) has no `PaneLayout` — an agent
        // focus intent against a pane-less desk is genuinely "no such
        // pane," not a reducer-verb refusal.
        let Some(desk) = self.desks.get_mut(desk_id) else {
            return false;
        };
        if desk.layout.is_empty() {
            return false;
        }
        match desk.focus(target) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("agent_focus_pane: pane {target} refused: {e}");
                false
            }
        }
    }

    /// Validate a frozen window against the hub store (the dispatch-seam
    /// half `crate::frozen::validate_frozen_window` can't do alone: it needs
    /// the held extent). Outside it → the pinned `range_unavailable`
    /// runtime code carrying the available extent; an over-ceiling or empty
    /// window → a structured rejection (a payload defect the model fixes).
    fn validate_agent_window(
        &self,
        kind: &str,
        symbol: &Subject,
        tf: Timeframe,
        window: taji_types::HistoricalWindow,
    ) -> Result<(), crate::agent_dispatch::PaneRejection> {
        let extent = self.frozen_extent(symbol, tf);
        crate::frozen::validate_frozen_window(window, tf, extent).map_err(|e| {
            let message = crate::frozen::frozen_window_error_message(symbol, tf, &e);
            match e {
                crate::frozen::FrozenWindowError::RangeUnavailable { .. } => {
                    crate::agent_dispatch::PaneRejection::Runtime {
                        code: taji_chart_objects::RuntimeRejectionCode::RangeUnavailable,
                        message,
                    }
                }
                _ => crate::agent_dispatch::PaneRejection::Schema(
                    taji_chart_objects::IngestRejection::single(
                        kind,
                        taji_chart_objects::SchemaViolation::new(
                            taji_chart_objects::ViolationCode::OutOfRange,
                            "/window",
                            message,
                        ),
                    ),
                ),
            }
        })
    }

    /// Bind `target` (active desk) to a FROZEN
    /// historical window and spawn its one-shot authoritative range load.
    ///
    /// The frozen sibling of [`Self::apply_switch`]'s cold-load arm:
    ///
    /// 1. `set_binding(ChartBinding::frozen(..))` — the window joins the
    ///    binding identity + `key()`, so the bootstrap regression mechanically
    ///    re-raises the skeleton for live→frozen / frozen→frozen / the
    ///    same-`(symbol, tf)` cases (no-stale-reveal by construction).
    /// 2. The pane's pipeline subscription handle is DROPPED — a frozen pane
    ///    subscribes to nothing: no seam, no countdown.
    /// 3. ONE `crate::frozen::load(store, symbol, tf, start − pad,
    ///    end + pad)` runs on `spawn_blocking` (on the tokio handle captured
    ///    at construction); the result posts
    ///    back as [`UserEvent::FrozenWindowLoaded`] routed by pane id +
    ///    full-binding equality (the staleness filter — a user switch
    ///    mid-load makes the late result drop).
    /// 4. The handler applies set_data → reveal-anchor
    ///    (`set_visible_time_window(start, min(end + pad, last))`) → Ready
    ///    in one step, so the pane reveals at the exhibit's anchor with the
    ///    outcome on-chart — never at a default anchor first.
    ///
    /// Validation (held extent + render ceiling) is the DISPATCH seam's
    /// job (`crate::frozen::validate_frozen_window` before any state change);
    /// this method assumes a validated window. The restore executor calls it
    /// for boundary rebinds without re-validating; a load failure degrades to
    /// a warn-logged skeleton (the mid-scope-failure posture), never a stale
    /// reveal.
    ///
    /// App-level `reveal_context` / telemetry span timers are deliberately
    /// untouched: they belong to the live cold-load path of whatever pane
    /// last subscribed — clearing them here could break a SIBLING live
    /// pane's in-flight reveal gating.
    fn apply_frozen_window(
        &mut self,
        target: PaneId,
        symbol: Subject,
        tf: Timeframe,
        window: taji_types::HistoricalWindow,
        label: Option<String>,
    ) {
        let binding = taji_chart::ChartBinding::frozen(symbol.clone(), tf, window, label);
        let Some(desk_id) = self.desks.active_id() else {
            return;
        };
        if let Some(pane) = self
            .desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|g| g.chart_pane_mut(target))
        {
            // Atomic rebind: the bootstrap regression re-raises the skeleton (the
            // window is part of the key). With its handle gone, no pipeline
            // message routes here.
            pane.set_binding(binding.clone());
            pane.clear_pipeline_subscription();
            pane.clear_pending_bars();
            pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
            pane.set_atomic_load_received(false);
            self.frozen_refused.remove(&target);
        } else {
            log::warn!("apply_frozen_window: pane {target} not a chart pane — dropped");
            return;
        }
        // Clear any prior bars so the skeleton doesn't show the previous
        // binding's candles behind its blank axes (cold-load parity).
        if let Some(mut engine) = chart_engine_mut(
            self.desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut()),
            Some(target),
            taji_chart::DirtyReasons::DATA,
        ) {
            engine.set_data(Vec::new());
        }

        let store = taji_trading::hub::store::Store::new(self.dataset_cache());
        let (from, to) = crate::frozen::load_span(window, tf);
        let proxy = self.wake.clone();
        log::info!(
            "L7b frozen load spawn: pane={target} {symbol}/{tf} window=[{}, {}] load=[{from}, {to})",
            window.start_utc,
            window.end_utc
        );
        self.tokio_handle.spawn_blocking(move || {
            let (bars, error) = match crate::frozen::load(&store, &symbol, tf, from, to) {
                Ok(bars) => (bars, None),
                Err(e) => (Vec::new(), Some(e)),
            };
            // Best-effort: if the kernel loop has exited, drop silently.
            let _ = proxy.send_event(UserEvent::FrozenWindowLoaded(
                data::FrozenWindowLoadedPayload {
                    desk_id,
                    pane_id: target,
                    binding,
                    bars,
                    error,
                },
            ));
        });
    }

    /// The hub store's held extent for `(symbol, tf)`; feeds
    /// `crate::frozen::validate_frozen_window` at the dispatch seam.
    fn frozen_extent(&self, symbol: &Subject, tf: Timeframe) -> Option<(i64, i64)> {
        crate::frozen::extent(
            &taji_trading::hub::store::Store::new(self.dataset_cache()),
            symbol,
            tf,
        )
    }

    /// The [`UserEvent::FrozenWindowLoaded`] handler: apply a frozen
    /// pane's one-shot range load. Desk-scoped (the user may have switched
    /// desks while the load ran — the pane is still mutable through its
    /// owning desk). The reveal sequence is the load-bearing part:
    ///
    /// `set_data(bars)` → `set_visible_time_window(start, anchor_end)` →
    /// `atomic_load_received(true)` + `bootstrap(Ready)`
    ///
    /// — data and anchor are both final BEFORE the skeleton drops, so the
    /// pane transitions skeleton → exhibit in one step (no-stale-reveal +
    /// no-viewport-snap). Any failure (stale binding, load error, zero bars,
    /// seam refusal) leaves the skeleton up with a warn — never a reveal at
    /// the wrong anchor, never stale bars under the frozen label. Documented
    /// v1 posture: a permanently-refused exhibit is escaped by switching the
    /// pane's ticker/timeframe (which clears the window).
    fn handle_frozen_window_loaded(&mut self, payload: data::FrozenWindowLoadedPayload) {
        let data::FrozenWindowLoadedPayload {
            desk_id,
            pane_id,
            binding,
            bars,
            error,
        } = payload;
        let Some(desk) = self.desks.get_mut(desk_id) else {
            log::warn!("L7b frozen load: desk {desk_id:?} gone — result dropped");
            return;
        };
        // Staleness filter: the pane must still hold the EXACT frozen
        // binding (window included) this load was spawned for. A user
        // ticker/tf switch (windowless binding) or a newer frozen rebind
        // (different window) both fail the equality and the late result
        // drops.
        let still_bound = desk
            .layout
            .as_grid()
            .and_then(|g| g.chart_pane(pane_id))
            .is_some_and(|cp| *cp.binding() == binding);
        if !still_bound {
            log::info!("L7b frozen load: pane {pane_id} rebound mid-load — stale result dropped");
            return;
        }
        // The pane's clients read its view (the `window` span) when `add_pane`
        // framed the layout, before this load landed; a view frame rereads it.
        let view_path = crate::tree::Tree::chart_path_in(desk, pane_id, "view");
        if let Some(error) = error {
            log::warn!("L7b frozen load failed for pane {pane_id}: {error} — skeleton stays");
            self.frozen_refused.insert(pane_id, (binding, error));
            self.changed(&view_path);
            return;
        }
        if bars.is_empty() {
            // Extent-validated windows can still land empty if the whole
            // padded range falls in a session gap the metadata can't see.
            log::warn!("L7b frozen load: zero bars for pane {pane_id} — skeleton stays");
            let why = "no bars in the window".to_string();
            self.frozen_refused.insert(pane_id, (binding, why));
            self.changed(&view_path);
            return;
        }
        let window = binding
            .window
            .expect("invariant: FrozenWindowLoadedPayload.binding is always frozen");
        let outcome = {
            let Some(mut engine) = chart_engine_mut(
                desk.layout.as_grid_mut(),
                Some(pane_id),
                taji_chart::DirtyReasons::DATA,
            ) else {
                log::warn!("L7b frozen load: pane {pane_id} engine gone — result dropped");
                return;
            };
            crate::frozen::apply_frozen_load(&mut engine, window, binding.timeframe, bars)
        };
        match outcome {
            crate::frozen::FrozenApplyOutcome::Revealed {
                anchor_start,
                anchor_end,
            } => {
                if let Some(pane) = desk.layout.as_grid().and_then(|g| g.chart_pane(pane_id)) {
                    pane.set_atomic_load_received(true);
                    pane.set_bootstrap_state(taji_chart::PaneBootstrapState::Ready);
                }
                self.frozen_refused.remove(&pane_id);
                log::info!(
                    "L7b frozen pane {pane_id} revealed at [{anchor_start}, {anchor_end}] \
                     ({}/{} window [{}, {}])",
                    binding.symbol,
                    binding.timeframe,
                    window.start_utc,
                    window.end_utc
                );
            }
            crate::frozen::FrozenApplyOutcome::Refused(e) => {
                // No reveal at a wrong anchor — skeleton stays (honest).
                log::warn!(
                    "L7b frozen pane {pane_id}: reveal anchor refused ({e}) — skeleton stays"
                );
                self.frozen_refused
                    .insert(pane_id, (binding, e.to_string()));
            }
        }
        self.changed(&view_path);
    }

    /// Apply one chart command on `desk_id`: the agent's tool calls and the
    /// wire's chart verbs enter here and nowhere else, so the seam fork, the
    /// reconcile and the change broadcast are stated once. Beside the outcome,
    /// the `seq` of the last `/ws/live` frame the apply sent.
    ///
    /// `turn` is the agent's ([`agent_turn`]); `None` is the user's or the
    /// kernel's own, stamped `user`. Either undoes like a human edit, never as
    /// a turn.
    ///
    /// # Errors
    ///
    /// The dispatcher's or the nav planner's own structured rejection, plus
    /// `unsupported_command` for a read or a pane-structure command: those have
    /// their own paths, and the guard sits here rather than in the callers.
    fn apply_chart_command(
        &mut self,
        desk_id: taji_types::DeskId,
        turn: Option<taji_types::TurnId>,
        model: Option<String>,
        command: taji_chart_objects::AgentCommand,
    ) -> Result<(crate::agent_dispatch::DispatchOutcome, u64), taji_chart_objects::IngestRejection>
    {
        use taji_chart_objects::{AgentCommand, IngestRejection, SchemaViolation, ViolationCode};

        let kind = command.command_kind();
        let unsupported = |what: &str| {
            Err(IngestRejection::single(
                kind,
                SchemaViolation::new(
                    ViolationCode::UnsupportedCommand,
                    "",
                    format!("`{kind}` is a {what} command, not a chart apply"),
                ),
            ))
        };
        if matches!(
            command,
            AgentCommand::SetLayout(_)
                | AgentCommand::AddPane(_)
                | AgentCommand::RemovePane(_)
                | AgentCommand::FocusPane(_)
                | AgentCommand::SetKind(_)
                | AgentCommand::MovePane(_)
                | AgentCommand::Resize(_)
                | AgentCommand::Popup(_)
        ) {
            return unsupported("pane-structure");
        }
        let pane_id = command.pane_id().expect(
            "invariant: every applying command carries a pane_id — the rest are refused above",
        );
        let target = command.target_object_id();

        if let Some(id) = self
            .series
            .get(&desk_id)
            .and_then(|bound| crate::series::named_by(&command, bound))
            && let Some(symbol) = self
                .desks
                .all()
                .iter()
                .find(|desk| desk.id == desk_id)
                .and_then(|desk| desk.layout.as_grid()?.chart_pane(pane_id))
                .map(|pane| pane.binding().symbol.clone())
            && let Some(seq) = self.remove_series(desk_id, id)
        {
            return Ok((
                crate::agent_dispatch::DispatchOutcome {
                    symbol,
                    object_id: None,
                    seam: crate::agent_dispatch::DispatchSeam::PaneObjects,
                },
                seq,
            ));
        }

        // The layout read's `origin` for a chart is its bindings' (`wire::desk_read`).
        let binds = matches!(
            command,
            AgentCommand::AddIndicator(_)
                | AgentCommand::RemoveIndicator(_)
                | AgentCommand::DeleteObject(_)
        );
        // An indicator's preview lease follows each indicator command that lands.
        let leased = matches!(
            command,
            AgentCommand::UpdateIndicator(_)
                | AgentCommand::RemoveIndicator(_)
                | AgentCommand::DeleteObject(_)
        )
        .then(|| command.clone());
        let held = match &command {
            AgentCommand::UpdateIndicator(cmd) if cmd.preview => self
                .desks
                .all()
                .iter()
                .find(|desk| desk.id == desk_id)
                .and_then(|desk| crate::agent_dispatch::indicator_params(desk, pane_id, cmd.id)),
            _ => None,
        };
        let outcome = match crate::agent_dispatch::plan_agent_nav(&self.desks, desk_id, &command) {
            // Nav is view state: it rides the human navigation seams, not the
            // object dispatcher.
            Some(plan) => plan.and_then(|plan| self.dispatch_agent_nav(desk_id, kind, plan)),
            None => crate::agent_dispatch::dispatch_agent_chart_command(
                &mut self.desks,
                desk_id,
                turn,
                model,
                Some(&self.indicator_host),
                command,
            ),
        }?;
        if let Some(leased) = &leased {
            self.previews.landed(desk_id, leased, held, Instant::now());
        }

        match outcome.seam {
            crate::agent_dispatch::DispatchSeam::Annotations => {
                let symbol = outcome.symbol.clone();
                // Mark dirty every pane in the routed Desk that shows this
                // symbol. The dispatcher already mutated
                // the set; the active pane auto-bumps via prebuild, but
                // inactive same-symbol panes need an explicit dirty bump or a
                // Desk-scoped edit wouldn't propagate.
                if let Some(desk) = self.desks.get_mut(desk_id) {
                    for (_pid, pane) in desk
                        .layout
                        .as_grid()
                        .into_iter()
                        .flat_map(PaneLayout::panes_iter)
                    {
                        if let Some(cp) = pane.as_any().downcast_ref::<taji_chart::ChartPane>()
                            && cp.binding().symbol == symbol
                        {
                            cp.mark_annotations_dirty();
                        }
                    }
                }
            }
            // The window derives a pane's stack from its bindings: no reconcile.
            crate::agent_dispatch::DispatchSeam::PaneObjects
            | crate::agent_dispatch::DispatchSeam::Nav => {}
        }
        let path = crate::tree::Tree::chart_path_in(
            self.desks
                .all()
                .iter()
                .find(|t| t.id == desk_id)
                .expect("invariant: the apply above resolved this desk"),
            pane_id,
            &crate::tree::changed_tail(target, &outcome),
        );
        let seq = self.changed(&path);
        if binds
            && matches!(
                outcome.seam,
                crate::agent_dispatch::DispatchSeam::PaneObjects
            )
        {
            self.changed(&format!("desk/{desk_id}/layout"));
        }
        Ok((outcome, seq))
    }

    /// Apply a validated [`NavPlan`] (view-state
    /// class). `Switch` rides the human ticker-switch path above
    /// ([`Self::apply_switch`] → atomic `set_binding`) so the
    /// no-stale-reveal / no-viewport-snap invariants hold unmodified — the
    /// `Ok` here means BINDING SET, not data-ready (the pipeline loads
    /// behind the skeleton; the tool description states this). An
    /// `already_bound` switch is an idempotent no-op `Ok`.
    /// `VisibleRange` applies the explicit-navigation seam
    /// ([`ChartEngine::set_visible_time_window`]) on the routed desk's
    /// pane (desk-scoped — viewport state has none of `apply_switch`'s
    /// active-desk coupling); a seam refusal maps to the structured
    /// rejection carrying the loaded extent (never clamped).
    ///
    /// [`NavPlan`]: crate::agent_dispatch::NavPlan
    fn dispatch_agent_nav(
        &mut self,
        desk_id: taji_types::DeskId,
        kind: &str,
        plan: crate::agent_dispatch::NavPlan,
    ) -> Result<crate::agent_dispatch::DispatchOutcome, taji_chart_objects::IngestRejection> {
        use crate::agent_dispatch::{DispatchOutcome, DispatchSeam, NavPlan};
        match plan {
            NavPlan::Switch {
                pane_id,
                symbol,
                timeframe,
                already_bound,
                peers,
            } => {
                let key = symbol.clone();
                if let Some(desk) = self.desks.get_mut(desk_id) {
                    // The active layout's linked panes are `peers`; the shelved ones are rebound here.
                    let view = desk.pane_views.get(&pane_id);
                    let link = view.and_then(|v| v.link);
                    if let Some(link) = link
                        && !desk
                            .link_fan(link, Some(&symbol), Some(timeframe))
                            .is_empty()
                    {
                        self.changed(&format!("desk/{desk_id}/layouts"));
                    }
                }
                if !already_bound {
                    // plan_agent_nav validated desk == active + pane
                    // resolves, same loop pass — apply_switch's pane invariant
                    // holds.
                    self.reset_view(desk_id, pane_id, &symbol);
                    self.apply_switch(pane_id, symbol, timeframe);
                }
                // The layout read names each chart's item and interval.
                if !already_bound || !peers.is_empty() {
                    self.changed(&format!("desk/{desk_id}/layout"));
                }
                // The caller frames the target's `view`; each synced peer's
                // is framed here, on the same path.
                for peer in peers {
                    self.reset_view(desk_id, peer.pane_id, &peer.symbol);
                    self.apply_switch(peer.pane_id, peer.symbol, peer.timeframe);
                    self.changed(&self.wire_view(desk_id, peer.pane_id));
                }
                Ok(DispatchOutcome {
                    symbol: key,
                    object_id: None,
                    seam: DispatchSeam::Nav,
                })
            }
            NavPlan::VisibleRange {
                pane_id,
                start_utc,
                end_utc,
                symbol,
            } => {
                // Desk-scoped engine access (the routed desk need not be
                // active). The VIEWPORT guard bumps the pane version even on
                // a refusal — one spurious dirty bump of identical state on
                // the rare rejection path; clarity over a two-phase borrow.
                let applied = self
                    .desks
                    .get_mut(desk_id)
                    .and_then(|desk| {
                        chart_engine_mut(
                            desk.layout.as_grid_mut(),
                            Some(pane_id),
                            taji_chart::DirtyReasons::VIEWPORT,
                        )
                    })
                    .map(|mut engine| engine.set_visible_time_window(start_utc, end_utc));
                match applied {
                    Some(Ok(())) => Ok(DispatchOutcome {
                        symbol,
                        object_id: None,
                        seam: DispatchSeam::Nav,
                    }),
                    Some(Err(e)) => Err(crate::agent_dispatch::visible_range_rejection(
                        kind, start_utc, end_utc, e,
                    )),
                    // Desk/pane vanished between plan and apply (same
                    // loop pass — defensive only).
                    None => Err(taji_chart_objects::IngestRejection::single(
                        kind,
                        taji_chart_objects::SchemaViolation::new(
                            taji_chart_objects::ViolationCode::UnknownPane,
                            "/pane_id",
                            format!("pane {pane_id} vanished before the navigation applied"),
                        ),
                    )),
                }
            }
        }
    }

    /// Reveal the chart pane: clear the loading skeleton, stop the
    /// `time_to_drawable` timer, and log the measured latency tagged with
    /// the subscribe-time session. Idempotent — safe to call when the
    /// pane is already `Ready`.
    fn reveal_chart(&mut self) {
        // Pane bootstrap state is the source of truth for
        // "skeleton showing." Early-return when not currently in
        // AwaitingFirstAtomicLoad — covers the "no subscription yet"
        // (Empty) and "already revealed" (Ready) cases identically.
        let bootstrap = self
            .desks
            .primary_chart_pane_id()
            .and_then(|id| {
                self.desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())?
                    .chart_pane(id)
            })
            .map(|p| p.bootstrap_state())
            .unwrap_or(taji_chart::PaneBootstrapState::Empty);
        if bootstrap != taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad {
            return;
        }
        // Forbidden-states invariant #5: never reveal an empty chart.
        // `set_data(vec![])` at reveal time would reveal an empty pane —
        // worse than the skeleton (which at least signals "still
        // loading"). Most flows deliver a non-empty AtomicLoad before
        // reveal, but a switch to a symbol with no data AND no live tape to
        // wait for reaches here with zero bars: the reveal gate returns
        // `Reveal` regardless, and the Error arm calls us
        // unconditionally. That is a legitimate terminal state, not the
        // guard-bypass an assert would imply — hold the skeleton (logged once)
        // rather than panicking in debug or revealing an empty pane in release. A
        // later non-empty message reveals normally (this fn is idempotent).
        // [#242: this was a `debug_assert!` that crashed on a switch to
        // a symbol with nothing stored.]
        //
        // This guard + the `set_bootstrap_state(Ready)` +
        // `time_to_drawable` span below all interrogate `self.desks.primary_chart_pane_id()`
        // (the primary pane). Under a per-pane reveal_context,
        // each non-primary pane will need its own reveal_chart entry point
        // parameterized by `pane_id`. Today's `Wait` path for extras flips
        // their bootstrap_state directly in the AtomicLoad fan-out loop
        // (bypassing `reveal_chart`), which is correct for single-key
        // QuadGrid but won't extend to per-pane independent reveal-gating.
        let has_bars = chart_engine_ref(
            self.desks.active().and_then(|desk| desk.layout.as_grid()),
            self.desks.primary_chart_pane_id(),
        )
        .is_some_and(|e| !e.bars().is_empty());
        if !has_bars {
            log::warn!(
                target: "crate::switch",
                "reveal_chart suppressed: no bars for {:?} and no authoritative data arriving — holding skeleton",
                self.binding().map(|b| b.symbol.to_string()),
            );
            return;
        }
        if let Some(id) = self.desks.primary_chart_pane_id()
            && let Some(pane) = self
                .desks
                .active()
                .and_then(|desk| desk.layout.as_grid())
                .and_then(|g| g.chart_pane(id))
        {
            pane.set_bootstrap_state(taji_chart::PaneBootstrapState::Ready);
        }
        if let Some(span) = self.time_to_drawable_pending.take() {
            let elapsed = span.finish(&telemetry::TIME_TO_DRAWABLE_LATENCY);
            let session = self.reveal_context;
            log::info!(
                target: "crate::switch",
                "time_to_drawable {:?} in {}ms (session={:?})",
                self.binding().map(|b| format!("{}/{}", b.symbol, b.timeframe)),
                elapsed.as_millis(),
                session,
            );
        }
        if let Some(hub) = self.trading.plane().held() {
            hub.painted();
        }
        // Reveal-gating context is consumed on reveal. Subsequent
        // messages for this subscription (BarUpdate, DeepHistory) don't
        // need it.
        self.reveal_context = None;
    }
}

impl App {
    /// [`Self::handle_event`], timed while [`telemetry::TIMING`] debugs: one
    /// that holds the loop past [`telemetry::FRAME`] warns with what it was —
    /// a wire request's path, a trading wake's held requests answered, else
    /// its variant.
    fn user_event(&mut self, event: UserEvent) {
        let path = match &event {
            UserEvent::Wire { request, .. } => Some(request.path.as_str()),
            _ => None,
        };
        let kind = event_kind(&event);
        let started = Instant::now();
        self.loop_watch.enter(kind, path, started);
        // At the default log the timing lines take nothing more per event.
        if !telemetry::timing_on() {
            self.handle_event(event);
            self.loop_watch.leave(Instant::now());
            return;
        }
        let path = path.map(str::to_string);
        let held = self.held.waiting();
        self.handle_event(event);
        self.loop_watch.leave(Instant::now());
        let spent = started.elapsed();
        if spent <= telemetry::frame() {
            return;
        }
        let ms = spent.as_secs_f64() * 1000.0;
        match path {
            Some(path) => {
                log::warn!(target: telemetry::TIMING, "loop: wire {path} held the loop {ms:.2} ms")
            }
            None if matches!(kind, "TradingWake") => log::warn!(
                target: telemetry::TIMING,
                "loop: TradingWake held the loop {ms:.2} ms, {} held answered",
                held.saturating_sub(self.held.waiting())
            ),
            None => log::warn!(target: telemetry::TIMING, "loop: {kind} held the loop {ms:.2} ms"),
        }
    }

    fn handle_event(&mut self, event: UserEvent) {
        match event {
            // The pipeline pushed a DataMessage; waking the loop is the whole
            // job, since `turn` drains it.
            UserEvent::PipelineReady => {}
            // A user event waits on `users`: the pass serves it.
            UserEvent::Asked => {}
            // A frozen historical-window pane's one-shot
            // range load completed. Routed by pane id + full-binding
            // equality; the handler owns the staleness filter + the
            // set_data → reveal-anchor → Ready sequencing.
            UserEvent::FrozenWindowLoaded(payload) => {
                self.handle_frozen_window_loaded(payload);
            }
            UserEvent::TicketVerdict {
                account,
                token,
                verdict,
                preview,
                asset,
            } => {
                // It reaches the face only if it is the CURRENT evaluation; an
                // edit that arrived while it was out gets its own evaluation here
                // rather than a dropped answer.
                let landed = self.tickets.entry(account.clone()).or_default().landed(
                    token,
                    verdict,
                    preview.map(|p| *p),
                    asset,
                );
                match landed {
                    Some(again) => {
                        if let Some(bridge) = self.trading.bridge.as_ref()
                            && let Some(model) = bridge.model_of(&account)
                        {
                            let proxy = self.wake.clone();
                            bridge.evaluate_on(
                                model,
                                &self.tokio_handle,
                                again,
                                move |token, verdict, preview, asset| {
                                    let _ = proxy.send_event(UserEvent::TicketVerdict {
                                        account: account.clone(),
                                        token,
                                        verdict,
                                        preview: preview.map(Box::new),
                                        asset,
                                    });
                                },
                            );
                        }
                    }
                    None => {
                        self.changed(&format!("trading/{account}/ticket"));
                    }
                }
            }
            UserEvent::Wire { request, reply }
                if request.method == "GET" && is_get_indicators(&request.path) =>
            {
                let query = request.path.split_once('?').map_or("", |(_, q)| q);
                let _ = reply.send(contained(&request, || self.get_indicators(query)));
            }
            // An exit or a sign during a trading flight, and a plugin's held
            // verb then or while another runs, waits on its caller's
            // connection thread, never on this loop.
            UserEvent::Wire { request, reply } if self.holds(&request) => {
                let id = self.held.hold(request, reply);
                let proxy = self.wake.clone();
                self.tokio_handle.spawn(async move {
                    tokio::time::sleep(crate::wire::EXIT_WAIT).await;
                    let _ = proxy.send_event(UserEvent::Outlasted(id));
                });
            }
            UserEvent::Renewed { left, chat } => {
                for path in self.takeaways.rechat(&left, &chat) {
                    self.changed(&path);
                }
            }
            UserEvent::Outlasted(id) => {
                if let Some((request, reply)) = self.held.outlasted(id) {
                    let _ = reply.send(self.answer_wire(&request));
                }
            }
            UserEvent::Wire { request, reply } => {
                // A dropped receiver is the client having gone, not an error.
                let _ = reply.send(self.answer_wire(&request));
                // `ui/quit` is answered first and the loop exits after, so the
                // client reads its 200 and `stop()` runs the quit flush.
            }
            UserEvent::Plugin(id, event) => {
                let mut emit = taji_plugin::Emit::default();
                match self.plugins.plugin(id) {
                    Some(plugin) => plugin.on_event(event.0.as_ref(), &mut emit),
                    None => log::warn!("plugin {}: an event for a plugin not seated", id.0),
                }
                self.plugin_frames(id, emit.frames());
            }
            UserEvent::Trading(event) => {
                // A change made off the loop is heard here, with no
                // `changed` of its own.
                if match &event {
                    taji_trading::ModelEvent::Changed { path }
                    | taji_trading::ModelEvent::Failed { path, .. } => Self::moves_link(path),
                    taji_trading::ModelEvent::Link { .. } => true,
                } {
                    self.dirty_link();
                }
                let seq = self.changes.send(event.clone());
                match &event {
                    taji_trading::ModelEvent::Changed { path } => {
                        // The stops Taji holds are each account's `stops` and
                        // `stopped` too, and the exits feed names no account.
                        if path == "trading/exits" {
                            for model in self.trading.models() {
                                self.changes.send(taji_trading::ModelEvent::Changed {
                                    path: format!("trading/{}/account", model.account()),
                                });
                            }
                        }
                        self.frame_book(path, seq);
                    }
                    taji_trading::ModelEvent::Link { err: None, .. } => {
                        self.frame_book("link", seq);
                    }
                    _ => {}
                }
                self.trading.on_event(&event);
                if matches!(&event, taji_trading::ModelEvent::Changed { path } if path.starts_with("trading/") && path.ends_with("/account"))
                {
                    for node in self.native.account_moved() {
                        self.changed(&node);
                    }
                }
                // The draft node changed: the model seated one, or spent it on
                // the order that just left. The face follows either way, so it
                // never outlives the draft it is about.
                let path = match &event {
                    taji_trading::ModelEvent::Changed { path }
                    | taji_trading::ModelEvent::Failed { path, .. } => path.clone(),
                    taji_trading::ModelEvent::Link { .. } => "link".to_string(),
                };
                let handle = path
                    .ends_with("/draft")
                    .then(|| path.split('/').nth(1).map(str::to_string))
                    .flatten();
                let draft = handle.as_ref().and_then(|h| self.trading.draft_of(h));
                // A tracked re-price keeps the rev: the verdict stays on the
                // face and `requote_drafts` re-asks the gate.
                let repriced = match (&handle, &draft) {
                    (Some(handle), Some((draft, _))) => {
                        draft.track.is_some()
                            && (self.tickets.get(handle)).is_some_and(|t| t.rev == draft.rev)
                    }
                    _ => false,
                };
                if let Some(handle) = handle.filter(|_| !repriced) {
                    self.sync_ticket(&handle);
                }
                // The append is symbol-blind, so refold whatever the focused
                // pane shows; a symbol nothing on screen carries has no line
                // to draw anyway.
                if let Some((_, symbol, _)) = self.trading_target(None) {
                    self.rebuild_trading_objects(&symbol);
                }
            }
            UserEvent::PluginsMoved { charts } => {
                self.trading.plugins_moved(&self.tokio_handle);
                self.seat_records();
                if crate::resources::lay_plugins(&self.plugins)
                    && let Ok(home) = crate::home::taji_home()
                {
                    std::thread::spawn(move || crate::wire::agents::skill_resync(&home));
                }
                self.indicator_host
                    .replug(self.plugins.scripts(), self.plugins.layers());
                if charts {
                    self.resubscribe_chart_panes();
                }
                if self.plugins.vacated_busy() {
                    self.frame_busy();
                }
                // `link` frames `plugins` and `catalog` after it.
                self.changed("link");
            }
            UserEvent::ReadinessMoved => {
                self.changed("link");
            }
            UserEvent::HeldAnswered => {
                self.plugins.answered();
                if !self.trading.settling() && !self.plugins.holding() {
                    self.answer_held();
                }
            }
            UserEvent::LinkUrl(url) => self.linking.set_url(url),
            UserEvent::Signaled => self.quit_requested = true,
            UserEvent::VaultChanged => {
                self.dirty_link();
                self.changed("link");
            }
            UserEvent::VaultDerived { derived, token } => self.vault_landed(derived, token),
            UserEvent::IndicatorChecked {
                desk,
                name,
                source,
                note,
                passed,
                answer,
            } => self.indicator_landed(desk, &name, &source, &note, passed, &answer),
            UserEvent::RecipeChecked {
                founding,
                checked,
                answer,
            } => {
                let reply = self.founded(*founding, checked).map_or_else(
                    |refused| refused,
                    |founded| crate::wire::Reply::of(200, &founded),
                );
                let _ = answer.send(reply);
            }
            UserEvent::DataSwitched => self.data_switched(),
            UserEvent::StrategyAnswered { answered, answer } => {
                let tokio = self.tokio_handle.clone();
                let (reply, applied) = self.trading.strategies_answered(*answered, &tokio);
                // Answered once what it changed is on the root.
                tokio.spawn(async move {
                    if let Some(applied) = applied {
                        applied.await;
                    }
                    let _ = answer.send(reply);
                });
            }
            UserEvent::TradingWake(wake) => {
                self.dirty_link();
                // A boot latches what the strategies state anew.
                let booted = matches!(wake, crate::trading::Wake::Booted(..));
                let proxy = self.wake.clone();
                let held = self.trading.plane().held();
                let settled = self
                    .trading
                    .woke(wake, &self.tokio_handle.clone(), move |event| {
                        let _ = proxy.send_event(UserEvent::Trading(event));
                    });
                if booted {
                    self.changed("strategies");
                    let seated: Vec<String> = (self.trading.models().iter())
                        .map(|model| model.account().to_string())
                        .collect();
                    for account in seated {
                        self.sync_ticket(&account);
                    }
                }
                self.changed("link");
                self.count_link_wake();
                let now = self.trading.plane().held();
                if held.as_ref().map(std::sync::Arc::as_ptr)
                    != now.as_ref().map(std::sync::Arc::as_ptr)
                {
                    self.resubscribe_chart_panes();
                }
                if !settled {
                    return;
                }
                // After `link` is framed, so a held exit's caller that reads
                // `link` next sees the seat it was answered on.
                self.answer_held();
            }
            // A link ceremony's async result (spawned by `link_ceremony`).
            // Staleness-token guard first: a result whose slot a cancel took is
            // dropped outright — it never touches the registry. The blocked
            // caller waits on its connection thread, never this loop, and is
            // answered once the record is sealed and its rows minted
            // (`link_answered`), the boot it started still in flight.
            UserEvent::LinkCeremonyResult { outcome, token } => {
                let landed = Instant::now();
                if !self.link_slots.settle(token) {
                    log::debug!("link ceremony result token={token} cancelled — dropped");
                    return;
                }
                // The arms below seal records, write markers and mint rows.
                self.dirty_link();
                let Some(slot) = self.linking.in_flight().map(|held| held.record.clone()) else {
                    return;
                };
                let mut stages = CommitStages::begun(&slot, landed);
                stages.stage("gated");
                match outcome {
                    // The vault WRITE happens HERE — on the main thread, inside this
                    // token-gated branch (the enclosing
                    // `link_slots.settle`), NOT in the spawned ceremony
                    // task: a cancel that raced it already freed the token,
                    // so a stale result never reaches this arm and can
                    // neither seal nor write the marker after Disconnect
                    // removed them. Every vault write (this seal +
                    // `disconnect_ceremony`'s delete) lands on the single
                    // main thread, serialized. Order: seal, then the
                    // marker, then the rows. A re-detect seals nothing and
                    // rewrites the marker alone.
                    CeremonyOutcome::Linked(crate::entitlements::Linked {
                        venue,
                        env,
                        as_of,
                        seal,
                        accounts,
                        tier,
                        refresh_by_utc,
                        checked,
                    }) => {
                        use crate::entitlements::Seal;
                        let stored = match &seal {
                            Some(Seal::Pair(creds)) => {
                                crate::entitlements::store_venue_credential(venue, env, creds)
                                    .is_ok()
                            }
                            Some(Seal::Login(record)) => {
                                let auth = self.plugins.vendors().auth(venue.wire());
                                let hosts = auth.map(|auth| auth.hosts(env)).unwrap_or_default();
                                crate::entitlements::store_venue_login(venue, env, record, &hosts)
                                    .is_ok()
                            }
                            Some(Seal::Oauth(record)) => {
                                crate::entitlements::store_venue_oauth(venue, record).is_ok()
                            }
                            None => true,
                        };
                        // The seal admitted the check's login: what it
                        // rotated is the record's now.
                        drop(checked);
                        if stored {
                            stages.stage("sealed");
                            crate::entitlements::linking::stage("sealed");
                            // Non-fatal on marker failure — only cross-boot
                            // persistence degrades. `e` is a std::io::Error
                            // over a path — no credential material.
                            if let Err(e) = crate::entitlements::persist_link(
                                venue,
                                tier,
                                &as_of,
                                refresh_by_utc,
                            ) {
                                log::warn!(
                                    "{} link marker write failed (session state unaffected): {e}",
                                    venue.wire()
                                );
                            }
                            stages.stage("marker");
                            let record = taji_trading::config::key_record(env, venue);
                            if seal.is_some() {
                                for (number, live, kind) in accounts {
                                    mint_account_row(
                                        taji_trading::Brokerage::of(venue),
                                        live,
                                        &number,
                                        &kind,
                                        record.unwrap_or_default(),
                                    );
                                }
                            }
                            stages.stage("minted");
                            // The rows are not bound until the root boots
                            // on them, which is what makes `trading/<id>`
                            // exist without a relaunch. A new credential on
                            // an ALREADY-linked venue is the rotation: the
                            // hub's client and the rows on this record go
                            // down here and boot on the new one, every other
                            // row carried; `after_vault_opened` boots the
                            // minted rows over the rest.
                            if seal.is_some() {
                                self.credential_changed(venue, record.as_slice());
                            }
                            stages.stage("rebooted");
                            self.after_vault_opened();
                            stages.stage("opened");
                            self.link_answered(venue, &slot, landed);
                        } else {
                            // The seal failed: no marker; the row stays
                            // exactly as it was before the attempt.
                            self.link_failed(&slot, Code::StorageFailed);
                        }
                    }
                    // A plugin's sign-in: sealed under its id, then the
                    // hub seats it, a new login, as a key's link does.
                    CeremonyOutcome::PluginLinked { provider, record } => {
                        if crate::entitlements::data_key::store_sign_in(provider, &record).is_ok() {
                            stages.stage("sealed");
                            crate::entitlements::linking::stage("sealed");
                            if let Some(hub) = self.trading.plane().held() {
                                hub.link_probed(provider, vault::session().as_ref());
                            }
                            stages.stage("seated");
                            self.resubscribe_chart_panes();
                            self.link_frame(&slot, None);
                            self.linking
                                .finish(crate::entitlements::linking::Outcome::Linked(
                                    crate::wire::to_wire(link::PluginSignedIn {
                                        record: slot,
                                        provider: provider.wire().to_string(),
                                    }),
                                ));
                        } else {
                            self.link_failed(&slot, Code::StorageFailed);
                        }
                    }
                    // The venue's own words on the login, answered 401.
                    CeremonyOutcome::Denied(reason) => {
                        self.link_frame(&slot, Some("denied"));
                        self.linking
                            .finish(crate::entitlements::linking::Outcome::Denied(reason));
                    }
                    // One word, never the venue's own text: the ceremony
                    // collapsed it before it left the task.
                    CeremonyOutcome::Failed(word) => {
                        self.link_failed(&slot, word);
                    }
                }
            }
        }
    }

    /// What plugin `id`'s handler framed, landed in order.
    fn plugin_frames(&mut self, id: crate::plugin::PluginId, frames: Vec<taji_plugin::Frame>) {
        for frame in frames {
            match frame {
                taji_plugin::Frame::Changed(path) => {
                    self.plugins.changed(id, &path);
                    self.changed(&path);
                }
                taji_plugin::Frame::Failed { path, err } => {
                    self.failed(&path, &err);
                }
                taji_plugin::Frame::Note { desk, author, text } => match desk.parse() {
                    Ok(desk) => {
                        let note = crate::wire::AppVerb::Note { desk, author, text };
                        if let Err(r) = self.wire_verb(note) {
                            log::warn!(
                                "plugin {}: a note refused {}: {}",
                                id.0,
                                r.status,
                                String::from_utf8_lossy(&r.body)
                            );
                        }
                    }
                    Err(_) => log::warn!("plugin {}: a note on `{desk}`, no Desk id", id.0),
                },
                taji_plugin::Frame::Field { node, key, value } => {
                    self.plugins.said_field(id, &node, &key, value);
                }
                taji_plugin::Frame::Search { desk, texts, found } => {
                    self.plugins.said_search(id, &desk, texts, found);
                }
                taji_plugin::Frame::Busy(items) => {
                    if self.plugins.said_busy(id, items) {
                        self.frame_busy();
                    }
                }
                taji_plugin::Frame::Record(chains) => self.plugins.said_record(id, chains),
                taji_plugin::Frame::Cleared => {
                    if self.plugins.said_cleared(id) {
                        self.frame_busy();
                    }
                }
                taji_plugin::Frame::Event {
                    title,
                    words,
                    node,
                    notice,
                    account,
                } => {
                    let Some(plugin) = self.plugins.plugin(id) else {
                        log::warn!("plugin {}: a row from a plugin not seated", id.0);
                        continue;
                    };
                    // The loop's own link: asking the wire for it here would wait on this loop.
                    let link = account.as_ref().map(|_| self.linked());
                    let account = account.as_deref().zip(link.as_ref());
                    (self.events).plugin(&plugin.manifest(), title, words, node, notice, account);
                }
            }
        }
    }

    /// A move in the Desk list told to the registry, whose set follows it,
    /// and what each plugin's `on_desk` framed landed.
    fn desk_moved(&mut self, mv: &taji_plugin::DeskMove) {
        for (id, frames) in self.plugins.desk(mv) {
            self.plugin_frames(id, frames);
        }
    }

    /// The registry's set made the Desk list as it is, telling no plugin.
    fn seed_desks(&self) {
        (self.plugins).seed(self.desks.all().iter().map(|desk| desk.id.to_string()));
    }

    /// The snapshot boot off `dir`: its Desk is the list, and its pinned
    /// trading subtree the root's. Whether it loaded; this launch already
    /// subscribed to nothing, so the fresh path boots with no desk when not.
    fn boot_snapshot(&mut self, dir: &std::path::Path, chart_w: f64, chart_h: f64) -> bool {
        match crate::tree::boot_from_snapshot(dir, &self.indicator_host, chart_w, chart_h) {
            Ok((desks, tree, pinned)) => {
                self.desks = desks;
                self.seed_desks();
                log::info!(
                    "snapshot boot: {} — {}",
                    dir.display(),
                    self.desks
                        .active_id()
                        .and_then(|id| tree.describe(&format!("desk/{id}")))
                        .unwrap_or_else(|| "no chart".to_string())
                );
                self.restore_plan = None;
                // The recording's trading subtree, drawn as lines with no
                // arm behind them. Every verb stays inert — there is no
                // bridge — so they read like a venue-held row.
                if let Some(pinned) = pinned {
                    self.trading = crate::trading::TradingState::pinned(pinned);
                    if let Some((_, symbol, _)) = self.trading_target(None) {
                        self.rebuild_trading_objects(&symbol);
                    }
                }
                true
            }
            Err(e) => {
                log::warn!(
                    "snapshot boot: {} did not load ({e}) — booting with no desk",
                    dir.display()
                );
                false
            }
        }
    }

    fn start(&mut self) {
        log::info!("headless: no window; the wire is the client");

        // Apply the restored UI globals at boot. Peek the parked plan (the restore branch
        // below consumes it). `display_tz` propagation into the restored
        // engines happens in `restore_desks` — that is the ONLY
        // fan-out to every pane, and it happens only here at boot. What we
        // set here is just the app-level selection (`App::display_tz`): the
        // persisted kv reads it, while the wire's per-pane display tz reads
        // the PER-PANE `ChartEngine::display_tz`. An absent/malformed kv
        // value keeps the boot default + warns.
        if let Some(plan) = self
            .restore_plan
            .as_ref()
            .filter(|_| !self.loaded_desks.is_empty())
        {
            match plan.display_tz() {
                Some(tz) => {
                    log::info!("persist boot: restored display_tz = {}", tz_name(&tz));
                    self.display_tz = tz;
                }
                None if plan.kv.contains_key(crate::restore_plan::KV_DISPLAY_TZ) => {
                    log::warn!(
                        "persist boot: ui.display_tz {:?} is not a known timezone — keeping default {}",
                        plan.kv.get(crate::restore_plan::KV_DISPLAY_TZ),
                        tz_name(&self.display_tz)
                    );
                }
                None => {}
            }
        }

        let (chart_w, chart_h) = self.chart_viewport_dims();

        // ── The snapshot boot (`TAJI_SNAPSHOT=<dir>`) ───────────────────────
        //
        // Wins over the loaded desks: the directory names the whole
        // Desk, and its panes hold the bars the snapshot pinned. No
        // subscription is issued — a recording asks the pipeline for nothing.
        if let Some(dir) = std::env::var_os("TAJI_SNAPSHOT")
            && self.boot_snapshot(std::path::Path::new(&dir), chart_w, chart_h)
        {
            return;
        }

        // ── The restore-on-boot branch ─────────────
        //
        // Loaded desks WIN over the fresh boot. `restore_desks` rebuilds the entire
        // `Desks` from the persisted records (`from_record` family —
        // mints nothing, stamps nothing), wires per-pane Fresh subscriptions
        // through the SAME reveal gating the fresh path uses, and re-loads
        // frozen evidence panes via the frozen range-load path. Else a fresh
        // boot lays the one desk a new install opens on (a plain `desks/new`,
        // the env default); a failed snapshot lays none.
        if !self.loaded_desks.is_empty() {
            let active_id = self.restore_plan.take().and_then(|plan| plan.active_id());
            let desks = std::mem::take(&mut self.loaded_desks);
            self.restore_desks(desks, active_id, chart_w, chart_h);
        } else if std::env::var_os("TAJI_SNAPSHOT").is_none()
            && let Err(e) = self.first_desk()
        {
            let why = String::from_utf8_lossy(&e.body);
            log::warn!("boot: the first desk was not laid ({}: {why})", e.status);
        }
        self.note_unread_desks();
        self.persist_kv();
    }

    /// A note on the active Desk for each Desk the boot could not read
    /// ([`crate::desks_dir::unread`]), unless a Desk's note already says so.
    fn note_unread_desks(&mut self) {
        let unread = self.desks_root.as_deref().map(crate::desks_dir::unread);
        for text in unread.unwrap_or_default() {
            let told = (self.desks.all().iter())
                .any(|desk| desk.notes.iter().any(|note| note.text == text));
            if let Some(desk) = self.desks.active_mut().filter(|_| !told) {
                desk.notes.push(taji_pane_layout::Note {
                    at_utc: now_utc_secs(),
                    author: "desks".into(),
                    text,
                });
                crate::desks_dir::cap_notes(&mut desk.notes);
            }
        }
    }

    /// One pass of the loop: the events that woke it, then a turn; the
    /// reason the loop ends, if it does.
    fn pass(&mut self, events: &mpsc::Receiver<UserEvent>) -> Option<&'static str> {
        let mut handled = 0usize;
        match events.recv_timeout(self.wait()) {
            Ok(event) => {
                handled += 1;
                self.user_event(event);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Some("wake channel closed"),
        }
        handled += self.serve_users(USER_BURST);
        // Bounded so a burst cannot starve `turn()`; leftovers wake the next
        // `recv_timeout` at once.
        for event in events.try_iter().take(BACKGROUND_BURST) {
            self.user_event(event);
            handled += 1 + self.serve_users(USER_BURST);
        }
        let turned = Instant::now();
        self.turn();
        for line in self.loop_watch.held(Instant::now()) {
            log::warn!("{line}");
        }
        if telemetry::timing_on() {
            log::debug!(
                target: telemetry::TIMING,
                "loop events={handled} turn={:.2}",
                turned.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.quit_requested.then_some("ui/quit")
    }

    /// How long the next pass waits for an event. A user event whose marker
    /// an earlier pass took, or one past its burst, has no marker left to wake
    /// the loop.
    fn wait(&self) -> Duration {
        deadline_of(
            self.next_deadline(),
            Instant::now(),
            self.backlog.is_empty() && !self.users_pending() && !self.indicators.has_pending(),
        )
    }

    /// One pipeline message into the panes it answers and the indicator
    /// store: the unit a sliced drain never cuts.
    fn apply_message(&mut self, msg: DataMessage) {
        // A holder's message must never feed the pane path a second time.
        if self.indicators.hear(&msg) {
            return;
        }
        // Each pane listens under its own `request_id`, so a message goes
        // to the pane whose handle carries it ([`recipients`]).
        let msg_key: Option<&data::SubscriptionKey> = match &msg {
            DataMessage::AtomicLoad { key, .. }
            | DataMessage::DeepHistory { key, .. }
            | DataMessage::HistoricalExtension { key, .. }
            | DataMessage::BarUpdate { key, .. }
            | DataMessage::LivenessUpdate { key, .. }
            | DataMessage::Gaps { key, .. }
            | DataMessage::Segments { key, .. }
            | DataMessage::Partial { key, .. }
            | DataMessage::PrevClose { key, .. }
            | DataMessage::Error { key, .. } => Some(key),
            DataMessage::Rows { .. } => None,
        };

        let pane_recipients = recipients(
            self.desks.active().and_then(|desk| desk.layout.as_grid()),
            msg.request_id(),
        );
        // `msg` is consumed by the match below.
        let msg_key = msg_key.cloned();
        let loads: Vec<bool> = pane_recipients
            .iter()
            .map(|&id| {
                self.desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .and_then(|g| g.chart_pane(id))
                    .is_some_and(|p| p.atomic_load_received())
            })
            .collect();
        let bars_event = crate::indicators::Event::of_panes(&msg, &loads);
        // The provider drawing a pane's bars states what its roll trades as;
        // a store load leaves it as it was.
        let drawn = match &msg {
            DataMessage::AtomicLoad { source, .. } => source.provider(),
            DataMessage::BarUpdate { provider, .. } => Some(*provider),
            _ => None,
        };
        if drawn.is_some() {
            for pane_id in &pane_recipients {
                if let Some(read) = self.trades_as.get_mut(pane_id) {
                    read.provider = drawn;
                }
            }
        }
        // A continuous no provider serves charts the contract it trades as
        // ([`Self::poll_trades_as`]).
        if let DataMessage::Error { error, key, .. } = &msg
            && error.no_continuous()
            && let Subject::Continuous { .. } = key.symbol
        {
            for pane_id in &pane_recipients {
                let read = (self.trades_as.entry(*pane_id))
                    .or_insert_with(|| TradesAsRead::new(key.symbol.clone()));
                read.refused = true;
            }
        }

        match msg {
            DataMessage::AtomicLoad {
                bars, request_id, ..
            } => {
                self.load_refused.remove(&request_id);
                // Each pane listens under its own `request_id`, so the
                // `pane_atomic_done` short-circuit below is per pane.
                for &pane_id in &pane_recipients {
                    let pane_atomic_done = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .and_then(|g| g.chart_pane(pane_id))
                        .is_some_and(|p| p.atomic_load_received());
                    // A pane already loaded (a frozen window) keeps its bars.
                    if pane_atomic_done {
                        continue;
                    }
                    let drained_pending: Vec<taji_types::BarSnapshot> = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .and_then(|g| g.chart_pane(pane_id))
                        .map(|p| p.take_pending_bars())
                        .unwrap_or_default();
                    let bars_for_pane = bars.clone();
                    if let Some(mut engine) = chart_engine_mut(
                        self.desks
                            .active_mut()
                            .and_then(|desk| desk.layout.as_grid_mut()),
                        Some(pane_id),
                        taji_chart::DirtyReasons::DATA,
                    ) {
                        // Load store tail + anchor to its latest day.
                        // Reveal-gating (below) decides whether the
                        // skeleton dismisses now.
                        engine.set_data(bars_for_pane);
                        engine.zoom_to_latest_day();
                        reopen_forming(&mut engine, msg_key.as_ref());
                        // Replay any streaming bars that arrived before the AtomicLoad batch.
                        for snapshot in &drained_pending {
                            apply_snapshot(&mut engine, snapshot);
                        }
                    }
                    // Engine guard dropped: flip `atomic_load_received`
                    // and reveal. The primary pane with a
                    // `reveal_context` defers to the reveal block after
                    // the loop; extras have no per-pane `reveal_context`
                    // and reveal at once.
                    let needs_app_reveal_gating = self.desks.primary_chart_pane_id()
                        == Some(pane_id)
                        && self.reveal_context.is_some();
                    if let Some(p) = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .and_then(|g| g.chart_pane(pane_id))
                    {
                        p.set_atomic_load_received(true);
                        if !needs_app_reveal_gating {
                            p.set_bootstrap_state(taji_chart::PaneBootstrapState::Ready);
                        }
                    }
                }
                // Drop unused bars (when recipients was empty).
                drop(bars);
                // Reveal-gating: AtomicLoad's bars are the anchor, so a
                // still-loading primary pane reveals here.
                if self.reveal_context.is_some() {
                    // Loading: subscribed, no authoritative data yet.
                    let is_loading = self
                        .desks
                        .primary_chart_pane_id()
                        .and_then(|id| {
                            self.desks
                                .active()
                                .and_then(|desk| desk.layout.as_grid())?
                                .chart_pane(id)
                        })
                        .is_some_and(|p| {
                            p.bootstrap_state()
                                == taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad
                        });
                    if is_loading {
                        self.reveal_chart();
                    }
                }
            }
            DataMessage::HistoricalExtension { bars, .. } => {
                for &pane_id in &pane_recipients {
                    if bars.is_empty() {
                        break;
                    }
                    let bars_for_pane = bars.clone();
                    if let Some(mut engine) = chart_engine_mut(
                        self.desks
                            .active_mut()
                            .and_then(|desk| desk.layout.as_grid_mut()),
                        Some(pane_id),
                        taji_chart::DirtyReasons::DATA,
                    ) {
                        engine.merge_historical(bars_for_pane);
                    }
                }
                drop(bars);
            }
            DataMessage::DeepHistory {
                bars,
                exhausted,
                refused,
                scroll,
                more,
                key,
                request_id,
                ..
            } => {
                // A reach answers no scroll ask of the kernel's; an ask ends
                // at its last chunk.
                let ended = scroll && !more;
                if ended {
                    if self.deep_history_in_flight == Some(request_id) {
                        self.deep_history_in_flight = None;
                    }
                    if exhausted {
                        self.deep_history_exhausted.insert(key.clone());
                    }
                    if let Some(why) = refused {
                        log::warn!(target: "crate::deep_history", "refused: {why}");
                        self.deep_history_refused.insert(key, why);
                    }
                }
                let bar_count = bars.len();
                let span_h = match (bars.first(), bars.last()) {
                    (Some(first), Some(last)) => (last.time - first.time) as f64 / 3600.0,
                    _ => 0.0,
                };
                // One deep-history ask is in flight across all panes.
                for &pane_id in &pane_recipients {
                    let bars_for_pane = bars.clone();
                    if let Some(mut engine) = chart_engine_mut(
                        self.desks
                            .active_mut()
                            .and_then(|desk| desk.layout.as_grid_mut()),
                        Some(pane_id),
                        taji_chart::DirtyReasons::DATA,
                    ) {
                        // Viewport anchor is preserved — prepended bars
                        // shift x_offset left so the same bars stay on
                        // screen (no visual jump).
                        if !bars_for_pane.is_empty() {
                            engine.merge_historical(bars_for_pane);
                        }
                    }
                }
                drop(bars);
                // Record deep-history round-trip latency (trigger → merged).
                if ended && let Some(span) = self.deep_history_started_at.take() {
                    let elapsed = span.finish(&telemetry::DEEP_HISTORY_CHUNK_LATENCY);
                    log::info!(
                        target: "crate::deep_history",
                        "merged {} bars spanning {:.1}h in {}ms (exhausted={})",
                        bar_count, span_h, elapsed.as_millis(), exhausted
                    );
                }
                // A wire range waiting on this chunk is answered first, so
                // its next chunk goes out ahead of the floor's.
                self.settle_wire_range(ended);
            }
            DataMessage::BarUpdate { snapshots, .. } => {
                // Each recipient pane reads its own `atomic_load_received`:
                // one may buffer before its load while another streams.
                for &pane_id in &pane_recipients {
                    let pane_atomic_done = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .and_then(|g| g.chart_pane(pane_id))
                        .is_some_and(|p| p.atomic_load_received());
                    if !pane_atomic_done {
                        // Buffer streaming bars until AtomicLoad arrives.
                        if let Some(p) = self
                            .desks
                            .active()
                            .and_then(|desk| desk.layout.as_grid())
                            .and_then(|g| g.chart_pane(pane_id))
                        {
                            p.extend_pending_bars(snapshots.clone());
                        }
                        continue;
                    }
                    // Multi-snapshot envelopes (intraday aggregator's
                    // `[close_old, open_new]` on period boundaries) apply
                    // atomically as one message — a sliced drain serves
                    // reads only between whole messages, never inside one.
                    //
                    // A REVEALED pane routes the envelope's net-new bars
                    // through `edge_follow_advance` once per envelope: a
                    // bar past the visible right edge re-anchors a
                    // following viewport; within-window appends move
                    // nothing. Before reveal: no advance call.
                    let pane_revealed = self
                        .desks
                        .active()
                        .and_then(|desk| desk.layout.as_grid())
                        .and_then(|g| g.chart_pane(pane_id))
                        .is_some_and(|p| {
                            p.bootstrap_state() == taji_chart::PaneBootstrapState::Ready
                        });
                    if let Some(mut engine) = chart_engine_mut(
                        self.desks
                            .active_mut()
                            .and_then(|desk| desk.layout.as_grid_mut()),
                        Some(pane_id),
                        taji_chart::DirtyReasons::DATA,
                    ) {
                        let bars_before = engine.bars().len();
                        for snapshot in &snapshots {
                            apply_snapshot(&mut engine, snapshot);
                        }
                        if pane_revealed {
                            engine.edge_follow_advance(bars_before);
                        }
                    }
                }
            }
            DataMessage::Error {
                error, request_id, ..
            } => {
                let message = taji_trading::hub::reason(&error);
                if data::no_source(&error) {
                    log::info!(target: "taji", "pipeline: {message}");
                } else {
                    log::error!(target: "taji", "pipeline error: {message}");
                }
                if !pane_recipients.is_empty() {
                    let held: HashSet<u64> = (self.desks.active())
                        .and_then(|desk| desk.layout.as_grid())
                        .into_iter()
                        .flat_map(PaneLayout::panes_iter)
                        .filter_map(|(_, pane)| {
                            let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                            chart.pipeline_request_id()
                        })
                        .collect();
                    self.load_refused.retain(|id, _| held.contains(id));
                    self.load_refused.insert(request_id, message.to_string());
                }
                // The subscribe failed. Drop the pending span timer (we never
                // revealed; a sample would be misleading) and force a reveal
                // so the user isn't stuck on the skeleton.
                self.time_to_drawable_pending = None;
                self.reveal_chart();
            }
            // Nothing here for the in-process chart to apply.
            DataMessage::LivenessUpdate { .. }
            | DataMessage::Gaps { .. }
            | DataMessage::Segments { .. }
            | DataMessage::Partial { .. }
            | DataMessage::PrevClose { .. }
            | DataMessage::Rows { .. } => {}
        }
        // A pane still buffering live bars has not applied them; its load
        // recomputes.
        if let (Some(event), Some(key)) = (bars_event, msg_key.as_ref()) {
            let layout = self.desks.active().and_then(|desk| desk.layout.as_grid());
            let engines = live_loaded_on(layout, key, |id, b| {
                self.pane_key(None, id, &b.symbol, b.timeframe)
            });
            if let Some(engine) = crate::indicators::earliest(engines.iter().map(|e| &**e)) {
                self.indicators
                    .event(key, &event, engine.bars(), !engine.last_bar_is_closed());
            }
        }
    }

    /// The pipeline's messages taken in and applied whole, in slices between
    /// which the user lane is served; stopped at [`TURN_BUDGET`] or a quit,
    /// the rest carried in `backlog` to the next turn.
    fn drain(&mut self, timing: &mut telemetry::TurnTiming) {
        let started = Instant::now();
        self.intake(timing);
        let (mut slice, mut n) = (Instant::now(), 0usize);
        while let Some(msg) = self.backlog.pop_front() {
            let (kind, history) = (message_kind(&msg), is_history(&msg));
            let at = Instant::now();
            self.step(kind, |app| app.apply_message(msg));
            timing.drained(kind, at.elapsed());
            n += 1;
            if slice_ends(history, n, slice.elapsed()) {
                self.intake(timing);
                self.serve_users(USER_BURST);
                (slice, n) = (Instant::now(), 0);
                if self.quit_requested {
                    break;
                }
            }
            if started.elapsed() >= TURN_BUDGET {
                break;
            }
        }
        timing.carried = self.backlog.len();
        timing.drain_ms = started.elapsed().as_secs_f64() * 1000.0;
    }

    /// Each view a Desk keeps current ([`crate::stock_panes::named`]), run
    /// again under its id once a close has passed its last compute (Evidence7).
    fn keep_current(&mut self) {
        let due = (self.studies).due_on(
            self.desks.all(),
            |id| self.native.desk_dir(id),
            now_utc_secs(),
        );
        for (desk, view) in due {
            match self.setup(desk) {
                Ok(setup) => self.studies.refresh(setup, view),
                Err(refused) => log::warn!("kept {view:?}: {refused:?}"),
            }
        }
    }

    /// End every Desk's answers last focused a day ago or more.
    fn sweep_answers(&mut self) {
        let now = now_utc_secs();
        let ids: Vec<DeskId> = self.desks.all().iter().map(|d| d.id).collect();
        for id in ids {
            let ended = (self.desks.get_mut(id)).map_or_else(Vec::new, |d| d.sweep(now));
            if !ended.is_empty() {
                self.answers_ended(ended);
                self.changed(&format!("desk/{id}/layout"));
            }
        }
        self.dismiss_ended();
    }

    /// The id of the draft (`written::provisional`) whose pane `kind` is.
    fn drafted(&self, kind: &taji_pane_layout::PaneKindRecord) -> Option<String> {
        let taji_pane_layout::PaneKindRecord::Plugin(word) = kind else {
            return None;
        };
        let (id, _) = word.split_once('.')?;
        self.plugins.draft(id).map(|_| id.to_string())
    }

    /// `ended`, answers gone from their Desk however they went: the view and
    /// what the agent knew of each are dropped, and a draft none of the answers
    /// left shows is dismissed.
    fn answers_ended(&mut self, ended: impl IntoIterator<Item = taji_pane_layout::Answer>) {
        for answer in ended {
            self.agent_props
                .retain(|(_, pane), _| *pane != answer.pane_id);
            let held = (self.desks.all().iter())
                .find(|desk| desk.pane_views.contains_key(&answer.pane_id))
                .map(|desk| desk.id);
            if let Some(desk) = held.and_then(|id| self.desks.get_mut(id)) {
                desk.pane_views.remove(&answer.pane_id);
            }
            self.ended_drafts.extend(self.drafted(&answer.kind));
        }
        self.dismiss_ended();
    }

    /// Dismiss each of `ended_drafts` no answer shows; one whose Keep is being
    /// checked waits for the next sweep, where it is kept or dismissed.
    fn dismiss_ended(&mut self) {
        for id in std::mem::take(&mut self.ended_drafts) {
            let mut answers = self.desks.all().iter().flat_map(|desk| &desk.answers);
            if answers.any(|one| self.drafted(&one.kind).as_ref() == Some(&id))
                || self.plugins.draft(&id).is_none()
            {
                continue;
            }
            if self.installed.dismiss(&id).is_err() {
                self.ended_drafts.insert(id);
            }
        }
    }

    /// `id`'s draft dismissed, and every answer showing it ended.
    ///
    /// # Errors
    /// [`crate::install::Installed::dismiss`]'s.
    fn dismiss_draft(&mut self, id: &str) -> Result<(), crate::wire::Reply> {
        let shows = |kind: &taji_pane_layout::PaneKindRecord| match kind {
            taji_pane_layout::PaneKindRecord::Plugin(word) => {
                word.split_once('.').is_some_and(|(of, _)| of == id)
            }
            _ => false,
        };
        self.installed.dismiss(id)?;
        let desks: Vec<DeskId> = self.desks.all().iter().map(|d| d.id).collect();
        for desk in desks {
            let ended = self.desks.get_mut(desk).is_some_and(|row| {
                let held = row.answers.len();
                row.answers.retain(|answer| {
                    let ends = shows(&answer.kind);
                    if ends {
                        row.pane_views.remove(&answer.pane_id);
                    }
                    !ends
                });
                row.answers.len() < held
            });
            if ended {
                self.changed(&format!("desk/{desk}/layout"));
            }
        }
        Ok(())
    }

    /// The sweep of unused written plugins due at `now`
    /// ([`crate::written::reaper`]), while the loop is quiet and keeps its
    /// Desks: a boot that keeps none (S1) cannot tell what is unused.
    fn sweep_written(
        &mut self,
        now: std::time::SystemTime,
    ) -> Option<crate::written::reaper::Sweep> {
        let desks = self.desks_root.clone()?;
        let quiet = self.backlog.is_empty() && !self.users_pending();
        if !self.reaper.due(now, quiet) {
            return None;
        }
        let named = self.named();
        Some((self.reaper).sweep(self.installed.clone(), desks, named, now))
    }

    /// The text of what the loop holds that may name a written plugin.
    fn named(&self) -> String {
        let mut text = String::new();
        for desk in self.desks.all() {
            let kept = taji_pane_layout::persist::capture(desk);
            text += &serde_json::to_string(&kept).expect("a Desk serializes");
            for run in self.studies.list(desk.id, None).0 {
                if run.state == crate::study::runs::RunState::Running {
                    text += &serde_json::to_string(&run).expect("a study serializes");
                }
            }
        }
        for model in self.trading.models() {
            let read = self.agents.proposed(model.account()).origin;
            text += &format!("{:?}{read:?}", model.draft());
        }
        text
    }

    /// `run`, one step of a turn, named `name` to the loop's watch.
    fn step<R>(&mut self, name: &'static str, run: impl FnOnce(&mut Self) -> R) -> R {
        self.loop_watch.enter(name, None, Instant::now());
        let ran = run(self);
        self.loop_watch.leave(Instant::now());
        ran
    }

    /// What the pipeline sent since the last intake onto `backlog`, a forming
    /// bar over its own last forming tick ([`data::conflate_into`]).
    fn intake(&mut self, timing: &mut telemetry::TurnTiming) {
        let backlog = &mut self.backlog;
        self.pipeline.intake(|msg| {
            if data::conflate_into(backlog, msg) {
                timing.conflated += 1;
            }
        });
    }

    /// Up to `burst` user-lane events in the order posted; how many.
    fn serve_users(&mut self, burst: usize) -> usize {
        let mut served = 0;
        while served < burst
            && let Ok(event) = self.users.try_recv()
        {
            self.asked.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            served += 1;
            self.user_event(event);
        }
        served
    }

    /// Whether a user event is posted and not yet served.
    fn users_pending(&self) -> bool {
        self.asked.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    fn turn(&mut self) {
        let started = Instant::now();
        let mut timing = telemetry::TurnTiming::default();
        self.drain(&mut timing);

        // There is no frame to run the observation reconcilers: a turn that
        // emptied the backlog runs them, else one a frame, never one a slice.
        if self.backlog.is_empty() || self.last_reconcile.elapsed() >= telemetry::FRAME {
            self.serve_users(USER_BURST);
            self.last_reconcile = Instant::now();
            self.reconcile_observations();
            self.reconcile("push_indicators", Self::push_indicators);
            self.reconcile("requote_drafts", Self::requote_drafts);
            timing.reconcile_ms = self.last_reconcile.elapsed().as_secs_f64() * 1000.0;
        }

        // The loop wakes by the next persist or poll deadline
        // (`next_deadline`).
        let now = Instant::now();
        if crate::persist_capture::is_poll_due(self.last_poll, now) {
            self.last_poll = now;
            self.serve_users(USER_BURST);
            self.step("previews", |app| {
                let due = app.previews.due(now);
                let _ = app.revert_previews(due);
            });
            self.step("sweep_answers", Self::sweep_answers);
            self.step("keep_current", Self::keep_current);
            self.step("watches", Self::poll_watches);
            self.step("trades_as", Self::poll_trades_as);
            self.step("sweep_written", |app| {
                if let Some(sweep) = app.sweep_written(taji_types::clock::system_now()) {
                    app.tokio_handle.spawn_blocking(move || sweep.run());
                }
            });
            self.step("recorder", Self::poll_recorder);
            self.step("stale_series", Self::rebind_stale_series);
            timing.poll_ms = now.elapsed().as_secs_f64() * 1000.0;
        }
        self.serve_users(USER_BURST);
        // Capture-compare-write: capture the live stack + globals on this
        // (main) thread, compare against what was last written, write only
        // what changed. Idle ⇒ zero writes.
        let at = Instant::now();
        if self.step("persist", |app| app.persist_step(now)) {
            timing.persist_ms = at.elapsed().as_secs_f64() * 1000.0;
        }

        let prefetch = Instant::now();
        self.step("prefetch", Self::prefetch_older);
        timing.prefetch_ms = prefetch.elapsed().as_secs_f64() * 1000.0;
        timing.turn_ms = started.elapsed().as_secs_f64() * 1000.0;
        timing.log(&mut self.over_budget_turns);
    }

    /// The recorder's own look at what to record ([`crate::recorder::Recorder::poll`]).
    fn poll_recorder(&mut self) {
        let state = taji_persist::state_dir();
        let off = crate::wire::settings::recorder_off(&state);
        let tape = crate::wire::settings::tape(&state);
        self.recorder.poll(
            taji_types::clock::now(),
            off,
            &tape,
            || {
                crate::recorder::Ask::of(
                    self.desks.all(),
                    self.trading.models(),
                    self.plugins.recorded(),
                    &self.plugins.enabled_manifests(),
                    off,
                    tape.clone(),
                    |desk, id| {
                        let dir = self.native.desk_dir(desk)?;
                        crate::study::runs::spec(&dir, id)
                    },
                )
            },
            &(self.trading.plane() as std::sync::Arc<dyn taji_trading::hub::HistoryPlane>),
            &taji_trading::hub::store::Store::open(),
            &self.tokio_handle,
        );
    }

    /// Deep-history prefetch trigger ([`older_wanted`]), one ask in flight at
    /// most (a chart's reach and scroll-back chunks are never read twice).
    fn prefetch_older(&mut self) {
        if !self.scrolling()
            && let Some((key, asker, count, seen)) = self.older_ask()
        {
            self.pipeline
                .load_deep_history(&key, asker, None, count, Some(seen));
            self.deep_history_in_flight = Some(asker);
            self.deep_history_started_at = Some(telemetry::ManualSpanTimer::start());
            log::debug!(target: "crate::deep_history", "triggered {count} bars of {key:?}");
        }
    }

    /// The first active-Desk chart wanting older history ([`Self::older_read`]).
    fn older_ask(&self) -> Option<(data::SubscriptionKey, u64, usize, i64)> {
        let grid = self.desks.active()?.layout.as_grid()?;
        grid.panes_iter().find_map(|(id, _)| self.older_read(id))
    }

    /// The older history `pane` of the active Desk wants once loaded, while its
    /// own has not ended: its floor's ([`floor_wanted`]), else its view's
    /// ([`older_wanted`]); its series, its request id, the count, its oldest bar.
    fn older_read(&self, pane: PaneId) -> Option<(data::SubscriptionKey, u64, usize, i64)> {
        let grid = self.desks.active()?.layout.as_grid()?;
        let chart = (grid.chart_pane(pane)).filter(|chart| chart.atomic_load_received())?;
        let asker = chart.pipeline_request_id()?;
        let binding = chart.binding();
        let key = self.pane_key(None, pane, &binding.symbol, binding.timeframe);
        if self.history_ended(&key) {
            return None;
        }
        let engine = chart.engine_ref();
        let seen = engine.bars().first()?.time;
        let count = floor_wanted(chart, &engine)
            .or_else(|| older_wanted(&engine, binding.timeframe, self.shown_of(None, pane)))?;
        Some((key, asker, count, seen))
    }

    /// Whether a scroll ask is in flight: a pane, on any Desk, still holds the
    /// subscription it was sent on. A pane closed or loaded afresh before its
    /// answer, which then goes nowhere, leaves none.
    fn scrolling(&self) -> bool {
        self.deep_history_in_flight.is_some_and(|asked| {
            (self.desks.all().iter())
                .any(|desk| !recipients(desk.layout.as_grid(), Some(asked)).is_empty())
        })
    }

    /// [`crate::tree::ChartView::loading`] of `pane` of the active Desk.
    fn loading(&self, pane: PaneId) -> bool {
        let Some(chart) = (self.desks.active())
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|grid| grid.chart_pane(pane))
        else {
            return false;
        };
        (!chart.atomic_load_received() && self.load_refused(pane).is_none())
            || (chart.pipeline_request_id())
                .is_some_and(|id| self.deep_history_in_flight == Some(id))
            || self.older_read(pane).is_some()
    }

    /// [`crate::tree::ChartView::error`] of `pane` of the active Desk.
    fn load_refused(&self, pane: PaneId) -> Option<&str> {
        let chart = (self.desks.active())
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|grid| grid.chart_pane(pane))?;
        match chart.pipeline_request_id() {
            Some(id) => self.load_refused.get(&id).map(String::as_str),
            None => (self.frozen_refused.get(&pane))
                .filter(|(asked, _)| asked == chart.binding())
                .map(|(_, why)| why.as_str()),
        }
    }

    /// Whether `key`'s history answered its end or a refusal.
    fn history_ended(&self, key: &data::SubscriptionKey) -> bool {
        self.deep_history_exhausted.contains(key) || self.deep_history_refused.contains_key(key)
    }

    /// The loop sleeps until the earlier of the persist and poll deadlines,
    /// so a change followed by idleness is saved, and a watch is polled,
    /// within its interval.
    fn next_deadline(&self) -> Instant {
        (self.last_persist + crate::persist_capture::PERSIST_INTERVAL)
            .min(self.last_poll + crate::persist_capture::POLL_INTERVAL)
    }

    /// The loop's last call once `ui/quit` is answered: every Desk and the
    /// kept globals written ([`Self::persist_quit_flush`]), every strategy
    /// lane parked (its deadline the most this waits), then every process
    /// plugin's process stopped.
    fn stop(&mut self) {
        log::info!("persist: app exiting — final flush");
        self.persist_quit_flush();
        crate::behind::flush();
        self.record_snapshot();
        let parking = self.trading.quit(&self.tokio_handle);
        self.tokio_handle.block_on(parking.wait());
        self.tokio_handle.block_on(self.trading.stop_children());
        self.tokio_handle.block_on(self.plugins.stop());
        // What the wire set while the rest stopped.
        crate::behind::flush();
    }
}

impl App {
    /// The reconcilers that observe app state, in one list so there is never a
    /// second one: each compares what it last saw against what is true now and
    /// acts on the difference. `turn` runs them once its backlog empties, or
    /// once a frame while it carries one.
    fn reconcile_observations(&mut self) {
        // Size every Desk's layout to the headless viewport. Idempotent on no-change,
        // so this pass costs nothing once every Desk's layout is sized — and a
        // Desk born later is sized on the next one.
        self.reconcile("resize", |app| {
            let _ = app
                .desks
                .on_window_resized(crate::boot::headless_viewport());
        });
        if let (Some(setup), true) = self.reconcile("indicators", Self::refresh_headless_indicators)
        {
            telemetry::timing_line(&format!(
                "reconcile indicators split setup:{:.2},{}",
                setup.as_secs_f64() * 1000.0,
                self.indicators.split()
            ));
        }
        // The model owns no feed: this is the app handing it the same last-bar
        // close the ticket reads as spot, once per pass, for every pane the
        // active Desk shows.
        self.reconcile("mark_panes", |app| app.mark_panes());

        // The receipt's linger is the one thing on the chart that expires on a
        // clock. `TradingState::rebuild` is what takes the chip off, so ask for
        // one the pass its two seconds are up.
        self.reconcile("echo", |app| {
            if app.trading.expire_echo()
                && let Some((_, symbol, _)) = app.trading_target(None)
            {
                app.rebuild_trading_objects(&symbol);
            }
        });
    }

    /// The reconciler `name` run as a [`Self::step`]: what it answered, and
    /// whether it wrote a line ([`Self::reconciled`]).
    fn reconcile<R>(&mut self, name: &'static str, run: impl FnOnce(&mut Self) -> R) -> (R, bool) {
        let at = telemetry::timing_on().then(Instant::now);
        let ran = self.step(name, run);
        let wrote = self.reconciled(name, at);
        (ran, wrote)
    }

    /// `name`'s [`telemetry::TIMING`] line when the reconciler begun `at`
    /// took at least [`telemetry::RECONCILER_LINE`] (so a zero threshold
    /// writes every line, even one the clock reads as 0), with what the
    /// active Desk's charts hold, and whether it wrote one. Untimed, `at` is
    /// `None`: nothing reads the clock.
    fn reconciled(&self, name: &str, at: Option<Instant>) -> bool {
        let Some(took) = at.map(|at| at.elapsed()) else {
            return false;
        };
        if took < telemetry::reconciler_over() {
            return false;
        }
        let charts = self
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .into_iter()
            .flat_map(PaneLayout::panes_iter)
            .filter_map(|(_, pane)| pane.as_any().downcast_ref::<taji_chart::ChartPane>());
        let mut load = telemetry::ChartLoad::default();
        for chart in charts {
            let engine = chart.engine_ref();
            load.panes += 1;
            load.bars += engine.bars().len();
            load.indicators += engine
                .chart_objects()
                .objects
                .values()
                .filter(|obj| {
                    obj.as_any()
                        .downcast_ref::<taji_indicators_host::IndicatorBinding>()
                        .is_some()
                })
                .count();
        }
        telemetry::timing_line(&telemetry::reconciler_line(name, took, load));
        true
    }

    /// Warm every indicator's series: nothing else computes it, and without
    /// this `read` answers `0 pts` forever. Once per
    /// pass over the active Desk's chart panes, none when it has no grid
    /// ([`crate::indicators::Store::pass`]). Timed, how long it took to
    /// gather what the pass reads, the pass's own split on the Store.
    fn refresh_headless_indicators(&mut self) -> Option<Duration> {
        let at = telemetry::timing_on().then(Instant::now);
        let grid = self.desks.active().and_then(|desk| desk.layout.as_grid());
        let charts: Vec<_> = grid
            .into_iter()
            .flat_map(PaneLayout::panes_iter)
            .filter_map(|(id, pane)| {
                let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                let binding = chart.binding();
                let key = self.pane_key(None, id, &binding.symbol, binding.timeframe);
                let live = chart.pipeline_request_id().is_some();
                Some((id, key, chart.engine_ref(), live))
            })
            .collect();
        let panes: Vec<_> = charts
            .iter()
            .map(|(id, key, engine, live)| crate::indicators::Pane {
                id: *id,
                series: key.clone(),
                engine,
                live: *live,
            })
            .collect();
        let active = self.desks.active_id();
        let columns: Vec<_> = active
            .and_then(|id| self.series.get(&id))
            .into_iter()
            .flatten()
            .map(|(record, bound)| crate::indicators::Column {
                pane: record.pane_id,
                id: record.id,
                dataset: record.dataset.clone(),
                dataset_id: bound.dataset_id.clone(),
                name: crate::tree::series_name(record),
                column: record.column.clone(),
                released: bound.released.clone(),
            })
            .collect();
        let watched = self
            .desks
            .all()
            .iter()
            .flat_map(|desk| crate::watches::watched(desk.id, &desk.watches))
            .collect();
        self.indicators.set_watched(watched);
        let bindings = self
            .desks
            .all()
            .iter()
            .map(|desk| (desk.id, self.desk_bindings(desk)))
            .collect();
        self.indicators.set_bindings(bindings);
        self.indicators.set_desk(active);
        let untimed = (self.desks.active().into_iter())
            .flat_map(|desk| &desk.pane_views)
            .filter(|(_, view)| !time_based(view.style))
            .map(|(id, _)| *id)
            .collect();
        self.indicators.set_untimed(untimed);
        let setup = at.map(|at| at.elapsed());
        self.indicators.pass(&panes, &columns, Instant::now());
        setup
    }

    /// Every indicator binding on `desk`'s charts, shown or not, on its
    /// pane's series.
    fn desk_bindings(&self, desk: &taji_pane_layout::Desk) -> Vec<crate::indicators::DeskBinding> {
        let grid = desk.layout.as_grid();
        grid.into_iter()
            .flat_map(PaneLayout::panes_iter)
            .filter_map(|(id, pane)| {
                let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
                let binding = chart.binding();
                let series = self.pane_key(Some(desk.id), id, &binding.symbol, binding.timeframe);
                Some((chart, series))
            })
            .flat_map(|(chart, series)| {
                chart
                    .engine_ref()
                    .chart_objects()
                    .objects
                    .values()
                    .filter_map(|o| {
                        o.as_any()
                            .downcast_ref::<taji_indicators_host::IndicatorBinding>()
                    })
                    .map(|b| crate::indicators::DeskBinding {
                        id: b.id,
                        series: series.clone(),
                        definition: b.definition.clone(),
                        params: b.params.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// This turn's indicator changes to the sockets' streams.
    fn push_indicators(&mut self) {
        let desks = &self.desks;
        let active = desks.active_id();
        self.indicator_sinks.push(&mut self.indicators, |chart| {
            match chart_pane_of(desks, chart) {
                Some((desk, pane)) => Some((Some(desk) == active).then_some(pane)),
                // The window keeps its charts mounted: relisted on its return, it is sent whole.
                None => put_away(desks, chart).then_some(None),
            }
        });
    }

    /// The directory `indicators/write` stores into, made now if it has none.
    fn indicators_dir(&mut self, desk: DeskId) -> Result<std::path::PathBuf, crate::wire::Reply> {
        self.seated(desk)?;
        self.desk_dir(desk).ok_or_else(|| {
            crate::wire::Reply::refusal(Code::Stateless, "the kernel holds no state directory")
        })
    }

    /// `indicators/write`: `passed`, the compile and check, on a blocking
    /// thread, the turn free meanwhile; [`Self::indicator_landed`] stores
    /// what passed and answers.
    fn indicator_write_by(
        &mut self,
        desk: DeskId,
        name: String,
        source: String,
        note: String,
        passed: impl FnOnce(&str) -> Result<(Scratch, Manifest, Report), crate::wire::Reply>
        + Send
        + 'static,
    ) -> crate::wire::Reply {
        if let Err(refused) = self.indicators_dir(desk) {
            return refused;
        }
        let (answer, pending) = mpsc::sync_channel(1);
        let proxy = self.wake.clone();
        self.tokio_handle.spawn_blocking(move || {
            let passed = passed(&source);
            let _ = proxy.send_event(UserEvent::IndicatorChecked {
                desk,
                name,
                source,
                note,
                passed,
                answer,
            });
        });
        crate::wire::Reply::later(pending)
    }

    /// A write's compile and check, stored on the turn in the order writes
    /// land, then answered. The answer leaves inside `user_event`, before the
    /// loop's `turn` runs the indicator pass, so a stored version is passed
    /// and pushed here: the next `get/indicators` reads it.
    fn indicator_landed(
        &mut self,
        desk: DeskId,
        name: &str,
        source: &str,
        note: &str,
        passed: Result<(Scratch, Manifest, Report), crate::wire::Reply>,
        answer: &mpsc::SyncSender<crate::wire::Reply>,
    ) {
        let stored = self.indicators_dir(desk).and_then(|path| {
            crate::customs::store(
                &self.indicator_host.customs,
                desk,
                &path,
                name,
                source,
                note,
                passed?,
            )
        });
        let reply = match stored {
            Ok((written, moved)) => {
                if moved {
                    self.custom_moved();
                }
                self.changed(&format!("desk/{desk}/indicators/{name}/versions"));
                crate::wire::Reply::of(200, &written)
            }
            Err(refused) => refused,
        };
        let _ = answer.send(reply);
    }

    /// What a custom's bare name runs moved: the indicator pass before the
    /// answer, so the next `get/indicators` reads it.
    fn custom_moved(&mut self) {
        self.refresh_headless_indicators();
        self.push_indicators();
    }

    /// `GET /get/indicators?chart=&binding=&from=&to=`: one binding's rows,
    /// one Arrow IPC stream of one batch, in the `indicators` stream's schema.
    /// A Desk custom's binding is [`crate::wire::Reply::served`].
    fn get_indicators(&self, query: &str) -> crate::wire::Reply {
        use crate::wire::Reply;
        let word = |key| crate::tree::word(query, key).map(taji_trading::unescape);
        let (Some(chart), Some(binding)) = (word("chart"), word("binding")) else {
            return Reply::refusal(Code::BadAsk, "chart and binding are required");
        };
        let (Some(from), Some(to)) = (
            crate::tree::bound(query, "from"),
            crate::tree::bound(query, "to"),
        ) else {
            return Reply::refusal(Code::BadAsk, "from and to are UTC seconds or RFC 3339");
        };
        let Some((desk, pane)) = chart_pane_of(&self.desks, &chart) else {
            return Reply::refusal(Code::NotListed, format!("no chart {chart}"));
        };
        let id = uuid::Uuid::parse_str(&binding)
            .ok()
            .map(taji_chart_objects::ObjectId);
        let read = id
            .filter(|_| Some(desk) == self.desks.active_id())
            .filter(|id| self.indicators.lists(pane, *id))
            .and_then(|id| Some((id, self.indicators.read(id)?)));
        match read {
            Some((id, read)) => Reply {
                status: 200,
                content_type: crate::wire::data::ARROW,
                body: read.ipc(id, from, to),
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            }
            .serving(desk, read.look.yours.then(|| read.look.definition.clone())),
            None => Reply::refusal(
                Code::NoBinding,
                format!("{chart} streams no binding {binding}"),
            ),
        }
    }
}

// ── A Desk founded, and Desks restored ─────────────────
impl App {
    /// [`default_indicator`] on a fresh pane, through the wire's
    /// `add_indicator` apply.
    fn bind_default_indicator(&mut self, desk_id: DeskId, pane_id: PaneId) {
        let Some(command) = default_indicator(&self.indicator_host, pane_id) else {
            return;
        };
        if let Err(e) = self.apply_chart_command(desk_id, None, None, command) {
            log::warn!("pane {pane_id}: the default indicator did not bind: {e:?}");
        }
    }

    /// Chart-viewport pixel dims (width, height) a new [`ChartEngine`] is
    /// sized to: nothing draws it, so the headless viewport.
    fn chart_viewport_dims(&self) -> (f64, f64) {
        (crate::boot::HEADLESS_CHART_W, crate::boot::HEADLESS_CHART_H)
    }

    /// `desks/new`, and the one Desk a fresh boot lays (`name` `None`):
    /// `founded`'s recipe checked whole, then, unless `dry`, built in
    /// [`crate::recipe::built`]'s order: the Desk made in memory, its
    /// directory written ([`Self::write_built`]), the Desk seated below the
    /// active one as boot seats a stored one and switched to, its tools run
    /// once ([`crate::study::runs::Runs::first`]). `turn` feeds the active
    /// Desk's panes only, so the one left releases its subscriptions.
    fn found_desk(
        &mut self,
        name: Option<String>,
        instructions: Option<String>,
        founded: crate::wire::Founded,
        dry: bool,
    ) -> Result<crate::wire::DeskFounded, crate::wire::Reply> {
        let founding = self.founding(name, instructions, founded, dry)?;
        let checked = founding.check(crate::recipe::check);
        self.founded(founding, checked)
    }

    /// The Desk a fresh boot lays: a plain one listing [`FIRST_WATCHLIST`].
    fn first_desk(&mut self) -> Result<(), crate::wire::Reply> {
        let founded = self.found_desk(None, None, crate::wire::Founded::Plain, false)?;
        let Some(desk) = founded.desk.and_then(|id| id.parse::<DeskId>().ok()) else {
            return Ok(());
        };
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        for symbol in FIRST_WATCHLIST {
            let edit = crate::watchlist::Edit::Add {
                row: crate::watchlist::listed(symbol)?,
                at: None,
                list: None,
            };
            crate::watchlist::apply(&mut row.watchlist, &mut row.watchlists, edit)?;
        }
        self.changed(&format!("desk/{desk}/watchlist"));
        Ok(())
    }

    /// `desks/new` as [`Self::found_desk`], its recipe's check (each custom
    /// compiled and checked) on a blocking thread, the turn free meanwhile;
    /// [`Self::founded`] builds the Desk where it lands and answers.
    fn new_desk_by(
        &mut self,
        name: String,
        instructions: Option<String>,
        founded: crate::wire::Founded,
        dry: bool,
        check: impl FnOnce(
            &crate::recipe::Recipe,
            &crate::recipe::Ground,
        ) -> Result<crate::recipe::Checked, Vec<crate::recipe::Refusal>>
        + Send
        + 'static,
    ) -> crate::wire::Reply {
        let founding = match self.founding(Some(name), instructions, founded, dry) {
            Ok(founding) => founding,
            Err(refused) => return refused,
        };
        let (answer, pending) = mpsc::sync_channel(1);
        let proxy = self.wake.clone();
        self.tokio_handle.spawn_blocking(move || {
            let checked = founding.check(check);
            let _ = proxy.send_event(UserEvent::RecipeChecked {
                founding: Box::new(founding),
                checked,
                answer,
            });
        });
        crate::wire::Reply::later(pending)
    }

    /// What `desks/new`'s recipe is checked against, taken on the turn.
    fn founding(
        &self,
        name: Option<String>,
        instructions: Option<String>,
        founded: crate::wire::Founded,
        dry: bool,
    ) -> Result<Founding, crate::wire::Reply> {
        use crate::wire::Founded;
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let plain = matches!(founded, Founded::Plain);
        let (recipe, played) = match founded {
            Founded::Plain => (trading(&self.indicator_host), None),
            Founded::Recipe(recipe) => (*recipe, None),
            Founded::Playbook { id, desk, params } => {
                let dir = match desk {
                    Some(desk) => {
                        self.seated(desk)?;
                        self.native.desk_dir(desk)
                    }
                    None => None,
                };
                let (recipe, question, assumed) =
                    crate::playbooks::founding(dir.as_deref(), &id, &params, now)?;
                (recipe, Some((question, assumed)))
            }
        };
        let chart = new_desk_binding(self.desks.active());
        Ok(Founding {
            name,
            instructions,
            recipe,
            played,
            plain,
            dry,
            world: crate::plugin::readiness::World::now(&self.plugins),
            host: self.indicator_host.clone(),
            chart: (chart.symbol, chart.timeframe),
            settings: self.settings,
            now,
        })
    }

    /// `founding`'s recipe as `checked`, built unless `dry` (see
    /// [`Self::found_desk`]).
    fn founded(
        &mut self,
        founding: Founding,
        checked: Result<crate::recipe::Checked, Vec<crate::recipe::Refusal>>,
    ) -> Result<crate::wire::DeskFounded, crate::wire::Reply> {
        use crate::recipe::{ItemKind, State, Tool};
        use crate::wire::{DeskFounded, Reply};
        let Founding {
            name,
            instructions,
            played,
            plain,
            dry,
            world,
            now,
            ..
        } = founding;
        let mut checked = checked.map_err(bad_recipe)?;
        let items = crate::recipe::plan(&checked, &world);
        if dry {
            return Ok(DeskFounded {
                desk: None,
                path: None,
                text: Some(crate::recipe::text(&items)),
                items,
                recipe: Some(checked.recipe),
            });
        }
        // Decision 6: a pane nobody holds is built, drawing "Not built".
        let unbuilt: Vec<(String, String)> = (items.iter())
            .filter(|item| item.state == State::NotBuilt && item.kind != ItemKind::Pane)
            .map(|item| (item.path.clone(), item.sentence.clone()))
            .collect();
        if !unbuilt.is_empty() {
            return Err(bad_recipe(unbuilt));
        }
        let root = self.desks_root.clone();
        if root.is_none() && !plain {
            return Err(Reply::refusal(
                Code::Stateless,
                "the kernel holds no state directory, where a recipe's tools and customs are kept",
            ));
        }
        let crate::recipe::Built {
            meta,
            record,
            tools,
        } = crate::recipe::built(&checked, name, now, || self.desks.mint_pane_id());
        let id = meta.id;
        let (chart_w, chart_h) = self.chart_viewport_dims();
        let (panes, _) = restored_panes(id, &record.panes, chart_w, chart_h, &self.display_tz);
        let host = &self.indicator_host;
        let mut rebind = |rec: &taji_pane_layout::IndicatorRecord| rebind_indicator(host, id, rec);
        let desk = taji_pane_layout::Desk::from_record(meta, &record, panes, &mut rebind)
            .map_err(|e| Reply::refusal(Code::Restore, e))?;
        let path = match &root {
            Some(root) => Some(self.write_built(
                root,
                &desk,
                &checked,
                &tools,
                played.as_ref(),
                instructions.as_deref(),
                now,
            )?),
            None => None,
        };
        let customs = checked.recipe.customs.iter();
        for (custom, scratch) in customs.zip(std::mem::take(&mut checked.compiled)) {
            scratch.keep(&custom.source);
        }
        self.release_subscriptions();
        self.desks.add(desk);
        if let Some(path) = &path {
            self.native.desk_made(id, path.clone());
            let _ = self.studies.shelf(path);
            self.make_records(&[id]);
        }
        self.desk_moved(&taji_plugin::DeskMove::Made(id.to_string()));
        self.resubscribe_chart_panes();
        if !tools.is_empty() {
            let setup = self.setup(id)?;
            self.studies
                .first(setup, tools.iter().map(Tool::kept).collect());
        }
        // The reply leaves before the loop's indicator pass, so the customs'
        // pass runs here.
        if !checked.customs.is_empty() {
            self.refresh_headless_indicators();
            self.push_indicators();
        }
        self.persist_kv();
        self.changed("desks");
        self.changed("ui/active");
        self.changed(&format!("desk/{id}/meta"));
        Ok(DeskFounded {
            desk: Some(id.to_string()),
            path: path.map(|p| p.display().to_string()),
            recipe: (!plain).then_some(checked.recipe),
            text: (!plain).then(|| crate::recipe::text(&items)),
            items: if plain { Vec::new() } else { items },
        })
    }

    /// `desk`'s directory under `root`, holding `checked`'s customs (each
    /// held in the host's once written), its planted `tools` (a playbook's
    /// studies with its question and the params it `played`), its saved
    /// playbooks and `instructions` as `DESK.md`. A write that fails leaves
    /// nothing: the directory removed and its customs forgotten.
    #[allow(clippy::too_many_arguments)]
    fn write_built(
        &self,
        root: &std::path::Path,
        desk: &taji_pane_layout::Desk,
        checked: &crate::recipe::Checked,
        tools: &[crate::recipe::Tool],
        played: Option<&(String, Vec<crate::study::stat::Assumed>)>,
        instructions: Option<&str>,
        now: i64,
    ) -> Result<std::path::PathBuf, crate::wire::Reply> {
        use crate::recipe::Tool;
        let io = |why: String| crate::wire::Reply::refusal(Code::Io, why);
        let path = crate::desks_dir::create(root, desk)
            .map_err(|e| io(format!("{}: {e}", root.display())))?;
        let written = (|| -> Result<(), String> {
            let customs = checked.recipe.customs.iter().zip(&checked.customs);
            for (custom, (_, manifest)) in customs {
                let n = crate::desks_dir::write_version(
                    &path.join(crate::desks_dir::INDICATORS).join(&custom.name),
                    "rs",
                    0,
                    &custom.source,
                    "",
                )
                .map_err(|e| e.to_string())?;
                self.indicator_host.customs.insert(
                    Some(desk.id),
                    taji_indicators_host::customs::Version {
                        name: custom.name.clone(),
                        n,
                        source: custom.source.as_str().into(),
                        manifest: Some(manifest.clone()),
                        held: None,
                    },
                );
            }
            let question = played.map(|(question, _)| question.as_str());
            let played = played.map_or(&[][..], |(_, assumed)| assumed.as_slice());
            for tool in tools {
                match tool {
                    Tool::Table { id, spec, rank } => {
                        crate::table::plant(&path, id, (**spec).clone(), rank.clone(), now)?;
                    }
                    Tool::Study { id, spec } => {
                        crate::study::run::plant(&path, id, (**spec).clone(), question, played)?;
                    }
                }
            }
            for one in &checked.recipe.playbooks {
                crate::playbooks::write(&path, one).map_err(|e| e.to_string())?;
            }
            if let Some(text) = instructions {
                crate::desks_dir::write_file(
                    &path,
                    crate::desks_dir::INSTRUCTIONS,
                    text.as_bytes(),
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        if let Err(why) = written {
            crate::desks_dir::remove(&path);
            crate::customs::forget(&self.indicator_host.customs, desk.id);
            return Err(io(format!("{}: {why}", path.display())));
        }
        Ok(path)
    }

    /// Rebuild the entire [`Desks`] from the Desks read off
    /// the desks directory ([`crate::desks_dir::load`]) and wire every restored
    /// chart pane to data through the SAME reveal gating the fresh boot uses.
    ///
    /// Phase split (the no-stale-reveal contract):
    /// 1. **Construct panes (skeleton state).** One [`ChartPane`] per
    ///    [`PaneRecord`](taji_pane_layout::PaneRecord) — engine carries the
    ///    scale factor + restored `display_tz` but NO bars; bootstrap is
    ///    `AwaitingFirstAtomicLoad` so the skeleton obscures the empty engine
    ///    until authoritative data lands. The binding is `frozen` when the
    ///    record carries a `window`, else live.
    /// 2. **Assemble desks.** [`Desk::from_record`](taji_pane_layout::persist)
    ///    wires the panes into the persisted topology + rebuilds annotations and
    ///    indicators (the rebind closure rehydrates each indicator handle
    ///    under its persisted id; a catalog/host miss drops it with a warn).
    ///    Mints nothing, stamps nothing.
    /// 3. **Swap the stack** via
    ///    [`Desks::from_records`](taji_pane_layout::Desks) BEFORE any
    ///    subscription mints — `next_pane_id` is recomputed from the data.
    /// 4. **Wire data + reveal per pane.** Each live pane of the active Desk
    ///    gets a `Fresh` subscription and stays in skeleton, `loading`, until
    ///    its own pipeline `AtomicLoad`. Frozen
    ///    evidence panes get no live subscription — a one-shot
    ///    `crate::frozen::load` off the hub store posts back
    ///    `FrozenWindowLoaded` (the frozen range-load path), revealing at the exhibit anchor
    ///    in one step.
    ///
    /// On any structural failure (`from_record` / `from_records` error) the
    /// method warns and LEAVES the fresh stack in place — boot never aborts.
    ///
    /// `active_id` is the `kv`'s; `None` (absent / malformed) lets
    /// `from_records` fall back to the first desk (it already guards a stale
    /// id). The registry is told each restored Desk after the swap, and its
    /// set is made the list on every exit, the fresh stack kept included.
    fn restore_desks(
        &mut self,
        desks: Vec<crate::desks_dir::LoadedDesk>,
        active_id: Option<DeskId>,
        chart_w: f64,
        chart_h: f64,
    ) {
        self.restore_stack(desks, active_id, chart_w, chart_h);
        self.seed_desks();
    }

    /// [`Self::restore_desks`] but for the registry's seed.
    fn restore_stack(
        &mut self,
        desks: Vec<crate::desks_dir::LoadedDesk>,
        active_id: Option<DeskId>,
        chart_w: f64,
        chart_h: f64,
    ) {
        use taji_pane_layout::persist::IndicatorRecord;

        // Capture per-pane intents BEFORE the panes move into `from_record` so
        // the post-swap data/subscription pass can re-find them by id.
        let mut intents: Vec<PaneIntent> = Vec::new();
        let mut built: Vec<taji_pane_layout::Desk> = Vec::new();
        // Every persisted `series` row is rebound against the cache as it is
        // now: the row names a dataset, never a version, so a name registered
        // again since the last run resolves to the newer one here.
        let cache = self.dataset_cache();
        let mut seated_series: HashMap<
            DeskId,
            Vec<(taji_pane_layout::SeriesRecord, crate::series::Bound)>,
        > = HashMap::new();

        for (path, meta, record, notes) in desks {
            let desk_id = meta.id;
            let (panes, desk_intents) =
                restored_panes(desk_id, &record.panes, chart_w, chart_h, &self.display_tz);
            intents.extend(desk_intents);

            let host = &mut self.indicator_host;
            let mut rebind = |rec: &IndicatorRecord| rebind_indicator(host, desk_id, rec);

            match taji_pane_layout::Desk::from_record(meta, &record, panes, &mut rebind) {
                Ok(mut desk) => {
                    desk.notes = notes;
                    // A draft ends with the kernel that seated it, and its answer with it.
                    desk.answers.retain(|answer| {
                        let lost = match &answer.kind {
                            taji_pane_layout::PaneKindRecord::Plugin(word) => {
                                crate::written::provisional::lost(
                                    &self.plugins,
                                    &self.installed,
                                    word,
                                )
                            }
                            _ => false,
                        };
                        if lost {
                            desk.pane_views.remove(&answer.pane_id);
                        }
                        !lost
                    });
                    for answer in &mut desk.answers {
                        answer.props = crate::stock_panes::stored(
                            desk_id,
                            answer.pane_id,
                            &answer.kind,
                            &answer.props,
                        );
                    }
                    let mut bound = Vec::new();
                    for record in std::mem::take(&mut desk.series) {
                        match crate::series::bind(&cache, &record.dataset, Some(&record.column)) {
                            Ok(resolved) => {
                                desk.series.push(record.clone());
                                bound.push((record, resolved));
                            }
                            // The row goes rather than drawing nothing in
                            // silence: the Desk says why, once, where the agent
                            // reads everything else it is told. A store that
                            // would not read is no verdict on the row: it stays,
                            // unbound, for the next launch.
                            Err(e) => {
                                if e.code.status() >= 500 {
                                    desk.series.push(record.clone());
                                }
                                desk.notes.push(taji_pane_layout::Note {
                                    at_utc: chrono::DateTime::<chrono::Utc>::from(
                                        taji_types::clock::system_now(),
                                    )
                                    .timestamp(),
                                    author: format!(
                                        "series:{}",
                                        record
                                            .dataset
                                            .strip_prefix(taji_trading::hub::store::CUSTOM)
                                            .unwrap_or(&record.dataset)
                                    ),
                                    text: e.words,
                                });
                            }
                        }
                    }
                    crate::desks_dir::cap_notes(&mut desk.notes);
                    seated_series.insert(desk_id, bound);
                    self.native.desk_restored(desk_id, path);
                    self.make_records(&[desk_id]);
                    built.push(desk);
                }
                Err(e) => {
                    log::warn!(
                        "persist boot: desk {desk_id:?} failed to restore ({e}) — skipping it"
                    );
                    self.native.desk_unrestored(desk_id, path);
                    // Drop this desk's intents so the data pass doesn't try to
                    // wire panes that never made it into the stack.
                    intents.retain(|i| i.desk_id != desk_id);
                }
            }
        }

        self.series.extend(seated_series);

        if built.is_empty() {
            log::warn!(
                "persist boot: all desks failed structural restore — keeping the fresh stack"
            );
            return;
        }

        let restored_desk_count = built.len();
        match taji_pane_layout::Desks::from_records(built, active_id) {
            Ok(stack) => self.desks = stack,
            Err(e) => {
                log::warn!(
                    "persist boot: Desks::from_records failed ({e}) — keeping the fresh stack"
                );
                return;
            }
        }
        let active = self.desks.active_id();
        let mut shelved: Vec<DeskId> = self.desks.all().iter().map(|desk| desk.id).collect();
        shelved.sort_by_key(|id| Some(*id) != active);
        let dirs = shelved.iter().filter_map(|id| self.native.desk_dir(*id));
        self.studies.shelve(dirs.collect());
        let restored: Vec<String> = (self.desks.all().iter())
            .map(|desk| desk.id.to_string())
            .collect();
        for id in restored {
            self.desk_moved(&taji_plugin::DeskMove::Restored(id));
        }

        // ── Data + subscription + reveal pass (post-swap) ───────────────────
        let active_id = self.desks.active_id();
        let mut live_subs = 0usize;
        let mut frozen_loads = 0usize;
        for intent in &intents {
            if let Some(window) = intent.window {
                // Frozen evidence pane — no live subscription; one-shot load.
                self.spawn_restored_frozen_load(
                    intent.desk_id,
                    intent.pane_id,
                    intent.symbol.clone(),
                    intent.timeframe,
                    window,
                    intent.window_label.clone(),
                );
                frozen_loads += 1;
                continue;
            }

            if Some(intent.desk_id) == active_id {
                // A live pane of the active Desk: Fresh subscription, empty
                // engine + skeleton until its own pipeline AtomicLoad reveals
                // it. Another Desk's panes hold none until a switch reaches
                // it: only the active Desk's messages are applied.
                let key = self.pane_key(
                    Some(intent.desk_id),
                    intent.pane_id,
                    &intent.symbol,
                    intent.timeframe,
                );
                let paint = self.pane_paint(Some(intent.desk_id), intent.pane_id);
                let handle = self.pipeline.subscribe_from(key, None, paint);
                if let Some(desk) = self.desks.get_mut(intent.desk_id)
                    && let Some(pane) = desk
                        .layout
                        .as_grid_mut()
                        .and_then(|g| g.chart_pane_mut(intent.pane_id))
                {
                    pane.set_pipeline_subscription(Box::new(handle));
                }
                live_subs += 1;
            }
        }

        let total_panes = intents.len();
        log::info!(
            "persist boot: restored {restored_desk_count} session(s), {total_panes} pane(s) \
             ({live_subs} live subscription(s), {frozen_loads} frozen load(s)); active={active_id:?}"
        );
    }

    /// Spawn the one-shot range load for a RESTORED frozen
    /// evidence pane in an arbitrary desk (the desk-scoped sibling of
    /// [`Self::apply_frozen_window`], which targets the active desk only).
    ///
    /// The pane's `frozen` binding + skeleton state were set at construction;
    /// this only spawns the `crate::frozen::load` on the captured tokio handle and posts
    /// the result back as [`UserEvent::FrozenWindowLoaded`] keyed by
    /// `(desk_id, pane_id, binding)`. The existing handler
    /// ([`Self::handle_frozen_window_loaded`]) reveals at the exhibit anchor in
    /// one step (no-stale-reveal).
    fn spawn_restored_frozen_load(
        &self,
        desk_id: DeskId,
        pane_id: PaneId,
        symbol: Subject,
        tf: Timeframe,
        window: taji_types::HistoricalWindow,
        label: Option<String>,
    ) {
        let store = taji_trading::hub::store::Store::new(self.dataset_cache());
        let binding = taji_chart::ChartBinding::frozen(symbol.clone(), tf, window, label);
        let (from, to) = crate::frozen::load_span(window, tf);
        let proxy = self.wake.clone();
        log::info!(
            "persist boot: frozen load spawn pane={pane_id} {symbol}/{tf} window=[{}, {}]",
            window.start_utc,
            window.end_utc
        );
        self.tokio_handle.spawn_blocking(move || {
            let (bars, error) = match crate::frozen::load(&store, &symbol, tf, from, to) {
                Ok(bars) => (bars, None),
                Err(e) => (Vec::new(), Some(e)),
            };
            let _ = proxy.send_event(UserEvent::FrozenWindowLoaded(
                data::FrozenWindowLoadedPayload {
                    desk_id,
                    pane_id,
                    binding,
                    bars,
                    error,
                },
            ));
        });
    }

    // ── Write triggers ─────────────────────────

    /// Assemble the live `kv` capture. Pure read of `self`.
    fn capture_kv(&self) -> crate::persist_capture::KvCapture {
        crate::persist_capture::KvCapture {
            active_desk: self.desks.active_id(),
            desk_order: self.desks.all().iter().map(|desk| desk.id).collect(),
            display_tz: self.display_tz.clone(),
        }
    }

    /// The persist cadence pass, on the MAIN thread, resumable: a due pass
    /// queues every Desk and each turn writes them on, one Desk while a user
    /// event waits unless the pass is [`PERSIST_CEILING`] old; the kv once
    /// the queue is empty. Whether it wrote.
    fn persist_step(&mut self, now: Instant) -> bool {
        if self.persist_pending.is_empty() {
            if !crate::persist_capture::is_persist_due(self.last_persist, now) {
                return false;
            }
            self.last_persist = now;
            self.persist_pending = self.desks.all().iter().map(|desk| desk.id).collect();
        }
        let overdue = now.saturating_duration_since(self.last_persist) >= PERSIST_CEILING;
        while let Some(id) = self.persist_pending.pop_front() {
            self.persist_desk(id);
            if self.users_pending() && !overdue {
                break;
            }
        }
        if self.persist_pending.is_empty() {
            self.persist_kv();
        }
        true
    }

    /// One Desk's three mirrored files, each written when its bytes change
    /// ([`crate::desks_dir::write_if_changed`]); a Desk deleted since its pass
    /// queued it is skipped.
    fn persist_desk(&mut self, id: DeskId) {
        if !self.desks.all().iter().any(|desk| desk.id == id) {
            return;
        }
        if let Some(path) = self.desk_dir(id)
            && let Some(desk) = self.desks.get_mut(id)
        {
            crate::desks_dir::write_if_changed(&path, desk, &mut self.last_persisted_desks);
        }
    }

    /// Each kept global the settings do not hold as it is, kept there
    /// ([`Settings::keep`](crate::wire::settings::Settings::keep)): a
    /// `ui/settings/set` that cleared or changed one is undone by the next
    /// pass, and idle writes nothing. Boot and each verb that moves one run
    /// it too, so its `ui/settings` frame precedes the answer. A refused value is not asked again, so
    /// a refusal is one warning, not one a pass. Nothing is kept with no desks
    /// directory (`TAJI_STATELESS=1`, a snapshot boot), as no Desk is.
    fn persist_kv(&mut self) {
        let Some(settings) = self.settings.filter(|_| self.desks_root.is_some()) else {
            return;
        };
        let mut kept = false;
        for (key, value) in crate::persist_capture::assemble_kv(&self.capture_kv()) {
            if settings.string(&key).as_ref() == Some(&value)
                || self.kv_refused.get(&key) == Some(&value)
            {
                continue;
            }
            if settings.put(&key, value.clone().into()) {
                self.kv_refused.remove(&key);
                kept = true;
            } else {
                self.kv_refused.insert(key, value);
            }
        }
        // One push for the pass, not one per key.
        if kept {
            self.changes.send(taji_trading::ModelEvent::Changed {
                path: "ui/settings".into(),
            });
        }
    }

    /// What a study or playbook run on `desk` reads with: the hub's bars and
    /// rows as of now, on the bulk lane, and the desk's watchlists.
    fn setup(&mut self, desk: DeskId) -> Result<crate::study::runs::Setup, crate::wire::Reply> {
        self.seated(desk)?;
        let dir = self.desk_dir(desk).ok_or_else(|| {
            crate::wire::Reply::refusal(
                crate::wire::Code::Stateless,
                "the kernel holds no state directory",
            )
        })?;
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let (plane, rows) = (self.trading.plane(), self.trading.plane());
        let lists = (self.desks.all().iter().find(|row| row.id == desk))
            .map(|row| {
                let items = |rows: &[taji_pane_layout::Listed]| -> Vec<Subject> {
                    (rows.iter())
                        .filter_map(|row| match row {
                            taji_pane_layout::Listed::Item(item) => Some(item.clone()),
                            taji_pane_layout::Listed::Section(_) => None,
                        })
                        .collect()
                };
                let active = (row.watchlists.name.clone()).unwrap_or_else(|| "Watchlist".into());
                std::iter::once((active, items(&row.watchlist)))
                    .chain(
                        (row.watchlists.shelved.iter())
                            .map(|list| (list.name.clone(), items(&list.rows))),
                    )
                    .collect()
            })
            .unwrap_or_default();
        Ok(crate::study::runs::Setup {
            desk,
            dir,
            host: self.indicator_host.clone(),
            reads: crate::study::runs::Reads {
                bars: Box::new(move |key: &crate::data::SubscriptionKey, from, to| {
                    crate::study::run::hub_bars(plane.as_ref(), now)(key, from, to)
                }),
                rows: Box::new(move |g: &taji_brokerage::Get| {
                    crate::study::events::hub_served(rows.as_ref(), now)(g)
                }),
            },
            hub: self.trading.plane(),
            lists,
            world: crate::plugin::readiness::World::now(&self.plugins),
            store: taji_trading::hub::store::Store::new(self.dataset_cache()),
            now,
        })
    }

    /// What `desk`'s stored studies and tables say, as the runs hold it.
    fn shelf(&self, desk: DeskId) -> std::sync::Arc<crate::study::shelf::Shelf> {
        (self.native.desk_dir(desk))
            .map(|dir| self.studies.shelf(&dir))
            .unwrap_or_default()
    }

    /// The Desk's directory, made now if it has none yet. `None` when there is
    /// no desks directory (`TAJI_STATELESS=1`, a snapshot boot), the list does
    /// not hold `id`, or the directory could not be made (logged).
    fn desk_dir(&mut self, id: DeskId) -> Option<std::path::PathBuf> {
        if let Some(path) = self.native.desk_dir(id) {
            return Some(path);
        }
        let root = self.desks_root.as_deref()?;
        let desk = self.desks.all().iter().find(|desk| desk.id == id)?;
        match crate::desks_dir::create(root, desk) {
            Ok(path) => {
                self.native.desk_made(id, path.clone());
                let _ = self.studies.shelf(&path);
                self.make_records(&[id]);
                Some(path)
            }
            Err(e) => {
                log::warn!(
                    "persist: no directory for desk {id} under {} ({e})",
                    root.display()
                );
                None
            }
        }
    }

    /// Each Desk with a directory gets its folder under every plugin keeping
    /// records: what a plugin seated since gets at [`UserEvent::PluginsMoved`].
    fn seat_records(&self) {
        let dirs: Vec<DeskId> = (self.desks.all().iter())
            .map(|desk| desk.id)
            .filter(|id| self.native.desk_dir(*id).is_some())
            .collect();
        self.make_records(&dirs);
    }

    /// `desks`' folders made under each seated plugin keeping records (S1).
    fn make_records(&self, desks: &[DeskId]) {
        let keeping = (self.plugins.manifests().into_iter()).filter(|m| m.desk_records);
        for id in keeping.map(|m| m.id) {
            for desk in desks {
                crate::plugin::records::make(&self.installed.host.state, &id, &desk.to_string());
            }
        }
    }

    /// A deleted Desk's directory goes with it, at once, and so does every
    /// plugin's records folder for it and its strategies, disarmed: the one
    /// place a delete is recorded.
    fn remove_desk_dir(&mut self, id: DeskId) {
        self.last_persisted_desks.remove(&id);
        self.trading
            .desk_deleted(&id.to_string(), &self.tokio_handle);
        if let Some(path) = self.native.desk_deleted(id) {
            crate::desks_dir::remove(&path);
            self.studies.unshelve(&path);
            crate::plugin::records::sweep(&self.installed.host.state, &id.to_string());
            self.frame_busy();
            log::debug!("persist: removed desk {id} at {}", path.display());
        }
    }

    /// Every Desk, whatever a cadence pass has left queued, then the kept
    /// globals. Called from [`Self::stop`].
    fn persist_quit_flush(&mut self) {
        let ids: Vec<DeskId> = self.desks.all().iter().map(|desk| desk.id).collect();
        for id in ids {
            self.persist_desk(id);
        }
        self.persist_kv();
    }

    /// The active Desk as the tree reads it: the panes and the lines drawn on
    /// them. What a snapshot writes and what a wire request is answered against.
    /// `None` with no Desk.
    fn tree(&self) -> Option<crate::tree::Tree> {
        self.tree_of(self.desks.active_id()?)
    }

    /// Any Desk the list holds, as the tree reads it — the same nodes the
    /// active one answers, off that Desk's own panes. `None` is a Desk the list
    /// does not hold. The trading lines are the process's, not one Desk's, so
    /// they attach here exactly as they do to the active tree.
    fn tree_of(&self, id: DeskId) -> Option<crate::tree::Tree> {
        self.tree_staged(id, &telemetry::StageClock::new())
    }

    /// [`Self::tree_of`], each builder step's time charged to `clock`.
    fn tree_staged(&self, id: DeskId, clock: &telemetry::StageClock) -> Option<crate::tree::Tree> {
        use telemetry::{Lap, Stage};
        let desk = self.desks.all().iter().find(|desk| desk.id == id)?;
        // The borrow ends with the build, before the `with_*` arguments run.
        let tree = {
            let mut handles = self.bar_handles.borrow_mut();
            crate::tree::Tree::from_desk_with(desk, &mut handles)
        };
        Some(
            tree.lap(clock, Stage::FromDesk)
                .with_indicators(&self.indicators)
                .lap(clock, Stage::Indicators)
                .with_path(self.native.desk_dir(id))
                .with_studies(self.studies.clone())
                .lap(clock, Stage::Path)
                .with_trading_objects(&self.trading.objects)
                .lap(clock, Stage::TradingObjects)
                .with_data(
                    taji_trading::hub::store::Store::new(self.dataset_cache()),
                    Some(taji_persist::state_dir()),
                )
                .lap(clock, Stage::Data)
                .with_series(self.series.get(&id).map_or(&[], Vec::as_slice))
                .lap(clock, Stage::Series)
                .with_watchlist(|symbol| {
                    self.watch_feeds
                        .get(&(symbol.clone(), LISTED))
                        .map(WatchFeed::quote)
                })
                .lap(clock, Stage::Watchlist)
                .with_trades_as(|pane_id| {
                    let held = self.trades_as.get(&pane_id)?.held.clone()?;
                    Some(held.map(|held| held.instrument))
                })
                .with_charted(|pane_id| self.trades_as.get(&pane_id)?.charted.clone())
                .with_loading(|pane_id| Some(id) == self.desks.active_id() && self.loading(pane_id))
                .with_refused(|pane_id| {
                    (Some(id) == self.desks.active_id())
                        .then(|| self.load_refused(pane_id).map(str::to_string))
                        .flatten()
                })
                .with_zone(tz_name(&self.display_tz))
                .lap(clock, Stage::Zone)
                .with_undo(if Some(id) == self.desks.active_id() {
                    crate::undo_arbitration::availability(desk, &self.pane_edits)
                } else {
                    (false, false)
                })
                .lap(clock, Stage::Undo),
        )
    }

    /// The root's `trading/<account>/…`: every bound row's model with its
    /// ticket's face, and through a carry reboot's flight each row it keeps
    /// bound off its model until the old root quiesces, then off its rendered
    /// book; or, on a snapshot boot, the recording it booted from. `None`
    /// with no book.
    fn trading_node(&self) -> Option<crate::tree::TradingNode> {
        let preserved = self.trading.preserved();
        let keeping = self.trading.keeping();
        match (self.trading.models(), self.trading.pinned_trading()) {
            ([], Some(pinned)) => Some(crate::tree::TradingNode::pinned(pinned.clone())),
            ([], None) if preserved.is_empty() && keeping.is_empty() => None,
            (models, _) => Some(
                crate::tree::TradingNode::live(models.to_vec(), self.ticket_payloads())
                    .with_preserved(preserved)
                    .with_settling(keeping.to_vec(), self.trading.preserved_exits()),
            ),
        }
    }

    /// The wire root's `ui`: the window's own state. `floor` reads `null`
    /// until boot's probe of it returns.
    fn root_ui(&self) -> crate::wire::WindowState {
        crate::wire::WindowState {
            display_tz: tz_name(&self.display_tz).to_string(),
            stage: self.stage,
            floor: FLOOR.get().cloned().flatten(),
        }
    }

    /// The wire root's `link`: [`Self::linked`], with the link in flight and
    /// the last one's outcome decorated on, both runtime state. `timed` also
    /// splits `linked()` into its parse families.
    fn root_link(
        &self,
        timed: bool,
    ) -> (
        serde_json::Value,
        Option<crate::entitlements::link::LinkedTiming>,
    ) {
        let (mut link, families) = if timed {
            let (link, families) = self.linked_timed();
            (link, Some(families))
        } else {
            (self.linked(), None)
        };
        (link["linking"], link["last"]) = self.linking.node();
        (link, families)
    }

    /// The wire root's Desk rows. Each is captured through
    /// [`capture`](taji_pane_layout::persist::capture), the same one
    /// `desk.json` is written from, so a row over the wire and a row on disk
    /// cannot drift.
    fn root_listings(&self) -> Vec<crate::wire::DeskListing> {
        self.desks
            .all()
            .iter()
            .map(|desk| {
                let path = self.native.desk_dir(desk.id);
                crate::wire::DeskListing {
                    meta: taji_pane_layout::persist::capture(desk).0,
                    path,
                    notes: desk.notes.clone(),
                }
            })
            .collect()
    }

    /// The wire root's `data`, off the venue `link` names first.
    fn root_data(&self, link: &serde_json::Value) -> crate::wire::data::Data {
        crate::wire::data::node(
            link["venues"]
                .as_object()
                .and_then(|venues| venues.keys().find_map(|word| Venue::from_wire(word))),
            &taji_trading::hub::store::Store::open(),
            self.trading.plane().rows(),
        )
    }

    /// The app level of the wire's root built whole, each field off the
    /// builder [`LazyRoot`] fills it from: what the lazy root is held to.
    #[cfg(test)]
    fn wire_root(&self) -> crate::wire::WireRoot {
        let (link, _) = self.root_link(false);
        crate::wire::WireRoot {
            active: self.desks.active_id(),
            desks: self.root_listings(),
            ui: self.root_ui(),
            cursor: self.cursor.clone(),
            point: self.point.clone(),
            takeaway: self.takeaways.newest(),
            sources: self.sources.clone(),
            data: self.root_data(&link),
            link,
            trading: self.trading_node(),
            registry: Some(self.plugins.clone()),
            agent: self.agents.registration(),
            agents: self.agents.clone(),
            update: self.update.node(),
            busy: self.busy(),
            plugins: crate::install::listing(&self.plugins, &self.installed),
            abouts: self.plugins.abouts(),
            indicators: self.indicator_host.clone(),
            fields: self.plugins.fields(""),
        }
    }

    /// One layout verb off the wire on `scope`'s token: the same
    /// plan-then-apply the agent's own pane tools take ([`plan_agent_pane`]
    /// then [`Self::dispatch_agent_pane`]), one command per request. The
    /// turn's "at most 4 structural mutations" budget is the turn's rule, not
    /// the wire's, so there is none here. A pane the agent's token adds is the
    /// agent's, so its `remove_pane` may take it, and its props are what the
    /// agent knows of it; any other token's is the user's.
    ///
    /// [`plan_agent_pane`]: crate::agent_dispatch::plan_agent_pane
    fn wire_layout(
        &mut self,
        desk: DeskId,
        scope: taji_plugin::Scope,
        chat: Option<String>,
        command: taji_chart_objects::AgentCommand,
    ) -> Result<Vec<u32>, String> {
        let plan = crate::agent_dispatch::plan_agent_pane(&self.desks, desk, &command, &|word| {
            self.plugins.pane_kind(word)
        })
        .expect("invariant: the wire's layout verbs ingest pane-structure commands only")
        .map_err(|rejection| pane_refusal(&rejection))?;
        // A draft ends with its last answer, and a docked pane would lose its code.
        if let Some(id) = plan.docks().into_iter().find_map(|kind| self.drafted(kind)) {
            return Err(format!("{id} is a draft: Keep on its answer docks it"));
        }
        let pane_ids = self
            .dispatch_agent_pane(desk, agent_turn(scope), chat, plan)
            .map_err(|rejection| pane_refusal(&rejection))?;
        if scope == taji_plugin::Scope::Agent
            && matches!(command, taji_chart_objects::AgentCommand::AddPane(_))
            && let [pane] = pane_ids[..]
            && let Some(row) = self.desks.all().iter().find(|row| row.id == desk)
            && let Some((kind, props)) = holds(row, pane)
            && crate::stock_panes::schema(&crate::stock_panes::word(&kind)).is_some()
        {
            self.agent_props.insert((desk, pane), props);
        }
        self.changed(&format!("desk/{desk}/layout"));
        Ok(pane_ids)
    }

    /// Put each ended lease's binding back to its base with no undo step: its
    /// window closed or went quiet mid-preview ([`crate::preview_lease`]). A
    /// binding gone, changed since the lease's last preview, or refusing is
    /// left as it stands, logged.
    fn revert_previews(
        &mut self,
        ended: Vec<(taji_chart_objects::ObjectId, crate::preview_lease::Lease)>,
    ) -> usize {
        let mut reverted = 0;
        for (id, lease) in ended {
            let back = taji_chart_objects::AgentCommand::UpdateIndicator(
                taji_chart_objects::UpdateIndicatorCmd {
                    pane_id: lease.pane,
                    id,
                    params: lease.base,
                    preview: true,
                    was: None,
                    // Any change since the lease's last preview refuses the revert.
                    expect: Some(lease.shown),
                    client: None,
                },
            );
            match self.apply_chart_command(lease.desk, None, None, back) {
                Ok(_) => reverted += 1,
                Err(rejection) => {
                    log::warn!("an indicator preview's revert was refused: {rejection:?}")
                }
            }
            // The revert is no new preview.
            self.previews.end(id);
        }
        reverted
    }

    /// One chart tool off the wire: [`Self::apply_chart_command`], except a
    /// `set_visible_range` behind the loaded extent, which loads the history
    /// first and answers 202 ([`Self::load_wire_range`]). A `set_visible_range`
    /// says what its pane shows ([`Shown`]). What it draws is `scope`'s
    /// ([`agent_turn`]).
    fn wire_chart(
        &mut self,
        desk: DeskId,
        scope: taji_plugin::Scope,
        command: taji_chart_objects::AgentCommand,
    ) -> Result<crate::wire::Charted, crate::wire::Reply> {
        if let taji_chart_objects::AgentCommand::SetVisibleRange(cmd) = &command {
            if cmd.pan {
                self.panned.insert(cmd.pane_id);
            } else {
                self.panned.remove(&cmd.pane_id);
            }
            if let Some(answer) = self.load_wire_range(desk, cmd.pane_id, cmd.from, cmd.to) {
                return answer;
            }
        }
        self.apply_chart_command(desk, agent_turn(scope), None, command)
            .map(|(outcome, seq)| crate::wire::Charted::Applied(outcome, seq))
            .map_err(|rejection| crate::wire::refused(&rejection))
    }

    /// Arm the one wire range slot and start the deep-history load it needs.
    /// `None` when there is nothing to load — the pane is not on the active
    /// Desk, the range starts inside the extent or ends past it (older bars
    /// cannot help) — so the apply answers as it always has. The exhaustion
    /// flag is App-wide, so another pane's exhausted history must not refuse
    /// this one: a range asks afresh, as it does after a refusal.
    fn load_wire_range(
        &mut self,
        desk: DeskId,
        pane_id: taji_chart::PaneId,
        start_utc: i64,
        end_utc: i64,
    ) -> Option<Result<crate::wire::Charted, crate::wire::Reply>> {
        if Some(desk) != self.desks.active_id() {
            return None;
        }
        let (first, last) = chart_engine_ref(
            self.desks.active().and_then(|desk| desk.layout.as_grid()),
            Some(pane_id),
        )
        .and_then(|engine| Some((engine.bars().first()?.time, engine.bars().last()?.time)))?;
        if !crate::wire::loads_history(first, last, start_utc, end_utc) {
            return None;
        }
        if self.pending_wire_range.is_some() {
            return Some(Err(crate::wire::Reply::refusal(
                Code::HistoryLoading,
                "a history load is already in flight",
            )));
        }
        self.pending_wire_range = Some((desk, pane_id, start_utc, end_utc, 1));
        if let Some(key) = self.history_key(pane_id) {
            self.deep_history_refused.remove(&key);
            self.deep_history_exhausted.remove(&key);
        }
        // A scroll or floor chunk already in flight settles the range on arrival.
        if !self.scrolling() {
            self.load_history_before(pane_id, start_utc);
        }
        Some(Ok(crate::wire::Charted::Loading))
    }

    /// The armed wire range after a deep-history chunk lands: applied once the
    /// extent reaches it, another chunk while the history lasts, `failed
    /// …/chart/view history_refused: <why>` on a refused chunk, else `failed
    /// …/chart/view range_unavailable`. Anything but a scroll ask's last
    /// chunk (`!ended`: a reach, or a chunk with more behind it) short of the
    /// range leaves it armed as it was: it spends none of its chunks.
    fn settle_wire_range(&mut self, ended: bool) {
        let Some((desk, pane_id, start_utc, end_utc, chunks)) = self.pending_wire_range.take()
        else {
            return;
        };
        let view = self.wire_view(desk, pane_id);
        let key = self.history_key(pane_id);
        let first = (Some(desk) == self.desks.active_id())
            .then(|| {
                self.desks
                    .active()
                    .and_then(|desk| desk.layout.as_grid())
                    .and_then(|g| g.chart_pane(pane_id))
            })
            .flatten()
            .and_then(|pane| {
                let engine = pane.engine_ref();
                engine.bars().first().map(|b| b.time)
            });
        match first {
            Some(first) if first <= start_utc => {
                let applied = chart_engine_mut(
                    self.desks
                        .active_mut()
                        .and_then(|desk| desk.layout.as_grid_mut()),
                    Some(pane_id),
                    taji_chart::DirtyReasons::VIEWPORT,
                )
                .map(|mut engine| engine.set_visible_time_window(start_utc, end_utc));
                if matches!(applied, Some(Ok(()))) {
                    self.changed(&view);
                } else {
                    self.failed(&view, "range_unavailable");
                }
            }
            _ if !ended => {
                self.pending_wire_range = Some((desk, pane_id, start_utc, end_utc, chunks));
            }
            _ if let Some(why) = key
                .as_ref()
                .and_then(|key| self.deep_history_refused.get(key)) =>
            {
                let why = why.clone();
                self.failed(&view, &format!("history_refused: {why}"));
            }
            Some(_)
                if !key.is_some_and(|key| self.deep_history_exhausted.contains(&key))
                    && chunks < WIRE_RANGE_CHUNKS =>
            {
                self.pending_wire_range = Some((desk, pane_id, start_utc, end_utc, chunks + 1));
                if !self.scrolling() {
                    self.load_history_before(pane_id, start_utc);
                }
            }
            _ => {
                self.failed(&view, "range_unavailable");
            }
        }
    }

    /// A deep-history ask reaching `start_utc` for the active Desk's `pane_id`
    /// and [`data::HELD_VIEWPORTS`] past it, so a pan past the held bars goes on
    /// without another, under the single-flight flag the scroll trigger and the
    /// history floor share.
    fn load_history_before(&mut self, pane_id: taji_chart::PaneId, start_utc: i64) {
        let Some(key) = self.history_key(pane_id) else {
            return;
        };
        let shown = self.shown_of(None, pane_id);
        let Some((asker, viewport)) = (self.desks.active())
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|g| g.chart_pane(pane_id))
            .and_then(|pane| {
                Some((
                    pane.pipeline_request_id()?,
                    viewport_bars(&pane.engine_ref(), shown),
                ))
            })
        else {
            return;
        };
        self.pipeline.load_deep_history(
            &key,
            asker,
            Some(start_utc),
            data::HELD_VIEWPORTS * viewport,
            None,
        );
        self.deep_history_in_flight = Some(asker);
        self.deep_history_started_at = Some(telemetry::ManualSpanTimer::start());
    }

    /// The series of the active Desk's `pane_id`, where it holds a subscription.
    fn history_key(&self, pane_id: taji_chart::PaneId) -> Option<data::SubscriptionKey> {
        let pane = (self.desks.active())
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|g| g.chart_pane(pane_id))
            .filter(|pane| pane.pipeline_request_id().is_some())?;
        let binding = pane.binding();
        Some(self.pane_key(None, pane_id, &binding.symbol, binding.timeframe))
    }

    /// The pane's view picks after a switch to `symbol` ([`PaneView::switched`]).
    ///
    /// [`PaneView::switched`]: taji_pane_layout::desk::PaneView::switched
    fn reset_view(&mut self, desk: DeskId, pane_id: taji_chart::PaneId, symbol: &Subject) {
        if let Some(view) = self
            .desks
            .get_mut(desk)
            .and_then(|d| d.pane_views.get_mut(&pane_id))
        {
            view.switched(symbol);
        }
    }

    /// `layout/keep`: answer `keeping.pane` docked on the active Desk as
    /// `add_pane` places a pane and focused, a card's study stamped kept,
    /// each of its lease's layers bound on the lease's chart by
    /// `add_indicator` where that is a chart of the active layout, else
    /// released. Reads and writes no grant (Keep3).
    fn keep(
        &mut self,
        desk: DeskId,
        keeping: &crate::wire::PaneKeeping,
    ) -> Result<serde_json::Value, crate::wire::Reply> {
        use crate::wire::Reply;
        let row = self.desks.all().iter().find(|row| row.id == desk);
        let row = row.ok_or_else(|| no_desk(desk))?;
        if !row.answers.iter().any(|a| a.pane_id == keeping.pane) {
            return Err(Reply::refusal(
                Code::Pane,
                format!("no answer {}", keeping.pane),
            ));
        }
        if Some(desk) != self.desks.active_id() {
            return Err(Reply::refusal(Code::NotActive, "not the active Desk"));
        }
        let grid = row.layout.as_grid();
        if let Some(anchor) = keeping.anchor_pane_id
            && grid.is_none_or(|g| g.pane(anchor).is_none())
        {
            return Err(Reply::refusal(
                Code::UnknownPane,
                format!("pane {anchor} is not a pane of the routed desk"),
            ));
        }
        let position = keeping
            .position
            .unwrap_or(taji_chart_objects::AgentPanePosition::Right);
        let answer = self
            .desks
            .answer_keep(
                desk,
                keeping.pane,
                keeping.anchor_pane_id,
                pane_position(position),
            )
            .map_err(|e| {
                let tool = taji_chart_objects::agent_command::TOOL_ADD_PANE;
                let rejection = crate::agent_dispatch::pane_layout_rejection(tool, &e);
                crate::wire::layout_refusal(&pane_refusal(&rejection))
            })?;
        if let Some(view) = crate::stock_panes::kept(&answer.kind, &answer.props)
            && let Some(dir) = self.desk_dir(desk)
            && let Err(why) = (self.studies).keep(desk, &dir, &view, now_utc_secs(), keeping.due)
        {
            log::warn!("keep: {view:?} not stamped kept ({why})");
        }
        let mut released = Vec::new();
        if let Some(lease) = answer.lease {
            let charted = (self.desks.active())
                .and_then(|d| d.layout.as_grid())
                .is_some_and(|g| g.chart_pane(lease.chart).is_some());
            for layer in lease.layers {
                let bind = taji_chart_objects::AgentCommand::AddIndicator(
                    taji_chart_objects::AddIndicatorCmd {
                        pane_id: lease.chart,
                        definition: layer.definition.clone(),
                        params: layer.params,
                    },
                );
                if !charted {
                    released.push(layer.definition);
                } else if let Err(refused) = self.apply_chart_command(desk, None, None, bind) {
                    log::warn!("keep: {} not bound: {refused:?}", layer.definition);
                    released.push(layer.definition);
                }
            }
        }
        self.agent_focus_pane(desk, keeping.pane);
        self.changed(&format!("desk/{desk}/layout"));
        Ok(crate::wire::to_wire(crate::wire::Kept {
            node: format!("desk/{desk}/layout"),
            released,
        }))
    }

    /// `…/chart/view` for `pane_id`, addressed as the tree addresses it.
    fn wire_view(&self, desk: DeskId, pane_id: taji_chart::PaneId) -> String {
        self.desks.all().iter().find(|d| d.id == desk).map_or_else(
            || format!("desk/{desk}/chart/{pane_id}/view"),
            |d| crate::tree::Tree::chart_path_in(d, pane_id, "view"),
        )
    }

    /// The wire's app-level verbs. `Ok` is the body the client is answered
    /// 200 with; `Err` is the answer itself.
    fn wire_verb(
        &mut self,
        verb: crate::wire::AppVerb,
    ) -> Result<serde_json::Value, crate::wire::Reply> {
        use crate::wire::{AppVerb, Changed, Reply};

        // Every link verb writes the records `link` reads, a refusal's too.
        if matches!(verb, AppVerb::Link(_)) {
            self.dirty_link();
        }
        match verb {
            // Measured, armed, halted and disarmed off the loop; what changed loads on it, and a resume is made there.
            AppVerb::Strategy(asked) => {
                let (lanes, proxy) = (self.strategy_lanes.clone(), self.wake.clone());
                let (answer, pending) = std::sync::mpsc::sync_channel(1);
                self.tokio_handle.spawn(async move {
                    match crate::strategies::answered(&lanes, asked).await {
                        crate::strategies::Answered::Now(reply) => {
                            let _ = answer.send(reply);
                        }
                        answered => {
                            let answered = Box::new(answered);
                            let _ =
                                proxy.send_event(UserEvent::StrategyAnswered { answered, answer });
                        }
                    }
                });
                Err(Reply::later(pending))
            }
            AppVerb::Strategies => Ok(crate::wire::to_wire(crate::wire::strategies::Listed {
                rows: self.trading.strategies_listed(),
            })),
            // The undo/redo seam, which acts on the active Desk's
            // last-interacted pane — so only the active Desk takes it.
            AppVerb::Undo { desk, redo } => {
                self.seated(desk)?;
                if Some(desk) != self.desks.active_id() {
                    return Err(Reply::refusal(Code::NotActive, "not the active Desk"));
                }
                let act = self.handle_undo_redo(redo);
                // A previewed binding the step moved keeps what it now holds: its lease ends.
                let desks = &self.desks;
                self.previews.settle(|lease, id| {
                    desks
                        .all()
                        .iter()
                        .find(|one| one.id == lease.desk)
                        .and_then(|one| {
                            crate::agent_dispatch::indicator_params(one, lease.pane, id)
                        })
                });
                self.changed(&format!("desk/{desk}/chart"));
                Ok(crate::wire::to_wire(crate::wire::UndoStep {
                    node: format!("desk/{desk}/chart"),
                    act,
                }))
            }
            // Close by id, on the active Desk as `close_pane_by_id` acts; an
            // answer, on any Desk, ends.
            AppVerb::ClosePane { desk, pane } => {
                self.seated(desk)?;
                let ended = (self.desks.get_mut(desk)).and_then(|row| row.answer_end(pane));
                if ended.is_some() {
                    self.answers_ended(ended);
                    self.changed(&format!("desk/{desk}/layout"));
                    return Ok(Changed::at(format!("desk/{desk}/layout")).into());
                }
                if Some(desk) != self.desks.active_id() {
                    return Err(Reply::refusal(Code::NotActive, "not the active Desk"));
                }
                let grid = self.desks.active().and_then(|desk| desk.layout.as_grid());
                if grid.is_none_or(|g| g.pane(pane).is_none()) {
                    return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
                }
                if !self.close_pane_by_id(pane) {
                    return Err(Reply::refusal(Code::Refused, "the pane would not close"));
                }
                self.changed(&format!("desk/{desk}/layout"));
                Ok(Changed::at(format!("desk/{desk}/layout")).into())
            }
            AppVerb::Keep { desk, keeping } => self.keep(desk, &keeping),
            AppVerb::DismissDraft { id } => {
                self.dismiss_draft(&id)?;
                Ok(Changed::at("plugins").into())
            }
            // Any Desk: an answer's, which shows it, or a pane of the active layout's.
            AppVerb::SetProps {
                desk,
                pane,
                write,
                scope,
            } => {
                use crate::stock_panes::{Unwritten, tell, unseen, word};
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let (kind, held) = holds(row, pane)
                    .ok_or_else(|| Reply::refusal(Code::Pane, format!("no pane {pane}")))?;
                let agent = scope == taji_plugin::Scope::Agent;
                let mut known = (self.agent_props.get_mut(&(desk, pane))).filter(|_| agent);
                let places = write.places(&held);
                if let Some(known) = known.as_deref_mut() {
                    let now = unseen(known, &held, &places);
                    if !now.is_empty() {
                        return Err(props_changed(now));
                    }
                }
                let props = write.over(&word(&kind), &held).map_err(|why| match why {
                    Unwritten::Changed(path) => {
                        let mut untold = held.clone();
                        let known = known.as_deref_mut().unwrap_or(&mut untold);
                        props_changed([tell(known, &held, &path)].into_iter().collect())
                    }
                    Unwritten::Refused(refused) => {
                        let rejection = crate::agent_dispatch::props_refused("set_props", &refused);
                        crate::wire::layout_refusal(&pane_refusal(&rejection.into()))
                    }
                })?;
                if agent {
                    // Where it wrote alone: a hand's change elsewhere it still has to be told.
                    let known = self.agent_props.entry((desk, pane)).or_insert(held);
                    for place in &places {
                        tell(known, &props, place);
                    }
                }
                if let Some(answer) = row.answers.iter_mut().find(|a| a.pane_id == pane) {
                    answer.props = props;
                    row.answer_focus(pane, now_utc_secs());
                } else if let Some(grid) = row.layout.as_grid_mut() {
                    grid.replace_pane(
                        pane,
                        Box::new(taji_pane_layout::KindPane {
                            id: pane,
                            kind,
                            props,
                        }),
                    );
                }
                self.changed(&format!("desk/{desk}/layout"));
                Ok(Changed::at(format!("desk/{desk}/layout")).into())
            }
            // Any Desk; the persist pass writes it. Turning a toggle on aligns
            // nothing: the next change syncs.
            AppVerb::SetSync { desk, patch } => {
                patch.apply(&mut self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?.sync);
                self.changed(&format!("desk/{desk}/layout"));
                Ok(Changed::at(format!("desk/{desk}/layout")).into())
            }
            // A chart's group is its view's; another kind holds a view only while it picks something.
            AppVerb::SetLink { desk, pane, link } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let kind = (row.layout.as_grid())
                    .and_then(|g| g.pane_kind(pane))
                    .ok_or_else(|| Reply::refusal(Code::Pane, format!("no pane {pane}")))?;
                row.pane_views.entry(pane).or_default().link = link;
                if kind == taji_pane_layout::PaneKindRecord::Chart {
                    let view = self.wire_view(desk, pane);
                    self.changed(&view);
                } else {
                    trim_view(row, pane);
                }
                self.changed(&format!("desk/{desk}/layout"));
                Ok(Changed::at(format!("desk/{desk}/layout")).into())
            }
            AppVerb::SetView {
                desk,
                pane,
                scale,
                style,
                box_size,
                compare,
                profile,
                legs,
                panes,
                invert,
                ratio,
                axis,
                settings,
                link,
                adjust_dividends,
                session,
            } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let pane = pane
                    .or(row.primary_chart_pane_id)
                    .ok_or_else(|| Reply::refusal(Code::Pane, "no chart pane"))?;
                let (own, window, timeframe) = row
                    .layout
                    .as_grid()
                    .and_then(|g| g.chart_pane(pane))
                    .map(|cp| {
                        let binding = cp.binding();
                        (
                            binding.symbol.clone(),
                            binding.window.is_some(),
                            binding.timeframe,
                        )
                    })
                    .ok_or_else(|| Reply::refusal(Code::Pane, format!("no pane {pane}")))?;
                if let Some(why) = crate::frozen::adj_refused(window, adjust_dividends) {
                    return Err(bad_ask(why));
                }
                if let Some(session) = session
                    && let Some(why) =
                        crate::frozen::session_refused(window, &own, timeframe, session)
                {
                    return Err(bad_ask(why));
                }
                if compare.as_ref().is_some_and(|c| c.contains(&own)) {
                    return Err(bad_ask("compare holds the pane's own symbol"));
                }
                if legs == Some(true) && !matches!(own, Subject::Spread(_)) {
                    return Err(bad_ask("legs on a pane that is not a spread"));
                }
                let view = row.pane_views.entry(pane).or_default();
                let reload = adjust_dividends.is_some_and(|on| on != view.adjust_dividends);
                let reload = pick_session(view, &own, timeframe, session) || reload;
                // The next chart of its class opens on the pick.
                if let (Some(session), Some(class), Some(settings)) =
                    (session, own.class(), self.settings)
                {
                    settings.choose_session(class, session, &self.changes);
                }
                view.adjust_dividends = adjust_dividends.unwrap_or(view.adjust_dividends);
                view.scale = scale.unwrap_or(view.scale);
                view.style = style.unwrap_or(view.style);
                view.box_size = box_size.unwrap_or(view.box_size);
                if let Some(compare) = compare {
                    view.compare = compare;
                }
                view.profile = profile.unwrap_or(view.profile);
                view.legs = legs.unwrap_or(view.legs);
                view.invert = invert.unwrap_or(view.invert);
                view.ratio = ratio.unwrap_or(view.ratio);
                view.axis = axis.unwrap_or(view.axis);
                view.link = link.unwrap_or(view.link);
                let edits = self.pane_edits.entry((desk, pane)).or_default();
                if let Some(panes) = panes {
                    let before = std::mem::replace(&mut view.panes, panes.clone());
                    edits.record(Viewed::Panes(before), Viewed::Panes(panes));
                }
                if let Some(patch) = settings {
                    // The wire checked the patch against the defaults; the same fields check against these.
                    let next = view.settings.patched(&patch).map_err(bad_ask)?;
                    let before = std::mem::replace(&mut view.settings, next.clone());
                    edits.record(
                        Viewed::Settings(Box::new(before)),
                        Viewed::Settings(Box::new(next)),
                    );
                }
                // ADJ asks the provider for its other basis and a session pick for its other hours.
                if reload {
                    self.reload_pane(desk, pane);
                }
                let node = self.wire_view(desk, pane);
                let seq = self.changed(&node);
                if link.is_some() {
                    self.changed(&format!("desk/{desk}/layout"));
                }
                Ok(Changed::at(node).sequenced(seq).into())
            }
            AppVerb::SetWidth {
                desk,
                pane,
                width,
                spacing,
            } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let pane = pane
                    .or(row.primary_chart_pane_id)
                    .ok_or_else(|| Reply::refusal(Code::Pane, "no chart pane"))?;
                if row
                    .layout
                    .as_grid()
                    .and_then(|g| g.chart_pane(pane))
                    .is_none()
                {
                    return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
                }
                row.pane_views.entry(pane).or_default().bars = data::Paint::visible(width, spacing);
                Ok(Changed::at(self.wire_view(desk, pane)).into())
            }
            AppVerb::SetProvider {
                desk,
                pane,
                provider,
            } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let pane = pane
                    .or(row.primary_chart_pane_id)
                    .ok_or_else(|| Reply::refusal(Code::Pane, "no chart pane"))?;
                if holds(row, pane).is_none() {
                    return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
                }
                // The class its bars are of, on a chart alone.
                let chart = (row.layout.as_grid())
                    .and_then(|g| g.chart_pane(pane))
                    .map(|chart| chart.binding().symbol.class());
                if let Some(p) = provider
                    && let Some(why) = crate::wire::data::pin(self.trading.plane().as_ref(), p)
                        .map_err(crate::wire::data::read_refusal)?
                {
                    return Err(match chart {
                        Some(class) => {
                            crate::wire::data::read_refusal(taji_trading::hub::source::not_running(
                                taji_brokerage::DataProduct::Bars,
                                class,
                                p,
                                &why,
                            ))
                        }
                        None => Reply::refusal(Code::NotServed, why),
                    });
                }
                let layout = format!("desk/{desk}/layout");
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let view = row.pane_views.entry(pane).or_default();
                let moved = std::mem::replace(&mut view.provider, provider) != provider;
                if chart.is_none() {
                    trim_view(row, pane);
                    let seq = self.changed(&layout);
                    return Ok(Changed::at(layout).sequenced(seq).into());
                }
                if moved {
                    // The new pin judges a continuous afresh: what it trades
                    // as and whether it charts the contract were the old's.
                    self.trades_as.remove(&pane);
                    self.reload_pane(desk, pane);
                }
                let node = self.wire_view(desk, pane);
                let seq = self.changed(&node);
                if moved {
                    self.changed(&layout);
                }
                Ok(Changed::at(node).sequenced(seq).into())
            }
            AppVerb::NewDesk {
                name,
                instructions,
                founded,
                dry,
            } => Err(self.new_desk_by(name, instructions, founded, dry, crate::recipe::check)),
            AppVerb::DeskOrder { ids } => {
                if !self.desks.reorder(&ids) {
                    return Err(bad_ask("ids must name each desk once"));
                }
                self.persist_kv();
                let seq = self.changed("desks");
                Ok(Changed::at("desks").sequenced(seq).into())
            }
            AppVerb::Write { desk, file, body } => {
                self.seated(desk)?;
                let path = self.desk_dir(desk).ok_or_else(|| {
                    Reply::refusal(Code::Stateless, "the kernel holds no state directory")
                })?;
                crate::desks_dir::write_file(&path, &file, body.as_bytes())
                    .map_err(|e| crate::wire::written(&e))?;
                self.changed(&format!("desk/{desk}/{}", crate::wire::written_node(&file)));
                Ok(crate::wire::to_wire(crate::wire::DeskWritten {
                    desk: desk.to_string(),
                    bytes: body.len(),
                    file,
                }))
            }
            AppVerb::IndicatorWrite {
                desk,
                name,
                source,
                note,
            } => Err(self.indicator_write_by(desk, name, source, note, crate::customs::passed)),
            AppVerb::IndicatorSeat {
                desk,
                name,
                version,
            } => {
                let path = self.indicators_dir(desk)?;
                let customs = &self.indicator_host.customs;
                let ran = customs.current(Some(desk), &name).map(|v| v.n);
                let versions = crate::customs::seat(customs, desk, &path, &name, version)?;
                if ran != versions.seated {
                    self.custom_moved();
                    self.changed(&format!("desk/{desk}/indicators/{name}/versions"));
                    self.changed(&format!("desk/{desk}/catalog"));
                }
                Ok(crate::wire::to_wire(versions))
            }
            AppVerb::IndicatorCheck { desk, source } => {
                self.seated(desk)?;
                let (answer, pending) = mpsc::sync_channel(1);
                self.tokio_handle.spawn_blocking(move || {
                    let _ = answer.send(Reply::of(200, &crate::customs::check(&source)));
                });
                Err(Reply::later(pending))
            }
            AppVerb::IndicatorCompare { desk, ask } => {
                self.seated(desk)?;
                let (plane, host) = (self.trading.plane(), self.indicator_host.clone());
                let (answer, pending) = mpsc::sync_channel(1);
                self.tokio_handle.spawn_blocking(move || {
                    let now = taji_types::clock::now().as_second();
                    let _ = answer.send(crate::indicators::compare::answer(
                        &ask,
                        &host,
                        desk,
                        plane.as_ref(),
                        now,
                    ));
                });
                Err(Reply::later(pending))
            }
            AppVerb::Switch { desk } => {
                self.seated(desk)?;
                self.release_subscriptions();
                self.desks
                    .set_active(desk)
                    .map_err(|e| Reply::refusal(Code::Desk, e))?;
                self.persist_kv();
                // `turn` feeds the active desk's panes only, so a desk left
                // holds none and one never active since boot has none yet.
                self.resubscribe_chart_panes();
                self.changed("ui/active");
                Ok(crate::wire::to_wire(crate::wire::DeskRef {
                    desk: desk.to_string(),
                }))
            }
            AppVerb::Rename { desk, name } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                row.name = Some(name);
                self.changed(&format!("desk/{desk}/meta"));
                Ok(crate::wire::to_wire(crate::wire::DeskRef {
                    desk: desk.to_string(),
                }))
            }
            AppVerb::Note { desk, author, text } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                // NOT activity: a note is not a turn, so `last_active_at`
                // stays where the trader left it. The cadence pass sees the
                // notes change and writes `notes.jsonl`.
                row.notes.push(taji_pane_layout::Note {
                    at_utc: chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                        .timestamp(),
                    author,
                    text,
                });
                crate::desks_dir::cap_notes(&mut row.notes);
                let count = row.notes.len();
                self.changed(&format!("desk/{desk}/notes"));
                Ok(crate::wire::to_wire(crate::tree::NewNote {
                    count,
                    node: format!("desk/{desk}/notes"),
                }))
            }
            // A bound registered column is an indicator on the pane, so the
            // answer names its indicator node; `get/indicators` reads its values.
            AppVerb::SeriesAdd {
                desk,
                pane_id,
                dataset,
                column,
            } => {
                self.seated(desk)?;
                let bars = self
                    .pane_bars(desk, pane_id)
                    .ok_or_else(|| Reply::refusal(Code::Pane, format!("no pane {pane_id}")))?;
                let bound = crate::series::bind(&self.dataset_cache(), &dataset, column.as_deref())
                    .map_err(|e| crate::wire::series::refused(&e))?;
                let column = bound.table.columns[bound.column].clone();
                let record = taji_pane_layout::SeriesRecord {
                    id: taji_chart_objects::ObjectId::new(),
                    pane_id,
                    dataset,
                    column: column.clone(),
                };
                let name = format!(
                    "{}.{column}",
                    record
                        .dataset
                        .strip_prefix(taji_trading::hub::store::CUSTOM)
                        .unwrap_or(&record.dataset)
                );
                let aligned = crate::series::step_series(&name, &bound, &bars)
                    .points
                    .len();
                let id = record.id;
                let node = crate::tree::Tree::chart_path_in(
                    self.desks
                        .all()
                        .iter()
                        .find(|row| row.id == desk)
                        .ok_or_else(|| no_desk(desk))?,
                    pane_id,
                    &format!("indicators/{}", id.0),
                );
                self.series
                    .entry(desk)
                    .or_default()
                    .push((record.clone(), bound));
                if let Some(row) = self.desks.get_mut(desk) {
                    row.series.push(record);
                }
                self.frame_series(desk, pane_id);
                Ok(crate::wire::to_wire(crate::tree::NewSeriesBinding {
                    id: id.0.to_string(),
                    node,
                    aligned,
                }))
            }
            AppVerb::SeriesRemove { desk, id } => {
                self.seated(desk)?;
                self.remove_series(desk, id).ok_or_else(|| {
                    Reply::refusal(Code::Series, format!("no bound series {}", id.0))
                })?;
                Ok(Changed::at(format!("desk/{desk}/series")).into())
            }
            AppVerb::StudyRun { desk, spec } => {
                let setup = self.setup(desk)?;
                Err(self.studies.start(setup, *spec))
            }
            AppVerb::PlaybookRun {
                desk,
                run,
                chat,
                asked,
            } => {
                let setup = self.setup(desk)?;
                let wake = self.wake.clone();
                let opens = crate::playbooks::Opens {
                    chart: (self.desks.all().iter().find(|row| row.id == desk))
                        .and_then(|row| row.primary_chart_pane_id),
                    // Answered on this loop, as the wire's own `add_pane` is.
                    add: Box::new(move |body| {
                        let path = format!("/verb/desk/{desk}/layout/add_pane");
                        let body = body.to_string().into_bytes();
                        let mut sent =
                            crate::wire::in_process("POST", path, body, taji_plugin::Scope::Local);
                        (sent.chat, sent.asked) = (chat, asked);
                        let added = ask_loop(&wake, sent);
                        let answer: serde_json::Value =
                            serde_json::from_slice(&added.settled().body).unwrap_or_default();
                        answer["pane_ids"][0]
                            .as_u64()
                            .and_then(|id| u32::try_from(id).ok())
                            .ok_or_else(|| answer.to_string())
                    }),
                };
                Err(crate::playbooks::run(&self.studies, setup, *run, opens)?)
            }
            AppVerb::PlaybookWrite { desk, written } => {
                self.seated(desk)?;
                let dir = self.desk_dir(desk).ok_or_else(|| {
                    Reply::refusal(Code::Stateless, "the kernel holds no state directory")
                })?;
                let world = crate::plugin::readiness::World::now(&self.plugins);
                let ground = self.recipe_ground(&world);
                let saved = crate::playbooks::save(&dir, &written, &ground, desk)?;
                self.changed(&format!("desk/{desk}/playbooks/{}/versions", written.id));
                Ok(crate::wire::to_wire(saved))
            }
            AppVerb::PlaybookSeat {
                desk,
                playbook,
                version,
            } => {
                self.seated(desk)?;
                let dir = self.desk_dir(desk).ok_or_else(|| {
                    Reply::refusal(Code::Stateless, "the kernel holds no state directory")
                })?;
                let ran = crate::playbooks::seated(&dir, &playbook);
                let versions = crate::playbooks::seat(&dir, &playbook, version)?;
                if ran != versions.seated {
                    self.changed(&format!("desk/{desk}/playbooks/{playbook}/versions"));
                    self.changed(&format!("desk/{desk}/catalog"));
                }
                Ok(crate::wire::to_wire(versions))
            }
            AppVerb::TableCancel { desk, id } => {
                self.seated(desk)?;
                let run = self.studies.cancel_table(desk, &id.to_string())?;
                Ok(crate::wire::to_wire(run))
            }
            AppVerb::StudyCancel { desk, id } => {
                self.seated(desk)?;
                let run = self.studies.cancel(desk, &id.to_string())?;
                Ok(crate::wire::to_wire(run))
            }
            AppVerb::RecipeRead { desk } => {
                let held = (self.desks.all().iter())
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?;
                let dir = self.native.desk_dir(desk);
                Ok(crate::wire::to_wire(crate::recipe::of(
                    held,
                    dir.as_deref(),
                    &self.shelf(desk),
                )))
            }
            AppVerb::PaneStates { desk } => {
                let held = (self.desks.all().iter())
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?;
                let linked = self.data_linked();
                let world = crate::plugin::readiness::World::over(&self.plugins, &linked);
                let ground = self.recipe_ground(&world);
                Ok(crate::wire::to_wire(crate::recipe::pane_states(
                    held,
                    &self.shelf(desk),
                    &ground,
                    &|id| self.installed.seated_version(id, &linked),
                )))
            }
            AppVerb::StudyRead { desk, id } => {
                use crate::study::runs::{Studies, forming, today};
                self.seated(desk)?;
                let dir = self.native.desk_dir(desk);
                let mut runs = match id.map(|id| id.to_string()) {
                    None => self.studies.list(desk, dir.as_deref()).0,
                    Some(id) => {
                        let run =
                            (self.studies.one(desk, dir.as_deref(), &id)).ok_or_else(|| {
                                Reply::refusal(
                                    Code::NotFound,
                                    format!("no study {id} on this desk"),
                                )
                            })?;
                        if let Some(refused) = run.refused {
                            return Err(refused.into());
                        }
                        vec![run]
                    }
                };
                let answered = move |runs: Vec<_>| match id {
                    None => Reply::of(200, &Studies(runs)),
                    Some(_) => Reply::of(200, &runs[0]),
                };
                if !runs.iter().any(forming) {
                    return Err(answered(runs));
                }
                let plane = self.trading.plane();
                let host = self.indicator_host.clone();
                let (answer, pending) = std::sync::mpsc::sync_channel(1);
                std::thread::Builder::new()
                    .name("taji-study-today".into())
                    .spawn(move || {
                        let now = taji_types::clock::now().as_second();
                        let bars = crate::study::run::hub_bars(plane.as_ref(), now);
                        let rows = crate::study::events::hub_served(plane.as_ref(), now);
                        let lane = taji_script::Lane::start();
                        let reads = crate::study::feature::Reads {
                            bars: &bars,
                            rows: &rows,
                            host: &host,
                            desk,
                            lane: &lane,
                            now,
                        };
                        for run in runs.iter_mut().filter(|run| forming(run)) {
                            today(run, &reads);
                        }
                        let _ = answer.send(answered(runs));
                    })
                    .expect("spawn a study's read");
                Err(Reply::later(pending))
            }
            AppVerb::WatchAdd { desk, body } => {
                self.seated(desk)?;
                let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .timestamp();
                let annotations = &self
                    .desks
                    .all()
                    .iter()
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?
                    .annotations;
                let named = body.session.value().is_some();
                let (trigger, alert) =
                    crate::watches::adding(&crate::watches::holder(*body, annotations), now)
                        .map_err(bad_ask)?;
                let mut watch = crate::watches::new(trigger, alert, now);
                self.checked_watch(desk, &mut watch, named, now)?;
                let time_based = self.chart_time_based(desk);
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                if crate::watches::duplicate(&row.watches, &watch.trigger) {
                    return Err(Reply::refusal(Code::Duplicate, "the Desk holds that watch"));
                }
                let waiting =
                    crate::watches::relevel(&mut watch, &row.annotations, None, time_based, now);
                self.feed_watch(&mut watch);
                let (id, source, refused) = (watch.id, watch.source.clone(), watch.refused.clone());
                let level = watch.level;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                row.watches.push(watch);
                self.changed(&format!("desk/{desk}/watches"));
                Ok(crate::wire::to_wire(crate::watches::NewWatch {
                    id: id.to_string(),
                    node: format!("desk/{desk}/watches/{id}"),
                    source,
                    refused,
                    level,
                    waiting: waiting.map(|why| match why {
                        crate::watches::Unready::Waiting(why)
                        | crate::watches::Unready::Refused(why) => why,
                    }),
                }))
            }
            AppVerb::WatchEdit { desk, id, patch } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let watch = row
                    .watches
                    .iter_mut()
                    .find(|watch| watch.id == id)
                    .ok_or_else(|| Reply::refusal(Code::Watch, format!("no watch {id}")))?;
                let mut edited = watch.clone();
                let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .timestamp();
                crate::watches::edit(&mut edited, &patch, now).map_err(bad_ask)?;
                let drawing = matches!(
                    &edited.trigger,
                    taji_pane_layout::desk::Trigger::Level {
                        condition: taji_pane_layout::desk::Condition::Drawing { .. },
                        ..
                    }
                );
                // A patch without `session` keeps the row's; a drawing re-reads its chart's.
                let named = !patch.session.is_absent() || !drawing;
                self.checked_watch(desk, &mut edited, named, now)?;
                self.feed_watch(&mut edited);
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                if let Some(watch) = row.watches.iter_mut().find(|watch| watch.id == id) {
                    *watch = edited;
                }
                self.changed(&format!("desk/{desk}/watches"));
                Ok(Changed::at(format!("desk/{desk}/watches/{id}")).into())
            }
            AppVerb::WatchPause { desk, id } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let watch = row
                    .watches
                    .iter_mut()
                    .find(|watch| watch.id == id)
                    .ok_or_else(|| Reply::refusal(Code::Watch, format!("no watch {id}")))?;
                crate::watches::pause(watch).map_err(|why| Reply::refusal(Code::NotActive, why))?;
                self.changed(&format!("desk/{desk}/watches"));
                Ok(Changed::at(format!("desk/{desk}/watches/{id}")).into())
            }
            AppVerb::WatchRemove { desk, id } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let before = row.watches.len();
                row.watches.retain(|watch| watch.id != id);
                if row.watches.len() == before {
                    return Err(Reply::refusal(Code::Watch, format!("no watch {id}")));
                }
                self.changed(&format!("desk/{desk}/watches"));
                Ok(crate::wire::to_wire(crate::watches::Unwatched {
                    removed: id.to_string(),
                }))
            }
            AppVerb::WatchClone { desk, ids } => {
                self.seated(desk)?;
                let time_based = self.chart_time_based(desk);
                let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .timestamp();
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let mut copies = crate::watches::clone(
                    &row.watches,
                    &ids,
                    &row.annotations,
                    time_based,
                    now,
                    &self.indicator_host,
                    desk,
                )
                .map_err(|why| {
                    if why.starts_with("no watch") {
                        Reply::refusal(Code::Watch, why)
                    } else {
                        bad_ask(why)
                    }
                })?;
                for watch in &mut copies {
                    self.feed_watch(watch);
                }
                let ids: Vec<String> = copies.iter().map(|watch| watch.id.to_string()).collect();
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                row.watches.extend(copies);
                let node = format!("desk/{desk}/watches");
                self.changed(&node);
                Ok(crate::wire::to_wire(crate::watches::ClonedWatches {
                    ids,
                    node,
                }))
            }
            AppVerb::WatchRead { desk, ids, at_utc } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                crate::watches::mark_read(&mut row.watches, ids.as_deref(), at_utc)
                    .map_err(|why| Reply::refusal(Code::Watch, why))?;
                let node = format!("desk/{desk}/watches");
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::WatchClearLog { desk } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                crate::watches::clear_log(&mut row.watches);
                let node = format!("desk/{desk}/watches");
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::Watchlist { desk, mut edit } => {
                self.seated(desk)?;
                let dir = self.native.desk_dir(desk);
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                crate::watchlist::labelled(&mut edit, &row.watchlists.columns, dir.as_deref())?;
                let node = format!("desk/{desk}/watchlist");
                let removed =
                    crate::watchlist::apply(&mut row.watchlist, &mut row.watchlists, edit)?;
                let seq = self.changed(&node);
                Ok(match removed {
                    Some(row) => crate::wire::to_wire(crate::watchlist::Unlisted {
                        removed: row.to_string(),
                        seq,
                    }),
                    None => Changed::at(node).sequenced(seq).into(),
                })
            }
            AppVerb::SymbolNotes { desk, edit } => {
                self.seated(desk)?;
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let node = format!("desk/{desk}/symbol_notes");
                let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                    .timestamp();
                let answer = crate::symbol_notes::apply(&mut row.symbol_notes, &node, edit, now)?;
                self.changed(&node);
                Ok(answer)
            }
            AppVerb::LayoutAdd {
                desk,
                name,
                arrangement,
                scope,
            } => {
                let arrangement = arrangement
                    .map(|input| {
                        taji_chart_objects::ingest_chart_command(
                            taji_chart_objects::agent_command::TOOL_SET_LAYOUT,
                            &input,
                        )
                        .map_err(|rejection| crate::wire::refused(&rejection))
                    })
                    .transpose()?;
                let id = self.add_layout(desk, name)?;
                if let Some(command) = arrangement
                    && let Err(why) = self.wire_layout(desk, scope, None, command)
                {
                    self.remove_layout(desk, id)?;
                    return Err(bad_ask(why));
                }
                let node = format!("desk/{desk}/layouts");
                self.changed(&node);
                self.changed(&format!("desk/{desk}/layout"));
                Ok(crate::wire::to_wire(crate::tree::NewLayout { id, node }))
            }
            AppVerb::LayoutPick { desk, id } => {
                let node = format!("desk/{desk}/layouts");
                if self.pick_layout(desk, id)? {
                    self.changed(&format!("desk/{desk}/layout"));
                }
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::LayoutRename { desk, id, name } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                let slot = row
                    .layouts
                    .iter_mut()
                    .find(|slot| slot.id == id)
                    .ok_or_else(|| Reply::refusal(Code::Layout, format!("no layout {id}")))?;
                slot.name = name;
                let node = format!("desk/{desk}/layouts");
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::LayoutOrder { desk, ids } => {
                let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
                if !row.reorder_layouts(&ids) {
                    return Err(bad_ask("ids must name each layout once"));
                }
                let node = format!("desk/{desk}/layouts");
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::LayoutCopy { desk, name } => {
                let id = self.copy_layout(desk, name)?;
                let node = format!("desk/{desk}/layouts");
                self.changed(&node);
                self.changed(&format!("desk/{desk}/layout"));
                Ok(crate::wire::to_wire(crate::tree::NewLayout { id, node }))
            }
            AppVerb::LayoutRemove { desk, id } => {
                let node = format!("desk/{desk}/layouts");
                if self.remove_layout(desk, id)? {
                    self.changed(&format!("desk/{desk}/layout"));
                }
                self.changed(&node);
                Ok(Changed::at(node).into())
            }
            AppVerb::Delete { desk } => {
                self.seated(desk)?;
                let was_active = Some(desk) == self.desks.active_id();
                self.delete_desk(desk)
                    .map_err(|e| Reply::refusal(Code::Desk, e))?;
                self.persist_kv();
                if was_active {
                    self.resubscribe_chart_panes();
                    self.changed("ui/active");
                }
                for path in crate::wire::forget_desk(
                    desk,
                    &mut self.cursor,
                    &mut self.point,
                    &mut self.takeaways,
                    &mut self.sources,
                ) {
                    self.changed(path);
                }
                Ok(crate::wire::to_wire(crate::wire::DeskRef {
                    desk: desk.to_string(),
                }))
            }
            AppVerb::Snapshot { dir } => {
                // The writer the quit path takes, on the same tree: a client
                // gets the recording without ending the process for it.
                let files = self
                    .tree()
                    .ok_or_else(|| Reply::refusal(Code::Desk, "no desk"))?
                    .write(&dir, self.trading_node().as_ref())
                    .map_err(|e| Reply::refusal(Code::Io, format!("{}: {e}", dir.display())))?;
                Ok(crate::wire::to_wire(crate::wire::Recorded {
                    dir: dir.display().to_string(),
                    files,
                }))
            }
            AppVerb::Report(ask) => {
                // The Desk the report names, else the active one; no Desk at
                // all is a report without `tree/`.
                let desk = ask.desk_id.or(self.desks.active_id());
                let tree = match desk {
                    Some(id) => Some(self.tree_of(id).ok_or_else(|| no_desk(id))?),
                    None => None,
                };
                let trading = self.trading_node();
                crate::report::write(
                    &taji_persist::state_dir(),
                    taji_types::clock::system_now(),
                    &ask,
                    desk,
                    &self.linked(),
                    |dir| {
                        tree.as_ref()
                            .map_or(Ok(Vec::new()), |tree| tree.write(dir, trading.as_ref()))
                    },
                )
                .map(crate::wire::to_wire)
            }
            AppVerb::Quit { stop_exits } => {
                let held = self.busy().held;
                if !stop_exits && !held.is_empty() {
                    let (n, list) = (held.len(), held.join(", "));
                    let reason = if n == 1 {
                        format!(
                            "Taji holds 1 exit: {list}. It is not sent while Taji is closed; positions stay open"
                        )
                    } else {
                        format!(
                            "Taji holds {n} exits: {list}. They are not sent while Taji is closed; positions stay open"
                        )
                    };
                    return Err(Reply::refusal_with(
                        Code::HoldsExits,
                        reason,
                        serde_json::json!({ "held": held }),
                    ));
                }
                self.quit_requested = true;
                Ok(crate::wire::to_wire(crate::wire::Quitting { quit: true }))
            }
            AppVerb::Gone { client } => {
                let gone = self.previews.gone(&client);
                let reverted = self.revert_previews(gone);
                Ok(crate::wire::to_wire(crate::wire::Departed { reverted }))
            }
            // The link lock: a credential verb waits for no link in flight.
            AppVerb::Link(ref verb) if verb.locked() && self.linking.in_flight().is_some() => {
                Err(self.linking.refusal().expect("the lock is held"))
            }
            // Nor for a vault derive in flight, but the lock: it wins over an
            // unlock and waits for a mint or a rekey.
            AppVerb::Link(ref verb)
                if verb.locked()
                    && *verb != LinkVerb::Lock
                    && self.vaulting.in_flight().is_some() =>
            {
                Err(self.vaulting.refusal().expect("one derives"))
            }
            AppVerb::Link(LinkVerb::Lock) => match self.vaulting.lock() {
                Some(pending) => Err(crate::wire::Reply::later(pending)),
                None => self.link_verb(LinkVerb::Lock).map_err(link_refusal),
            },
            AppVerb::Link(
                verb @ (LinkVerb::Mint { .. }
                | LinkVerb::Unlock { .. }
                | LinkVerb::UnlockDevice
                | LinkVerb::EnrollDevice { .. }
                | LinkVerb::Rekey { .. }
                | LinkVerb::Prove { .. }),
            ) => Err(self.vault_derive(verb)),
            AppVerb::Link(
                verb @ (LinkVerb::Venue { .. }
                | LinkVerb::VenueOauth { .. }
                | LinkVerb::PluginOauth { .. }
                | LinkVerb::VenueStart { .. }
                | LinkVerb::VenueRedetect),
            ) => Err(self.link_ceremony(verb)),
            AppVerb::Link(LinkVerb::VenueCancel) => self.cancel_link(),
            // Synchronous, and it blocks: the vendor is asked about the key
            // before it is sealed, and only its yes seals it. No ceremony and
            // no arm — the frame dirties `link`'s memo, so it and the hub's
            // seat are the whole rebuild.
            AppVerb::Link(LinkVerb::DataLink { provider, key, .. }) => {
                let runtime = self.tokio_handle.clone();
                let mut classes = None;
                // Held until the hub reseats on the checked key; every return
                // before that, a failed seal's 409 among them, drops it.
                let mut checked = None;
                // The hub's own stream probes an open cluster: a second socket
                // on one kills one.
                let hub = self.trading.plane().held();
                let linked =
                    crate::data::budget::link_gate(&taji_persist::state_dir(), provider, || {
                        crate::entitlements::data_key::link(provider, &key, |key| {
                            if let Some((verdict, plan, record)) = taji_trading::hub::check(
                                &runtime,
                                self.plugins.vendors(),
                                provider,
                                key,
                                hub.as_deref(),
                            ) {
                                classes = plan;
                                checked = Some(record);
                                verdict
                            } else {
                                taji_trading::hub::KeyVerdict::Refused(format!(
                                    "{} checks no key",
                                    provider.wire()
                                ))
                            }
                        })
                    })?;
                let verdict = linked.map_err(|_| {
                    self.failed("link", "vault");
                    Reply::refusal(Code::Vault, "the vault would not open")
                })?;
                if let Some((word, reply)) = crate::entitlements::data_key::refusal(&verdict) {
                    let reason = match &verdict {
                        taji_trading::hub::KeyVerdict::Refused(words) => Some(words.as_str()),
                        _ => None,
                    };
                    self.linking
                        .landed("data/link", provider.wire(), Some(word), reason);
                    self.failed("link", word);
                    return Err(reply);
                }
                self.linking
                    .landed("data/link", provider.wire(), None, None);
                // The running hub seats the key as boot would: no relaunch.
                if let Some(classes) = classes {
                    if let Some(hub) = hub {
                        hub.link(provider, vault::session().as_ref(), classes);
                    }
                    self.changed("link");
                    self.resubscribe_chart_panes();
                    let grants =
                        taji_trading::hub::grants::Grants::load(&taji_persist::state_dir());
                    return Ok(crate::wire::to_wire(link::DataLinked {
                        changed: crate::wire::Changed::at("link"),
                        tier: Some(link::classes(&grants, provider)),
                    }));
                }
                if let Some(hub) = hub {
                    hub.link_probed(provider, vault::session().as_ref());
                }
                self.changed("link");
                self.resubscribe_chart_panes();
                Ok(crate::wire::to_wire(link::DataLinked {
                    changed: crate::wire::Changed::at("link"),
                    tier: None,
                }))
            }
            // The option goes off first, so its source stops what the sign-in serves; the sign-out
            // can wait on that stop, so it answers off the loop.
            AppVerb::Link(LinkVerb::DataSignOut { provider, option }) => {
                let hub = (self.trading.plane().held())
                    .filter(|hub| hub.option_signed_in(provider, option))
                    .ok_or_else(|| link_refusal(Code::NotSignedIn))?;
                let settings = self.settings.ok_or_else(|| {
                    Reply::refusal(Code::Io, "no settings to switch the option off in")
                })?;
                let key = format!("data.{}.{option}", provider.wire());
                if !settings.keep(&key, serde_json::Value::Bool(false), &self.changes) {
                    return Err(Reply::refusal(Code::Io, format!("{key} was not kept")));
                }
                self.trading.plane().switch_data();
                self.data_switched();
                self.changed("link");
                let (answer, pending) = mpsc::sync_channel(1);
                let changes = self.changes.clone();
                let small = self.small.clone();
                self.tokio_handle.spawn(async move {
                    let reply = match hub.option_sign_out(provider, option).await {
                        Ok(()) => {
                            if let Some(small) = small {
                                let mut held = small
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                held.link = None;
                                held.generation += 1;
                            }
                            changes.send(taji_trading::ModelEvent::Changed {
                                path: "link".into(),
                            });
                            Reply::of(
                                200,
                                &link::DataSignedOut {
                                    provider: provider.wire().to_string(),
                                    option,
                                },
                            )
                        }
                        Err(e) => Reply::refusal(Code::Vendor, e),
                    };
                    let _ = answer.send(reply);
                });
                Err(Reply::later(pending))
            }
            // The refusal in one word, as a status (`link_refusal`).
            AppVerb::Link(verb) => self.link_verb(verb).map_err(link_refusal),
            AppVerb::DisplayTz(tz) => {
                let target = self.desks.primary_chart_pane_id();
                let grid = self
                    .desks
                    .active_mut()
                    .and_then(|desk| desk.layout.as_grid_mut());
                // The zone is set and the node changed whatever the outcome.
                let name = tz_name(&tz).to_string();
                let _ = commit_display_tz(&mut self.display_tz, grid, target, tz);
                self.changed("ui/display_tz");
                Ok(crate::wire::to_wire(crate::wire::DisplayZoneSet {
                    display_tz: name,
                }))
            }
            AppVerb::Stage(stage) => {
                self.stage = stage;
                self.changed("ui/stage");
                Ok(crate::wire::to_wire(crate::wire::StageSet { stage }))
            }
            AppVerb::Cursor {
                desk,
                pane,
                time,
                price,
                selection,
            } => {
                let row = self
                    .desks
                    .all()
                    .iter()
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?;
                if row
                    .layout
                    .as_grid()
                    .and_then(|g| g.chart_pane(pane))
                    .is_none()
                {
                    return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
                }
                self.cursor = crate::wire::Crosshair {
                    desk: Some(desk.to_string()),
                    pane: Some(pane),
                    time,
                    price,
                    selection: Some(selection),
                    at_utc: Some(
                        chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                            .timestamp(),
                    ),
                };
                self.changed("ui/cursor");
                Ok(crate::wire::to_wire(&self.cursor))
            }
            AppVerb::Point {
                desk,
                pane,
                time,
                price,
                label,
            } => {
                let row = self
                    .desks
                    .all()
                    .iter()
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?;
                let pane = pane
                    .or(row.primary_chart_pane_id)
                    .ok_or_else(|| Reply::refusal(Code::Pane, "no chart pane"))?;
                if row
                    .layout
                    .as_grid()
                    .and_then(|g| g.chart_pane(pane))
                    .is_none()
                {
                    return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
                }
                self.point = crate::wire::Pointer {
                    desk: Some(desk.to_string()),
                    pane: Some(pane),
                    time: Some(time),
                    price: Some(price),
                    label,
                    at_utc: Some(
                        chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                            .timestamp(),
                    ),
                };
                self.changed("ui/point");
                Ok(crate::wire::to_wire(&self.point))
            }
            AppVerb::Unpoint => {
                self.point = crate::wire::Pointer::default();
                self.changed("ui/point");
                Ok(crate::wire::to_wire(&self.point))
            }
            AppVerb::Takeaway { desk, ask, chat } => {
                let row = self
                    .desks
                    .all()
                    .iter()
                    .find(|row| row.id == desk)
                    .ok_or_else(|| no_desk(desk))?;
                let grid = row.layout.as_grid();
                let takeaway = crate::wire::takeaway_of(
                    ask,
                    chat,
                    |p| grid.and_then(|g| g.pane(p)).is_some(),
                    |p| grid.and_then(|g| g.chart_pane(p)).is_some(),
                    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                        .timestamp(),
                )?;
                for path in self.takeaways.post(desk, takeaway) {
                    self.changed(&path);
                }
                Ok(crate::wire::to_wire(self.takeaways.of(desk)))
            }
            AppVerb::Untakeaway { desk, at_utc } => {
                if let Some(desk) = desk {
                    self.seated(desk)?;
                }
                for path in self.takeaways.clear(desk, at_utc) {
                    self.changed(&path);
                }
                Ok(crate::wire::to_wire(
                    desk.map_or_else(Default::default, |desk| self.takeaways.of(desk)),
                ))
            }
            AppVerb::TakeawayRead { desk } => {
                self.seated(desk)?;
                Ok(crate::wire::to_wire(self.takeaways.of(desk)))
            }
            AppVerb::Sources { desk, ask, chat } => {
                if !self.desks.all().iter().any(|row| row.id == desk) {
                    return Err(no_desk(desk));
                }
                self.sources = crate::wire::ToolSources {
                    desk: ask.desk,
                    items: ask.items,
                    chat,
                    at_utc: Some(
                        chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
                            .timestamp(),
                    ),
                };
                self.changed("ui/sources");
                Ok(crate::wire::to_wire(&self.sources))
            }
            AppVerb::Unsources => {
                self.sources = crate::wire::ToolSources::default();
                self.changed("ui/sources");
                Ok(crate::wire::to_wire(&self.sources))
            }
        }
    }

    /// The Desk `id` names, or the 404 a client gets for one the list does not
    /// hold — the wire parses the uuid, this decides whether it is a node.
    /// Shelve `desk`'s active layout and open a new one at the end of the
    /// strip over one live chart pane on the focused chart's symbol and
    /// timeframe; answers the new layout's id.
    fn add_layout(
        &mut self,
        desk: DeskId,
        name: Option<String>,
    ) -> Result<u32, crate::wire::Reply> {
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        let focused = row.resolve_extra_pane_binding();
        let binding = taji_chart::ChartBinding::new(focused.symbol, focused.timeframe);
        self.shelve_layout(desk);
        let pane_id = self.desks.mint_pane_id();
        let mut pane = ChartPane::new(pane_id, ChartEngine::new(800.0, 600.0), binding.clone());
        pane.set_binding(binding.clone());
        pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
        pane.set_atomic_load_received(false);
        pane.set_pipeline_subscription(Box::new(subscribe_born(
            &self.pipeline,
            self.settings,
            &binding,
        )));
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        let id = row.open_layout(name);
        row.install_single(pane_id, Box::new(pane));
        self.stamp_session(desk, pane_id);
        self.bind_default_indicator(desk, pane_id);
        Ok(id)
    }

    /// Open a copy of `desk`'s active layout at the end of the strip and make
    /// it active; answers its id. A copy that will not restore is removed.
    fn copy_layout(
        &mut self,
        desk: DeskId,
        name: Option<String>,
    ) -> Result<u32, crate::wire::Reply> {
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        let shelf = taji_pane_layout::persist::capture_shelf(row);
        let from = row
            .layouts
            .iter()
            .find(|slot| slot.shelved.is_none())
            .map(|slot| slot.name.clone())
            .unwrap_or_default();
        let copy = shelf.copied(|| self.desks.mint_pane_id());
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        let id = row.open_layout(Some(name.unwrap_or_else(|| format!("{from} copy"))));
        if let Some(slot) = row.layouts.last_mut() {
            slot.shelved = Some(copy);
        }
        if let Err(why) = self.pick_layout(desk, id) {
            if let Some(row) = self.desks.get_mut(desk) {
                row.layouts.retain(|slot| slot.id != id);
            }
            return Err(why);
        }
        Ok(id)
    }

    /// Make layout `id` the active one; `false` when it already was. A
    /// shelved record that will not restore puts the one picked from back.
    fn pick_layout(&mut self, desk: DeskId, id: u32) -> Result<bool, crate::wire::Reply> {
        let row = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .ok_or_else(|| no_desk(desk))?;
        let slot = row
            .layouts
            .iter()
            .find(|slot| slot.id == id)
            .ok_or_else(|| crate::wire::Reply::refusal(Code::Layout, format!("no layout {id}")))?;
        if slot.shelved.is_none() {
            return Ok(false);
        }
        let from = row.active_layout();
        self.shelve_layout(desk);
        if let Err(e) = self.unshelve_layout(desk, id) {
            log::warn!("layouts: desk {desk} layout {id} did not restore ({e})");
            if let Some(from) = from
                && let Err(e) = self.unshelve_layout(desk, from)
            {
                log::error!("layouts: desk {desk} layout {from} did not come back ({e})");
            }
            return Err(crate::wire::Reply::refusal(Code::Restore, e));
        }
        Ok(true)
    }

    /// Drop layout `id`; the active one hands over to its left neighbour,
    /// else its right. `true` when the active grid changed.
    fn remove_layout(&mut self, desk: DeskId, id: u32) -> Result<bool, crate::wire::Reply> {
        let row = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .ok_or_else(|| no_desk(desk))?;
        if !row.layouts.iter().any(|slot| slot.id == id) {
            return Err(crate::wire::Reply::refusal(
                Code::Layout,
                format!("no layout {id}"),
            ));
        }
        let next = row.neighbour_of(id).ok_or_else(|| {
            crate::wire::Reply::refusal(
                Code::LastLayout,
                "the desk's last layout cannot be removed",
            )
        })?;
        let was_active = row.active_layout() == Some(id);
        if was_active {
            self.pick_layout(desk, next)?;
        }
        let row = self.desks.get_mut(desk).ok_or_else(|| no_desk(desk))?;
        let dropped: Vec<PaneId> = row
            .layouts
            .iter()
            .find(|slot| slot.id == id)
            .and_then(|slot| slot.shelved.as_ref())
            .map_or_else(Vec::new, taji_pane_layout::persist::ShelvedLayout::pane_ids);
        row.layouts.retain(|slot| slot.id != id);
        for &pane in &dropped {
            self.agent_props.remove(&(desk, pane));
        }
        if !dropped.is_empty()
            && let Some(settings) = self.settings
        {
            settings.sweep_panes(desk, &dropped, &self.changes);
        }
        Ok(was_active)
    }

    /// Put `desk`'s active layout away and tear its panes down: their
    /// subscriptions drop with them. Its answers' views stay with the Desk.
    fn shelve_layout(&mut self, desk: DeskId) {
        if let Some(row) = self.desks.get_mut(desk) {
            let views = answers_views(row);
            for pane in views.keys() {
                row.pane_views.remove(pane);
            }
            drop(row.shelve());
            row.pane_views = views;
        }
    }

    /// Restore shelved layout `id` on the boot path: its panes built in
    /// skeleton, indicators rebound and counted, live panes subscribed and
    /// frozen ones loaded.
    fn unshelve_layout(
        &mut self,
        desk: DeskId,
        id: u32,
    ) -> Result<(), taji_pane_layout::RestoreError> {
        use taji_pane_layout::persist::IndicatorRecord;

        let Some(shelf) = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .and_then(|row| row.layouts.iter().find(|slot| slot.id == id))
            .and_then(|slot| slot.shelved.as_ref())
        else {
            return Ok(());
        };
        let (panes, intents) = restored_panes(desk, &shelf.panes, 800.0, 600.0, &self.display_tz);
        let host = &mut self.indicator_host;
        let mut rebind = |rec: &IndicatorRecord| rebind_indicator(host, desk, rec);
        let Some(row) = self.desks.get_mut(desk) else {
            return Ok(());
        };
        let views = answers_views(row);
        if let Some(restored) = row.unshelve(id, panes, &mut rebind) {
            restored?;
        }
        row.pane_views.extend(views);
        self.start_restored(desk, &intents);
        Ok(())
    }

    /// Start `desk`'s restored chart panes: live ones subscribed, frozen ones
    /// loaded.
    fn start_restored(&mut self, desk: DeskId, intents: &[PaneIntent]) {
        for intent in intents {
            match intent.window {
                Some(window) => self.spawn_restored_frozen_load(
                    desk,
                    intent.pane_id,
                    intent.symbol.clone(),
                    intent.timeframe,
                    window,
                    intent.window_label.clone(),
                ),
                None => {
                    let key =
                        self.pane_key(Some(desk), intent.pane_id, &intent.symbol, intent.timeframe);
                    let paint = self.pane_paint(Some(desk), intent.pane_id);
                    let handle = self.pipeline.subscribe_from(key, None, paint);
                    if let Some(pane) = self
                        .desks
                        .get_mut(desk)
                        .and_then(|row| row.layout.as_grid_mut())
                        .and_then(|grid| grid.chart_pane_mut(intent.pane_id))
                    {
                        pane.set_pipeline_subscription(Box::new(handle));
                    }
                }
            }
        }
    }

    /// Whether `desk`'s chart pane is drawn over time: a drawing's alert
    /// reads bar indices, which a brick style's are not.
    fn chart_time_based(&self, desk: DeskId) -> bool {
        self.desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .and_then(|row| row.pane_views.get(&row.primary_chart_pane_id?))
            .is_none_or(|view| time_based(view.style))
    }

    /// `desk`'s chart pane's interval, a move's when its watch names none.
    fn chart_interval(&self, desk: DeskId) -> Timeframe {
        self.desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .and_then(|row| row.layout.as_grid()?.chart_pane(row.primary_chart_pane_id?))
            .map_or_else(
                || default_symbol_timeframe_from_env().1,
                |pane| pane.binding().timeframe,
            )
    }

    /// The session `trigger`'s chart reads: the primary chart pane's pick when
    /// that chart is on the trigger's symbol (at the trigger's interval, absent
    /// the pane's), else the last session chosen for its class
    /// ([`data::chart_default_session`]).
    fn chart_session(
        &self,
        desk: DeskId,
        trigger: &taji_pane_layout::desk::Trigger,
    ) -> taji_pane_layout::desk::BarSession {
        let taji_pane_layout::desk::Trigger::Level {
            symbol, interval, ..
        } = trigger
        else {
            return taji_pane_layout::desk::BarSession::Regular;
        };
        let tf = interval
            .as_deref()
            .and_then(Timeframe::from_word)
            .unwrap_or_else(|| self.chart_interval(desk));
        let pick = self
            .desks
            .all()
            .iter()
            .find(|row| row.id == desk)
            .and_then(|row| {
                let pane = row.primary_chart_pane_id?;
                (row.layout.as_grid()?.chart_pane(pane)?.binding().symbol == *symbol)
                    .then(|| row.pane_views.get(&pane)?.session)?
            });
        crate::watches::chart_session(symbol, tf, pick, self.settings)
    }

    fn seated(&self, id: DeskId) -> Result<(), crate::wire::Reply> {
        if self.desks.all().iter().any(|row| row.id == id) {
            return Ok(());
        }
        Err(no_desk(id))
    }

    /// Whether `request` waits: an exit through a trading flight,
    /// and a plugin's held verb through one or while another runs.
    fn holds(&self, request: &crate::wire::Request) -> bool {
        let plugin_held = request.method == "POST"
            && (request.path.strip_prefix("/verb/"))
                .is_some_and(|target| self.plugins.held(target));
        self.trading.settling() && (crate::wire::waits_out_a_flight(request) || plugin_held)
            || self.plugins.holding() && plugin_held
    }

    /// Every request held through the flight that just settled, or behind a
    /// plugin's held verb that returned, in [`crate::wire::Held::drain_for`]'s
    /// order, until one starts another flight or runs on.
    fn answer_held(&mut self) {
        let seated = self.trading.bound().into_keys().collect();
        let mut held = std::mem::take(&mut self.held);
        held.drain_for(&seated, |request, reply| {
            let _ = reply.send(self.answer_wire(&request));
            self.trading.settling() || self.plugins.holding()
        });
        self.held = held;
    }

    /// One app-level path on `/ws/live`. Above a Desk (`ui/active`) or on
    /// one (`desk/<id>/meta`) — never a node the model owns. The `seq` its
    /// last frame carries: the undo node's where one follows, the book's
    /// where it moves what the book reads.
    fn changed(&self, path: &str) -> u64 {
        if Self::moves_link(path) {
            self.dirty_link();
        }
        self.carry(path);
        let seq = self.changes.send(taji_trading::ModelEvent::Changed {
            path: path.to_string(),
        });
        let seq = match crate::undo_arbitration::moves_undo(path) {
            Some(desk) if self.undo_moved(desk) => {
                self.changes.send(taji_trading::ModelEvent::Changed {
                    path: format!("desk/{desk}/undo"),
                })
            }
            _ => seq,
        };
        self.frame_book(path, seq)
    }

    /// Whether `desk`'s undo answer differs from the one last framed, now
    /// kept as framed: a pan or zoom records no step and moves no focus, so
    /// it leaves the window's Undo where it was.
    fn undo_moved(&self, desk: &str) -> bool {
        let now = (self.desks.active())
            .filter(|active| active.id.to_string() == desk)
            .and_then(|active| crate::undo_arbitration::identity(active, &self.pane_edits));
        let mut framed = self.undo_framed.borrow_mut();
        let was = match now {
            Some(now) => framed.insert(desk.to_string(), now),
            None => framed.remove(desk),
        };
        was != now
    }

    /// What Quit would stop: each plugin's pushed busy items, and what the
    /// trading root holds itself on each account's alias.
    fn busy(&self) -> crate::wire::Running {
        let held = self.trading.bridge.as_ref().map(|bridge| {
            let alias = |account: &str| {
                (bridge.accounts.iter())
                    .find(|row| row.id == account && !row.alias.is_empty())
                    .map_or_else(|| account.to_string(), |row| row.alias.clone())
            };
            bridge.root.holding(&alias)
        });
        crate::wire::Running {
            running: self.plugins.busy(),
            held: held.unwrap_or_default(),
        }
    }

    /// A frame on `busy`, what Quit would stop.
    fn frame_busy(&self) {
        self.changes.send(taji_trading::ModelEvent::Changed {
            path: "busy".to_string(),
        });
    }

    /// What a `data.<provider>` switch moves once the hub routes as it says:
    /// `link`'s memo, the charts' feeds, the readiness frames.
    fn data_switched(&mut self) {
        self.dirty_link();
        self.resubscribe_chart_panes();
        self.frame_readiness();
    }

    /// Frames on `plugins`, `catalog` and the active Desk's layout and
    /// catalog, whose rows' and panes' readiness reads the links and the
    /// `data.<provider>` switches.
    fn frame_readiness(&self) {
        let desk = self.desks.active_id();
        let desk_paths = desk.into_iter().flat_map(|desk| {
            [
                format!("desk/{desk}/layout"),
                format!("desk/{desk}/catalog"),
            ]
        });
        for path in ["plugins", "catalog"]
            .map(String::from)
            .into_iter()
            .chain(desk_paths)
        {
            self.changes
                .send(taji_trading::ModelEvent::Changed { path });
        }
    }

    /// What a recipe is checked against now: the chart the active Desk binds
    /// takes the place of a pane naming none.
    fn recipe_ground<'a>(
        &'a self,
        world: &'a crate::plugin::readiness::World,
    ) -> crate::recipe::Ground<'a> {
        let chart = new_desk_binding(self.desks.active());
        crate::recipe::Ground {
            world,
            host: &self.indicator_host,
            chart: (chart.symbol, chart.timeframe),
            settings: self.settings,
            now: chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
        }
    }

    /// `seq`, or a `trading/book` frame's past it when a frame on `path`
    /// moves what the book reads: the book is built on ask, so its frame
    /// follows its input's, once whatever stage a reader asks.
    fn frame_book(&self, path: &str, seq: u64) -> u64 {
        // `held` moves with the exits and each account's orders (its chases).
        if path == "trading/exits" || path.starts_with("trading/") && path.ends_with("/orders") {
            self.frame_busy();
        }
        if path == "link" {
            self.frame_readiness();
        }
        if Self::moves_book(path) {
            self.changes.send(taji_trading::ModelEvent::Changed {
                path: crate::wire::book::NODE.to_string(),
            })
        } else {
            seq
        }
    }

    /// The node a frame on `path` carries, stored before the frame is sent:
    /// `link` as `GET /read/link` answers it, under the generation read
    /// BEFORE composing, so a settings switch written meanwhile makes it stale
    /// ([`crate::wire::settings::intercept`]); `ui` on its two fields. Any
    /// other path (`ui/cursor`, `ui/point`, `ui/active`) leaves the cell.
    fn carry(&self, path: &str) {
        let Some(small) = &self.small else {
            return;
        };
        match path {
            "link" => crate::wire::ws::carry_link(small, || {
                let at = Instant::now();
                let (link, _) = self.root_link(false);
                if telemetry::timing_on() {
                    log::debug!(
                        target: telemetry::TIMING,
                        "carry: link composed in {:.3} ms",
                        at.elapsed().as_secs_f64() * 1000.0
                    );
                }
                link
            }),
            "ui/display_tz" | "ui/stage" => {
                small.lock().expect("never poisoned").ui =
                    Some(crate::wire::to_wire(self.root_ui()));
            }
            _ => {}
        }
    }

    /// The same, for a path whose verb was accepted and then refused. `err` is
    /// one tag word — a credential's refusal never carries the credential.
    fn failed(&self, path: &str, err: &str) -> u64 {
        if Self::moves_link(path) {
            self.dirty_link();
        }
        self.changes.send(taji_trading::ModelEvent::Failed {
            path: path.to_string(),
            err: err.to_string(),
        })
    }

    /// A link ceremony's frame, naming its record: `changed link`, then the
    /// book's (its rows moved), or `failed link` with the word. The `seq` of
    /// the last.
    fn link_frame(&self, record: &str, err: Option<&str>) -> u64 {
        self.dirty_link();
        let seq = self.changes.send(taji_trading::ModelEvent::Link {
            record: record.to_string(),
            err: err.map(str::to_string),
        });
        match err {
            None => self.frame_book("link", seq),
            Some(_) => seq,
        }
    }

    /// One wire request answered against the app as it stands, its split on
    /// [`telemetry::TIMING`] when that is on; a read's panic [`contained`].
    fn answer_wire(&mut self, request: &crate::wire::Request) -> crate::wire::Reply {
        if request.method != "GET" {
            self.recorder.stale();
        }
        let mut answer = || {
            let timed = telemetry::timing_on();
            let (reply, timing) = self.answer_wire_timed(request, timed);
            if timed {
                log::debug!(
                    target: telemetry::TIMING,
                    "{}",
                    timing.line(&request.method, &request.path, &reply)
                );
            }
            reply
        };
        if request.method != "GET" {
            return answer();
        }
        contained(request, answer)
    }

    /// [`Self::answer_wire`] and where its time went: the root and the active
    /// tree as far as the route built them (and what the tree copied), the
    /// answer's own rest. `timed` splits `linked()` too.
    fn answer_wire_timed(
        &mut self,
        request: &crate::wire::Request,
        timed: bool,
    ) -> (crate::wire::Reply, telemetry::WireTiming) {
        let (reply, timing, ()) = self.answer_lazily(request, timed, |_, _| ());
        (reply, timing)
    }

    /// [`Self::answer_wire_timed`], `seen` handed the root as the answer left
    /// it and how many times the active tree was built.
    fn answer_lazily<R>(
        &mut self,
        request: &crate::wire::Request,
        timed: bool,
        seen: impl FnOnce(&LazyRoot<'_, '_>, usize) -> R,
    ) -> (crate::wire::Reply, telemetry::WireTiming, R) {
        let started = Instant::now();
        let desk_id = self.desks.active_id();
        let handle = self.tokio_handle.clone();
        // The closures act on the whole App and one request
        // reaches at most one of them, never nested, so they share it
        // through a `RefCell` — two `&mut self` closures cannot both
        // exist. The root and the tree borrow it only to build a field,
        // never across a verb's `borrow_mut` (`LazyRoot::app`).
        let (plugins, installed) = (self.plugins.clone(), self.installed.clone());
        let app = std::cell::RefCell::new(&mut *self);
        let (tree_time, tree_builds, tree_stages) = (
            std::cell::Cell::new(Duration::ZERO),
            std::cell::Cell::new(0),
            std::cell::Cell::new(None),
        );
        let tree = crate::wire::LazyTree::new(
            || {
                let at = Instant::now();
                let clock = telemetry::StageClock::new();
                let app = app.borrow();
                let tree = app
                    .desks
                    .active_id()
                    .and_then(|id| app.tree_staged(id, &clock));
                tree_time.set(at.elapsed());
                tree_builds.set(tree_builds.get() + 1);
                tree_stages.set(tree.as_ref().map(|_| clock.stages()));
                tree
            },
            // A chart verb's answer names its node off the live Desk's panes.
            || app.borrow().desks.active().map(crate::tree::Tree::index_of),
        );
        let root = LazyRoot::new(&app, timed);
        let reply = crate::wire::answer(
            &root,
            &tree,
            // A Desk the window is not on: its tree is built per
            // request, which is what a read of `desk/<other>/…` is
            // answered off.
            &|id| app.borrow().tree_of(id),
            request,
            &mut crate::wire::WireCtx {
                spawn: &|fut| {
                    handle.spawn(fut);
                },
                // A chart verb reaches this through the active Desk's
                // chart index, so with no Desk it is not; `layout`
                // names its own Desk.
                chart: &mut |command| match desk_id {
                    Some(desk_id) => app.borrow_mut().wire_chart(desk_id, request.scope, command),
                    None => Err(crate::wire::Reply::refusal(Code::Desk, "no desk")),
                },
                layout: &mut |desk, command| {
                    app.borrow_mut()
                        .wire_layout(desk, request.scope, request.chat.clone(), command)
                },
                app: &mut |mut verb| {
                    match &mut verb {
                        crate::wire::AppVerb::PlaybookRun { chat, .. } => {
                            chat.clone_from(&request.chat);
                        }
                        crate::wire::AppVerb::Takeaway { chat, .. }
                        | crate::wire::AppVerb::Sources { chat, .. } => {
                            chat.clone_from(&request.by)
                        }
                        _ => {}
                    }
                    app.borrow_mut().wire_verb(verb)
                },
                plugins: &plugins,
                installed: &installed,
            },
        );
        let mut root_timing = root.timing();
        let built = tree.built().flatten();
        // `from_desk` captures the active Desk's layout once more.
        root_timing.captures += usize::from(built.is_some());
        // Only a timed answer counts what the tree copied.
        let cost = built.filter(|_| timed).map(crate::tree::Tree::cost);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let total = started.elapsed();
        let timing = telemetry::WireTiming {
            tree_ms: ms(tree_time.get()),
            cost,
            stages: tree_stages.get().filter(|_| timed),
            body: root.body.get().filter(|_| timed),
            answer_ms: (ms(total) - root_timing.total_ms - ms(tree_time.get())).max(0.0),
            total_ms: ms(total),
            root: root_timing,
        };
        let seen = seen(&root, tree_builds.get());
        (reply, timing, seen)
    }

    /// One more `changed link` off a trading wake; past a minute, the count
    /// is logged and starts again. Only while `crate::timing` debugs.
    fn count_link_wake(&mut self) {
        if !log::log_enabled!(target: "crate::timing", log::Level::Debug) {
            return;
        }
        let (since, count) = &mut self.link_wakes;
        *count += 1;
        if since.elapsed() >= Duration::from_secs(60) {
            log::debug!(
                target: "crate::timing",
                "link changed {count} times off trading wakes in {} s",
                since.elapsed().as_secs()
            );
            self.link_wakes = (Instant::now(), 0);
        }
    }

    /// A ceremony sealed `record`, `landed` when its result reached this loop:
    /// the frame, then the blocked caller's 200 with the rows `record` seals
    /// as the node says them now, never waiting for the boot that binds them
    /// (`connecting`, or a carried row `settling`, until a later `changed
    /// link` frame).
    fn link_answered(&mut self, venue: Venue, record: &str, landed: Instant) {
        // A new sign-in may carry a plan that grants what the last refused.
        if let (Some(hub), Some(p)) = (
            self.trading.plane().held(),
            taji_trading::venues::provider(venue),
        ) {
            hub.forget_learned(p);
        }
        let mut stages = CommitStages::begun(record, Instant::now());
        // Read before the frame drops the memo: production's after_vault_opened dropped it already
        // (this rebuilds off disk); the order keeps a test's seated memo.
        let node = self.linked();
        stages.stage("linked");
        self.link_frame(record, None);
        stages.stage("framed");
        let accounts = (link::accounts(&node).0.into_iter())
            .filter(|row| row.record == record)
            .map(|row| link::SealedAccount {
                id: row.id,
                state: row.state,
                bound: row.bound,
                reason: row.reason,
                settling: row.settling,
            })
            .collect();
        self.linking
            .finish(crate::entitlements::linking::Outcome::Linked(
                crate::wire::to_wire(link::VenueLinked {
                    record: record.to_string(),
                    venue: venue.wire().to_string(),
                    accounts,
                    tier: link::venue_tier(&node, venue.wire()),
                }),
            ));
        stages.stage("answered");
        log::info!(
            "link {record} answered {} ms after its ceremony landed",
            landed.elapsed().as_millis()
        );
    }

    /// A ceremony refused: the frame, then the blocked caller's 409.
    fn link_failed(&mut self, record: &str, err: Code) {
        self.link_frame(record, Some(err.as_str()));
        self.linking
            .finish(crate::entitlements::linking::Outcome::Refused(err));
    }

    /// `TAJI_SNAPSHOT_OUT=<dir>` — write the active Desk's tree there on the
    /// way out, after the quit flush: the recording every RTH drill leaves
    /// behind, and what `TAJI_SNAPSHOT` boots from.
    fn record_snapshot(&self) {
        let Some(dir) = std::env::var_os("TAJI_SNAPSHOT_OUT") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let Some(tree) = self.tree() else {
            log::info!("snapshot out: no desk, {} not written", dir.display());
            return;
        };
        match tree.write(&dir, self.trading_node().as_ref()) {
            Ok(_) => log::info!("snapshot out: wrote the active Desk to {}", dir.display()),
            Err(e) => log::warn!("snapshot out: {} not written ({e})", dir.display()),
        }
    }
}

/// The wire's answer for a Desk the list does not hold. The wire parses the
/// uuid and hands it over; only the app knows whether it names anything.
/// What a restored chart pane binds to, kept for the data pass after the
/// panes move into their desk.
struct PaneIntent {
    desk_id: DeskId,
    pane_id: PaneId,
    symbol: Subject,
    timeframe: Timeframe,
    window: Option<taji_types::HistoricalWindow>,
    window_label: Option<String>,
}

/// One pane per record, as the boot path and a layout pick build them: a
/// chart in skeleton state, bound but holding no bars, which its intent
/// subscribes later; any other kind is its record alone. A chart record
/// missing its symbol or timeframe is skipped, so its layout fails the
/// pane-set check rather than the boot.
fn restored_panes(
    desk_id: DeskId,
    records: &[taji_pane_layout::PaneRecord],
    chart_w: f64,
    chart_h: f64,
    display_tz: &jiff::tz::TimeZone,
) -> (HashMap<u32, Box<dyn Pane>>, Vec<PaneIntent>) {
    let mut panes: HashMap<u32, Box<dyn Pane>> = HashMap::new();
    let mut intents = Vec::new();
    for prec in records {
        if prec.kind != taji_pane_layout::PaneKindRecord::Chart {
            let props = crate::stock_panes::stored(desk_id, prec.pane_id, &prec.kind, &prec.props);
            panes.insert(
                prec.pane_id,
                Box::new(taji_pane_layout::KindPane {
                    id: prec.pane_id,
                    kind: prec.kind.clone(),
                    props,
                }),
            );
            continue;
        }
        let (Some(symbol), Some(timeframe)) = (prec.symbol.clone(), prec.timeframe) else {
            log::warn!(
                "persist boot: Chart pane {} missing symbol/timeframe — skipping (corrupt payload)",
                prec.pane_id
            );
            continue;
        };
        let mut engine = ChartEngine::new(chart_w, chart_h);
        engine.set_display_tz(display_tz.clone());
        let binding = match prec.window {
            Some(window) => taji_chart::ChartBinding::frozen(
                symbol.clone(),
                timeframe,
                window,
                prec.window_label.clone(),
            ),
            None => taji_chart::ChartBinding::new(symbol.clone(), timeframe),
        };
        let mut pane = ChartPane::new(prec.pane_id, engine, binding.clone());
        pane.set_binding(binding);
        pane.set_bootstrap_state(taji_chart::PaneBootstrapState::AwaitingFirstAtomicLoad);
        pane.set_atomic_load_received(false);
        panes.insert(prec.pane_id, Box::new(pane));
        intents.push(PaneIntent {
            desk_id,
            pane_id: prec.pane_id,
            symbol,
            timeframe,
            window: prec.window,
            window_label: prec.window_label.clone(),
        });
    }
    (panes, intents)
}

/// Whether `style` draws a bar per interval: a brick or range style's rows
/// are not time.
fn time_based(style: taji_pane_layout::ChartStyle) -> bool {
    use taji_pane_layout::ChartStyle::{Kagi, LineBreak, PointFigure, Range, Renko};
    !matches!(style, Renko | LineBreak | Kagi | PointFigure | Range)
}

/// Rehydrate one persisted indicator under its persisted id, as
/// `ObjectOwner::User` on `desk_id`: the original source is not persisted, so
/// an agent-authored indicator restores as the user's. A definition the host
/// does not resolve (unknown, or its plugin disabled) and a script or a
/// plugin layer whose params its version now refuses (a bare name's new
/// version gained an input) restore as they were, for the store to fault, so
/// the record saves back unchanged; a native whose params it refuses is
/// dropped. A version once saved as typed (`foo@01`) restores at the one it
/// names, `foo@1`.
pub(crate) fn rebind_indicator(
    host: &taji_indicators_host::IndicatorHost,
    desk_id: DeskId,
    rec: &taji_pane_layout::persist::IndicatorRecord,
) -> Option<Box<dyn taji_chart_objects::ChartObject>> {
    let source = taji_chart_objects::ChartObjectSource {
        owner: taji_chart_objects::ObjectOwner::User,
        desk_id,
        model: None,
        turn_id: None,
    };
    let typed = &rec.snapshot.definition;
    let written = (typed.split_once('@'))
        .and_then(|(name, at)| Some(format!("{name}@{}", at.parse::<u32>().ok()?)))
        .filter(|written| host.resolve(Some(desk_id), written).is_ok());
    let definition = written.as_ref().unwrap_or(typed);
    let params = &rec.snapshot.params;
    let held = || Some(host.held(rec.id, source.clone(), definition.clone(), params.clone()));
    let script = match host.resolve(Some(desk_id), definition) {
        Ok(found) => matches!(
            found,
            taji_indicators_host::Found::Script(..) | taji_indicators_host::Found::Layer(_)
        ),
        Err(_) => return held(),
    };
    match taji_chart_objects::IndicatorRegistry::get_or_build(
        host,
        definition,
        params.clone(),
        rec.id,
        source.clone(),
    ) {
        Ok(obj) => Some(obj),
        Err(taji_chart_objects::RegistryError::InvalidParams { .. }) if script => held(),
        Err(e) => {
            log::warn!(
                "persist boot: indicator {} could not be rebound ({e:?}) — dropping",
                rec.id.0
            );
            None
        }
    }
}

/// The plain `desks/new`'s recipe, Trading: a chart on the active one's item
/// and interval, Volume bound at its defaults where `host` has it, over the
/// book (14 and 10 of 24 rows: at the window's first size every tab of the
/// book shows a row), beside a stack of the watchlist, alerts and notes (5 of
/// 24 columns), the watchlist shown.
fn trading(host: &taji_indicators_host::IndicatorHost) -> crate::recipe::Recipe {
    let volume: Vec<serde_json::Value> = (host.def("volume").into_iter())
        .map(|def| serde_json::json!({"definition": def.id(), "params": (def.defaults)()}))
        .collect();
    serde_json::from_value(serde_json::json!({"layouts": [{"name": "Layout 1",
        "tree": {"split": {"dir": "row", "at": 19,
            "a": {"split": {"dir": "col", "at": 14,
                "a": {"stack": {"panes": [{"kind": "chart", "indicators": volume}]}},
                "b": {"stack": {"panes": [{"kind": "book"}]}}}},
            "b": {"stack": {"panes": [{"kind": "watchlist"}, {"kind": "alerts"}, {"kind": "notes"}]}}}}}]}))
    .expect("the Trading recipe reads")
}

/// 400 `bad_recipe`, each refusal `<path>: <why>`.
fn bad_recipe(refused: Vec<(String, String)>) -> crate::wire::Reply {
    let lines: Vec<String> = (refused.into_iter())
        .map(|(at, why)| format!("{at}: {why}"))
        .collect();
    crate::wire::Reply::refusal(Code::BadRecipe, lines.join("; "))
}

/// The kind and props `pane` holds on `row`, an answer or a pane of its active
/// layout; a chart's props are null.
fn holds(
    row: &taji_pane_layout::Desk,
    pane: PaneId,
) -> Option<(taji_pane_layout::PaneKindRecord, serde_json::Value)> {
    if let Some(answer) = row.answers.iter().find(|a| a.pane_id == pane) {
        return Some((answer.kind.clone(), answer.props.clone()));
    }
    let grid = row.layout.as_grid()?;
    let kind = grid.pane_kind(pane)?;
    let props = (grid.panes_iter().find(|(id, _)| *id == pane))
        .and_then(|(_, held)| held.as_any().downcast_ref::<taji_pane_layout::KindPane>())
        .map_or(serde_json::Value::Null, |held| held.props.clone());
    Some((kind, props))
}

/// 409 `changed`: each path of a pane's props that holds another value than
/// its writer knew, with the value there now.
fn props_changed(now: serde_json::Map<String, serde_json::Value>) -> crate::wire::Reply {
    let paths: Vec<&str> = (now.keys())
        .map(|path| match path.as_str() {
            "" => "the props",
            path => path,
        })
        .collect();
    let reason = format!(
        "changed since you last knew it: {}; `now` holds what is there: keep it, or write over it in a second call",
        paths.join(", ")
    );
    crate::wire::Reply::refusal_with(Code::Changed, reason, serde_json::json!({ "now": now }))
}

fn no_desk(id: DeskId) -> crate::wire::Reply {
    crate::wire::Reply::refusal(Code::Desk, format!("no desk {id}"))
}

fn bad_ask(why: impl std::fmt::Display) -> crate::wire::Reply {
    crate::wire::Reply::refusal(Code::BadAsk, why)
}

/// `(item key, last close, its instant)` per chart pane in `layout`, the book's
/// marks: a closed bar's close is as of its end, a forming one's as of its
/// start, as [`taji_trading::Marks`] stamps them. A pane frozen on a `window`
/// shows a past close, never a price to mark at.
fn pane_marks(layout: &PaneLayout, now: jiff::Timestamp) -> Vec<(String, f64, jiff::Timestamp)> {
    layout
        .panes_iter()
        .filter_map(|(_, pane)| {
            let chart = pane.as_any().downcast_ref::<taji_chart::ChartPane>()?;
            let binding = chart.binding();
            if binding.window.is_some() {
                return None;
            }
            let (time, close) = chart
                .engine_ref()
                .last_bar()
                .map(|bar| (bar.time, bar.close))?;
            let end = time + binding.timeframe.seconds();
            let at = if end <= now.as_second() { end } else { time };
            let at = jiff::Timestamp::from_second(at).ok()?;
            Some((binding.symbol.key(), px::to_f64(close), at))
        })
        .collect()
}

/// `answer`, a read's, its panic refused 500 `panicked` so the loop answers
/// on. A verb runs bare: its panic may leave its change half made, and the
/// process ends rather than answer on over that.
fn contained(
    request: &crate::wire::Request,
    answer: impl FnOnce() -> crate::wire::Reply,
) -> crate::wire::Reply {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(answer)).unwrap_or_else(|_| {
        log::error!("wire GET {}: panicked, refused 500", request.path);
        crate::wire::Reply::refusal(Code::Panicked, "the kernel panicked answering this read")
    })
}

/// `GET /get/indicators`, its query aside, and no longer word.
fn is_get_indicators(path: &str) -> bool {
    path.split_once('?').map_or(path, |(route, _)| route) == "/get/indicators"
}

/// The Desk and pane `chart` (`desk/<id>/chart[/<pane>]`) names, as the tree
/// routes a chart path: a bare `chart` only where the Desk has one chart pane.
fn chart_pane_of(desks: &Desks, chart: &str) -> Option<(DeskId, PaneId)> {
    let (id, tail) = chart.strip_prefix("desk/")?.split_once('/')?;
    let desk = desks.all().iter().find(|desk| desk.id.to_string() == id)?;
    let panes: Vec<PaneId> = desk
        .layout
        .as_grid()?
        .panes_iter()
        .filter(|(_, pane)| {
            pane.as_any()
                .downcast_ref::<taji_chart::ChartPane>()
                .is_some()
        })
        .map(|(id, _)| id)
        .collect();
    let pane = match tail.strip_prefix("chart")? {
        "" => (panes.len() == 1).then(|| panes[0])?,
        rest => rest.strip_prefix('/')?.parse().ok()?,
    };
    panes.contains(&pane).then_some((desk.id, pane))
}

/// Whether `chart` (`desk/<id>/chart/<pane>`) names a pane of a layout its
/// Desk has put away.
fn put_away(desks: &Desks, chart: &str) -> bool {
    let named = |chart: &str| {
        let (id, tail) = chart.strip_prefix("desk/")?.split_once('/')?;
        let pane: u32 = tail.strip_prefix("chart/")?.parse().ok()?;
        let desk = desks.all().iter().find(|desk| desk.id.to_string() == id)?;
        let mut shelves = desk.layouts.iter().filter_map(|slot| slot.shelved.as_ref());
        Some(shelves.any(|shelf| shelf.pane_ids().contains(&pane)))
    };
    named(chart).unwrap_or(false)
}

/// A pipeline message's variant, as a slow `turn()` names what it drained.
fn message_kind(msg: &DataMessage) -> &'static str {
    match msg {
        DataMessage::Rows { .. } => "Rows",
        DataMessage::AtomicLoad { .. } => "AtomicLoad",
        DataMessage::DeepHistory { .. } => "DeepHistory",
        DataMessage::HistoricalExtension { .. } => "HistoricalExtension",
        DataMessage::BarUpdate { .. } => "BarUpdate",
        DataMessage::LivenessUpdate { .. } => "LivenessUpdate",
        DataMessage::Gaps { .. } => "Gaps",
        DataMessage::Segments { .. } => "Segments",
        DataMessage::Partial { .. } => "Partial",
        DataMessage::PrevClose { .. } => "PrevClose",
        DataMessage::Error { .. } => "Error",
    }
}

/// The wire's root over the App one request answers against: each field
/// built off the App the first time a route reads it, through the request's
/// `RefCell` ([`App::answer_wire_timed`]), and kept for the rest of it. A
/// chart read builds no `link`, `read/ui` no Desk row.
struct LazyRoot<'r, 'a> {
    app: &'r std::cell::RefCell<&'a mut App>,
    timed: bool,
    listings: std::cell::OnceCell<Vec<crate::wire::DeskListing>>,
    ui: std::cell::OnceCell<crate::wire::WindowState>,
    cursor: std::cell::OnceCell<crate::wire::Crosshair>,
    point: std::cell::OnceCell<crate::wire::Pointer>,
    takeaway: std::cell::OnceCell<crate::wire::Takeaway>,
    sources: std::cell::OnceCell<crate::wire::ToolSources>,
    link: std::cell::OnceCell<serde_json::Value>,
    data: std::cell::OnceCell<crate::wire::data::Data>,
    trading: std::cell::OnceCell<Option<crate::tree::TradingNode>>,
    agent: std::cell::OnceCell<crate::wire::agents::AgentRegistration>,
    update: std::cell::OnceCell<Option<crate::update::Release>>,
    busy: std::cell::OnceCell<crate::wire::Running>,
    plugins: std::cell::OnceCell<crate::plugin::Plugins>,
    abouts: std::cell::OnceCell<Vec<(String, String)>>,
    indicators: std::cell::OnceCell<taji_indicators_host::IndicatorHost>,
    fields: std::cell::OnceCell<Vec<(&'static str, serde_json::Value)>>,
    /// What the fields this request built took: all of them, `linked()`'s
    /// share and its families, and the layout captures the Desk rows ran.
    built: std::cell::Cell<Duration>,
    linked: std::cell::Cell<Duration>,
    families: std::cell::Cell<Option<crate::entitlements::link::LinkedTiming>>,
    captures: std::cell::Cell<usize>,
    body: std::cell::Cell<Option<telemetry::BodyTiming>>,
}

impl<'r, 'a> LazyRoot<'r, 'a> {
    fn new(app: &'r std::cell::RefCell<&'a mut App>, timed: bool) -> Self {
        Self {
            app,
            timed,
            listings: std::cell::OnceCell::new(),
            ui: std::cell::OnceCell::new(),
            cursor: std::cell::OnceCell::new(),
            point: std::cell::OnceCell::new(),
            takeaway: std::cell::OnceCell::new(),
            sources: std::cell::OnceCell::new(),
            link: std::cell::OnceCell::new(),
            data: std::cell::OnceCell::new(),
            trading: std::cell::OnceCell::new(),
            agent: std::cell::OnceCell::new(),
            update: std::cell::OnceCell::new(),
            busy: std::cell::OnceCell::new(),
            plugins: std::cell::OnceCell::new(),
            abouts: std::cell::OnceCell::new(),
            indicators: std::cell::OnceCell::new(),
            fields: std::cell::OnceCell::new(),
            built: std::cell::Cell::new(Duration::ZERO),
            linked: std::cell::Cell::new(Duration::ZERO),
            families: std::cell::Cell::new(None),
            captures: std::cell::Cell::new(0),
            body: std::cell::Cell::new(None),
        }
    }

    /// The App to build a field off. `verb` reads the root only after
    /// `app_verb` returned and before a chart, layout or trading closure runs,
    /// so no getter meets a verb's `borrow_mut`.
    fn app(&self) -> std::cell::Ref<'r, &'a mut App> {
        debug_assert!(
            self.app.try_borrow().is_ok(),
            "a wire root getter ran inside a verb's borrow_mut"
        );
        self.app.borrow()
    }

    /// `cell`'s value, built off the App on the first ask.
    fn fill<'s, T>(
        &'s self,
        cell: &'s std::cell::OnceCell<T>,
        build: impl FnOnce(&App) -> T,
    ) -> &'s T {
        cell.get_or_init(|| {
            let at = Instant::now();
            let value = build(&self.app());
            self.built.set(self.built.get() + at.elapsed());
            value
        })
    }

    /// The fields a route built, by name.
    #[cfg(test)]
    fn filled(&self) -> std::collections::BTreeSet<&'static str> {
        [
            ("listings", self.listings.get().is_some()),
            ("ui", self.ui.get().is_some()),
            ("cursor", self.cursor.get().is_some()),
            ("point", self.point.get().is_some()),
            ("takeaway", self.takeaway.get().is_some()),
            ("sources", self.sources.get().is_some()),
            ("link", self.link.get().is_some()),
            ("data", self.data.get().is_some()),
            ("trading", self.trading.get().is_some()),
            ("agent", self.agent.get().is_some()),
            ("update", self.update.get().is_some()),
            ("busy", self.busy.get().is_some()),
            ("plugins", self.plugins.get().is_some()),
            ("indicators", self.indicators.get().is_some()),
            ("fields", self.fields.get().is_some()),
        ]
        .into_iter()
        .filter_map(|(name, filled)| filled.then_some(name))
        .collect()
    }

    /// What this request's fields took; a field no route read took nothing.
    fn timing(&self) -> telemetry::RootTiming {
        let mut timing =
            telemetry::RootTiming::of(self.linked.get(), self.captures.get(), self.built.get());
        timing.linked = self.families.get();
        timing
    }
}

impl crate::wire::RootSource for LazyRoot<'_, '_> {
    fn answered(&self, mut body: telemetry::BodyTiming) {
        // `GET /` builds every field it reads inside `fields`; `root=` has them.
        body.fields_ms = (body.fields_ms - self.built.get().as_secs_f64() * 1000.0).max(0.0);
        self.body.set(Some(body));
    }
    fn active(&self) -> Option<DeskId> {
        self.app().desks.active_id()
    }
    fn listings(&self) -> &[crate::wire::DeskListing] {
        self.fill(&self.listings, |app| {
            self.captures
                .set(self.captures.get() + app.desks.all().len());
            app.root_listings()
        })
    }
    fn ui(&self) -> &crate::wire::WindowState {
        self.fill(&self.ui, App::root_ui)
    }
    fn cursor(&self) -> &crate::wire::Crosshair {
        self.fill(&self.cursor, |app| app.cursor.clone())
    }
    fn point(&self) -> &crate::wire::Pointer {
        self.fill(&self.point, |app| app.point.clone())
    }
    fn takeaway(&self) -> &crate::wire::Takeaway {
        self.fill(&self.takeaway, |app| app.takeaways.newest())
    }
    fn sources(&self) -> &crate::wire::ToolSources {
        self.fill(&self.sources, |app| app.sources.clone())
    }
    fn link(&self) -> &serde_json::Value {
        self.fill(&self.link, |app| {
            let at = Instant::now();
            let (link, families) = app.root_link(self.timed);
            self.linked.set(at.elapsed());
            self.families.set(families);
            link
        })
    }
    fn data(&self) -> &crate::wire::data::Data {
        // `link` first, outside this field's own time.
        let link = self.link();
        self.fill(&self.data, |app| app.root_data(link))
    }
    fn down(&self) -> Vec<taji_trading::hub::source::Down> {
        (self.app().trading.plane().held()).map_or_else(Vec::new, |hub| hub.downs())
    }
    fn trading(&self) -> Option<&crate::tree::TradingNode> {
        self.fill(&self.trading, App::trading_node).as_ref()
    }
    fn searched(&self, desk: &str) -> (Vec<String>, Vec<(String, String)>) {
        self.app().plugins.searched(desk)
    }
    fn agent(&self) -> &crate::wire::agents::AgentRegistration {
        self.fill(&self.agent, |app| app.agents.registration())
    }
    fn agents(&self) -> std::sync::Arc<crate::wire::agents::Agents> {
        self.app().agents.clone()
    }
    fn update(&self) -> Option<&crate::update::Release> {
        self.fill(&self.update, |app| app.update.node()).as_ref()
    }
    fn busy(&self) -> &crate::wire::Running {
        self.fill(&self.busy, App::busy)
    }
    fn plugins(&self) -> &crate::plugin::Plugins {
        self.fill(&self.plugins, |app| {
            crate::install::listing(&app.plugins, &app.installed)
        })
    }
    fn abouts(&self) -> &[(String, String)] {
        self.fill(&self.abouts, |app| app.plugins.abouts())
    }
    fn indicators(&self) -> &taji_indicators_host::IndicatorHost {
        self.fill(&self.indicators, |app| app.indicator_host.clone())
    }
    fn yours(&self) -> Vec<String> {
        self.app().indicators.yours().into_iter().collect()
    }
    fn fields(&self) -> &[(&'static str, serde_json::Value)] {
        self.fill(&self.fields, |app| app.plugins.fields(""))
    }
}

/// A wake's variant, as a slow one names itself.
fn event_kind(event: &UserEvent) -> &'static str {
    match event {
        UserEvent::PipelineReady => "PipelineReady",
        UserEvent::Asked => "Asked",
        UserEvent::Trading(_) => "Trading",
        UserEvent::HeldAnswered => "HeldAnswered",
        UserEvent::Plugin(..) => "Plugin",
        UserEvent::PluginsMoved { .. } => "PluginsMoved",
        UserEvent::ReadinessMoved => "ReadinessMoved",
        UserEvent::Wire { .. } => "Wire",
        UserEvent::TicketVerdict { .. } => "TicketVerdict",
        UserEvent::FrozenWindowLoaded(_) => "FrozenWindowLoaded",
        UserEvent::LinkCeremonyResult { .. } => "LinkCeremonyResult",
        UserEvent::LinkUrl(_) => "LinkUrl",
        UserEvent::VaultChanged => "VaultChanged",
        UserEvent::VaultDerived { .. } => "VaultDerived",
        UserEvent::IndicatorChecked { .. } => "IndicatorChecked",
        UserEvent::RecipeChecked { .. } => "RecipeChecked",
        UserEvent::DataSwitched => "DataSwitched",
        UserEvent::TradingWake(_) => "TradingWake",
        UserEvent::Outlasted(_) => "Outlasted",
        UserEvent::Signaled => "Signaled",
        UserEvent::Renewed { .. } => "Renewed",
        UserEvent::StrategyAnswered { .. } => "StrategyAnswered",
    }
}

/// The chart pane a pipeline message for subscription `request_id` reaches:
/// the one holding that subscription, so two panes on one key never take
/// each other's, nor a dropped handle's.
fn recipients(layout: Option<&PaneLayout>, request_id: Option<u64>) -> Vec<taji_chart::PaneId> {
    layout
        .into_iter()
        .flat_map(PaneLayout::panes_iter)
        .filter_map(|(id, p)| {
            let cp = p.as_any().downcast_ref::<taji_chart::ChartPane>()?;
            (request_id.is_some() && cp.pipeline_request_id() == request_id).then_some(id)
        })
        .collect()
}

/// The engines of `layout`'s loaded live panes on `key`, `key_of` naming a
/// pane's: a message on a key feeds the indicator store from the earliest of
/// them, since each pane hears its own copy and the shared instance must keep
/// the deepest history.
fn live_loaded_on<'a>(
    layout: Option<&'a PaneLayout>,
    key: &data::SubscriptionKey,
    key_of: impl Fn(PaneId, &taji_chart::ChartBinding) -> data::SubscriptionKey,
) -> Vec<std::cell::Ref<'a, ChartEngine>> {
    layout
        .into_iter()
        .flat_map(PaneLayout::panes_iter)
        .filter_map(|(id, p)| {
            let cp = p.as_any().downcast_ref::<taji_chart::ChartPane>()?;
            (cp.pipeline_request_id().is_some()
                && cp.atomic_load_received()
                && key_of(id, cp.binding()) == *key)
                .then(|| cp.engine_ref())
        })
        .collect()
}

/// The most sessions any indicator bound on `pane` declares it needs
/// (`min_sessions`), 0 for none.
fn warm_sessions(pane: &taji_chart::ChartPane) -> u32 {
    pane.engine_ref()
        .chart_objects()
        .objects
        .values()
        .filter_map(|obj| {
            obj.as_any()
                .downcast_ref::<taji_indicators_host::IndicatorBinding>()
        })
        .filter_map(|b| b.def)
        .map(|d| d.min_sessions)
        .max()
        .unwrap_or(0)
}

/// The key `pane` of `desk` (the active one when `None`) subscribes for
/// `symbol` at `tf`: its view's ADJ and session picks over the class's defaults.
fn pane_key_in(
    desks: &Desks,
    desk: Option<DeskId>,
    pane: PaneId,
    symbol: &Subject,
    tf: Timeframe,
) -> data::SubscriptionKey {
    let row = match desk {
        Some(id) => desks.all().iter().find(|row| row.id == id),
        None => desks.active(),
    };
    let view = row.and_then(|row| row.pane_views.get(&pane));
    data::SubscriptionKey::for_pane(symbol, tf, view)
}

/// The session a chart of `binding` is born on: the last one chosen on a chart
/// of its class, else the class's default ([`data::chart_default_session`]).
/// `None` for a frozen window and any chart that takes no session pick.
fn born_session(
    binding: &taji_chart::ChartBinding,
    settings: Option<&crate::wire::settings::Settings>,
) -> Option<taji_brokerage::EquitySession> {
    (binding.window.is_none() && data::chart_named(&binding.symbol, binding.timeframe))
        .then(|| data::chart_default_session(&binding.symbol, binding.timeframe, settings))
}

/// A new chart's subscription, on the key of the session it is born on
/// ([`born_session`], which `App::stamp_session` then records in its view): it
/// joins a load already held for that key and never reloads it.
fn subscribe_born(
    pipeline: &data::PipelineHandle,
    settings: Option<&crate::wire::settings::Settings>,
    binding: &taji_chart::ChartBinding,
) -> data::SubscriptionHandle {
    let mut key = data::SubscriptionKey::new(binding.symbol.clone(), binding.timeframe);
    if let Some(session) = born_session(binding, settings) {
        key = key.session(session);
    }
    pipeline.subscribe_from(key, None, data::Paint::default())
}

/// `pane`'s view dropped from `row` where it picks nothing.
fn trim_view(row: &mut taji_pane_layout::Desk, pane: PaneId) {
    if row.pane_views.get(&pane) == Some(&taji_pane_layout::PaneView::default()) {
        row.pane_views.remove(&pane);
    }
}

/// The views of `row`'s answers, which are in no layout.
fn answers_views(
    row: &taji_pane_layout::Desk,
) -> std::collections::BTreeMap<PaneId, taji_pane_layout::PaneView> {
    (row.answers.iter())
        .filter_map(|answer| {
            let view = row.pane_views.get(&answer.pane_id)?;
            Some((answer.pane_id, view.clone()))
        })
        .collect()
}

/// `view` with `session` picked (absent keeps it); whether the pane's
/// subscription now reads other hours, so it must load again.
fn pick_session(
    view: &mut taji_pane_layout::PaneView,
    symbol: &Subject,
    tf: Timeframe,
    session: Option<taji_brokerage::EquitySession>,
) -> bool {
    let was = data::SubscriptionKey::for_pane(symbol, tf, Some(view)).session;
    view.session = session.or(view.session);
    data::SubscriptionKey::for_pane(symbol, tf, Some(view)).session != was
}

#[cfg(test)]
mod pane_key_tests {
    use super::*;
    use taji_brokerage::EquitySession::{Extended, Regular};

    /// A desk with one AAPL 5m pane, the pane's id and the desk's.
    fn desks() -> (Desks, DeskId, PaneId) {
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let desk = desks.active_id().unwrap();
        (desks, desk, pane)
    }

    /// A pane's key takes its view's session pick, and its class's own without one.
    #[test]
    fn a_panes_key_takes_its_session_pick() {
        let (mut desks, desk, pane) = desks();
        let five = Timeframe::FiveMinute;
        assert_eq!(
            pane_key_in(&desks, Some(desk), pane, &crate::it("equity:AAPL"), five).session,
            Regular
        );

        let view = desks
            .get_mut(desk)
            .unwrap()
            .pane_views
            .entry(pane)
            .or_default();
        assert!(
            pick_session(view, &crate::it("equity:AAPL"), five, Some(Extended)),
            "other hours load again"
        );
        assert!(!pick_session(
            view,
            &crate::it("equity:AAPL"),
            five,
            Some(Extended)
        ));
        assert!(
            !pick_session(view, &crate::it("equity:AAPL"), five, None),
            "absent keeps the pick"
        );
        assert_eq!(
            pane_key_in(&desks, Some(desk), pane, &crate::it("equity:AAPL"), five).session,
            Extended
        );
    }
}

#[cfg(test)]
mod recipients_tests {
    use super::*;
    use taji_chart::ChartBinding;

    struct Held(u64);

    impl taji_chart::PipelineSubscription for Held {
        fn request_id(&self) -> u64 {
            self.0
        }
    }

    /// Two panes on one key, each its own subscription: each message reaches
    /// the one pane holding its id, and a dropped handle's reaches none.
    #[test]
    fn a_message_reaches_the_pane_holding_its_subscription_only() {
        let mut layout = PaneLayout::create();
        for (id, request_id) in [(1, 11), (2, 12)] {
            layout.insert_pane_with(id, |id| {
                let binding = ChartBinding::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
                let mut pane = ChartPane::new(id, ChartEngine::new(800.0, 600.0), binding.clone());
                pane.set_binding(binding);
                pane.set_pipeline_subscription(Box::new(Held(request_id)));
                Box::new(pane)
            });
        }
        let to = |request_id| {
            let mut panes = recipients(Some(&layout), Some(request_id));
            panes.sort_unstable();
            panes
        };
        assert_eq!(to(11), [1]);
        assert_eq!(to(12), [2]);
        assert_eq!(
            to(10),
            [] as [taji_chart::PaneId; 0],
            "a dropped handle's message"
        );
    }

    /// Two live panes on one key: the deep one loaded first, the short one's
    /// load arrives second. The shared instance recomputes from the deep
    /// pane's bars and keeps its early rows.
    #[test]
    fn a_reload_recomputes_from_the_earliest_first_bar_live_pane() {
        use crate::indicators::tests::{EMA, binding, key, ohlcv};
        use crate::indicators::{Event, Store, earliest};

        let all = ohlcv(100);
        let mut layout = PaneLayout::create();
        let mut ids = Vec::new();
        for (id, request_id) in [(1, 11), (2, 12)] {
            let b = binding(EMA);
            ids.push(b.id);
            layout.insert_pane_with(id, |id| {
                let mut engine = ChartEngine::new(800.0, 600.0);
                engine.chart_objects_mut().add(Box::new(b)).expect("seats");
                let binding = ChartBinding::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
                let mut pane = ChartPane::new(id, engine, binding.clone());
                pane.set_binding(binding);
                pane.set_pipeline_subscription(Box::new(Held(request_id)));
                Box::new(pane)
            });
        }
        let key_of = |_: PaneId, b: &ChartBinding| {
            data::SubscriptionKey::new(b.symbol.clone(), b.timeframe)
                .session(taji_brokerage::EquitySession::Extended)
        };
        let load = |layout: &mut PaneLayout, id, bars: &[taji_types::OHLCV]| {
            let pane = layout.chart_pane_mut(id).expect("a chart pane");
            pane.engine_mut(taji_chart::DirtyReasons::DATA)
                .set_data(bars.to_vec());
            pane.set_atomic_load_received(true);
        };
        let feed = |layout: &PaneLayout, store: &mut Store| {
            let engines = live_loaded_on(Some(layout), &key(), key_of);
            let engine = earliest(engines.iter().map(|e| &**e)).expect("a loaded pane");
            store.event(&key(), &Event::Reload, engine.bars(), false);
        };
        let mut store = Store::new(taji_indicators_host::IndicatorHost::of(
            taji_indicators::defs::DEFS,
        ));
        {
            let engines =
                [1, 2].map(|id| layout.chart_pane(id).expect("a chart pane").engine_ref());
            let panes: Vec<_> = engines
                .iter()
                .zip([1, 2])
                .map(|(engine, id)| crate::indicators::Pane {
                    id,
                    series: key(),
                    engine,
                    live: true,
                })
                .collect();
            store.pass(&panes, &[], std::time::Instant::now());
        }

        load(&mut layout, 1, &all);
        feed(&layout, &mut store);
        load(&mut layout, 2, &all[80..]);
        feed(&layout, &mut store);
        for id in ids {
            assert_eq!(
                store.read(id).expect("a read").times.len(),
                100,
                "the deep rows kept"
            );
        }
    }
}

/// `/get/indicators` is the kernel's to answer, its query aside; a longer
/// word is a product `wire::data` refuses.
#[test]
fn only_the_indicators_route_is_the_kernels() {
    assert!(is_get_indicators("/get/indicators"));
    assert!(is_get_indicators(
        "/get/indicators?chart=desk/d/chart&binding=b"
    ));
    assert!(!is_get_indicators("/get/indicatorsX"));
    assert!(!is_get_indicators("/get/indicators/x?chart=c"));
}

#[cfg(test)]
mod pane_marks_tests {
    use super::*;
    use taji_chart::ChartBinding;
    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn pane(binding: ChartBinding, close: f64) -> impl FnOnce(PaneId) -> Box<dyn Pane> {
        move |id| {
            let mut engine = ChartEngine::new(800.0, 600.0);
            engine.set_data(vec![taji_types::OHLCV {
                time: 1_744_228_500,
                open: d(close),
                high: d(close),
                low: d(close),
                close: d(close),
                volume: d(1.0),
                vwap: None,
                ..taji_types::OHLCV::default()
            }]);
            Box::new(ChartPane::new(id, engine, binding))
        }
    }

    /// A live TSLA pane beside one frozen on an April 2025 window: two marks a
    /// pass would flip the book's TSLA mark every pass, and the frozen close is
    /// no price anyone can trade at.
    #[test]
    fn a_frozen_pane_does_not_mark() {
        let mut layout = PaneLayout::create();
        layout.insert_pane_with(
            1,
            pane(
                ChartBinding::new(crate::it("equity:TSLA"), Timeframe::FiveMinute),
                430.0,
            ),
        );
        let window = taji_types::HistoricalWindow {
            start_utc: 1_744_205_400,
            end_utc: 1_744_228_800,
        };
        let frozen = ChartBinding::frozen(
            crate::it("equity:TSLA"),
            Timeframe::FiveMinute,
            window,
            None,
        );
        layout.insert_pane_with(2, pane(frozen, 252.0));

        let end = jiff::Timestamp::from_second(1_744_228_800).unwrap();
        assert_eq!(
            pane_marks(&layout, end),
            vec![("TSLA".to_string(), 430.0, end)]
        );
    }

    /// A closed bar marks as of its end, the bar still forming as of its start.
    #[test]
    fn a_pane_mark_is_as_of_its_bars_end_once_closed() {
        let mut layout = PaneLayout::create();
        layout.insert_pane_with(
            1,
            pane(
                ChartBinding::new(crate::it("equity:TSLA"), Timeframe::FiveMinute),
                430.0,
            ),
        );
        let at = |second| jiff::Timestamp::from_second(second).unwrap();
        let (start, end) = (1_744_228_500, 1_744_228_800);
        assert_eq!(pane_marks(&layout, at(end - 1))[0].2, at(start), "forming");
        assert_eq!(pane_marks(&layout, at(end))[0].2, at(end), "closed");
    }
}

#[cfg(test)]
mod tz_write_target_tests {
    //! [`apply_display_tz`] — `ui/display_tz`'s engine write, driven against a
    //! REAL `PaneLayout`: the write must land on the target pane, not the
    //! focused one.
    use taji_chart::{ChartBinding, ChartEngine, ChartPane, Pane, PaneId, Rect};
    use taji_pane_layout::{PaneLayout, Preset, tree};
    use taji_types::Timeframe;

    use super::{TzWriteOutcome, apply_display_tz, commit_display_tz};

    fn ny() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::get("America/New_York").unwrap()
    }
    fn london() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::get("Europe/London").unwrap()
    }

    fn chart_pane(id: PaneId) -> Box<dyn Pane> {
        Box::new(ChartPane::new(
            id,
            ChartEngine::new(800.0, 600.0),
            ChartBinding::new(crate::it("equity:RKLB"), Timeframe::OneMinute),
        ))
    }

    /// Two side-by-side chart panes, **A focused** — the exact seating of the
    /// defect: the user is looking at A and clicks B's pill.
    fn two_panes_with_a_focused() -> (PaneLayout, PaneId, PaneId) {
        let mut layout = PaneLayout::create();
        let (a, b): (PaneId, PaneId) = (1, 2);
        layout.insert_pane_with(a, chart_pane);
        layout.insert_pane_with(b, chart_pane);
        layout.on_window_resized(Rect::new(0.0, 0.0, 2000.0, 600.0));
        let grid = tree::preset(Preset::TwoCol, &[a, b], || 3);
        layout
            .set_workspace_layout(grid)
            .expect("two-pane layout installs");
        layout.set_active_pane(a).expect("pane a is focusable");
        (layout, a, b)
    }

    fn zone_of(layout: &PaneLayout, id: PaneId) -> jiff::tz::TimeZone {
        layout
            .chart_pane(id)
            .expect("fixture pane is a chart pane")
            .engine_ref()
            .display_tz()
    }

    /// **The defect, pinned end to end.** Pane A is focused; the submit's
    /// target is pane B (what pane B's pill captured at open). B's axis must
    /// move and A's must not.
    ///
    /// Re-point this fn at the focused pane — the shape that shipped — and
    /// both assertions below fire.
    #[test]
    fn the_submit_writes_the_open_s_target_not_the_focused_pane() {
        let (mut layout, a, b) = two_panes_with_a_focused();
        assert_eq!(
            zone_of(&layout, a),
            ny(),
            "both engines start at the default"
        );
        assert_eq!(zone_of(&layout, b), ny());
        assert_eq!(
            layout.active_pane(),
            Some(a),
            "the fixture's premise: the user is looking at pane A"
        );

        let outcome = apply_display_tz(Some(&mut layout), Some(b), london());

        assert_eq!(outcome, TzWriteOutcome::Wrote(b));
        assert_eq!(
            zone_of(&layout, b),
            london(),
            "the pane whose pill was clicked is the pane whose axis moves"
        );
        assert_eq!(
            zone_of(&layout, a),
            ny(),
            "…and the FOCUSED pane must be untouched — a user who clicks pane \
             B's pill and watches pane A's labels change is the bug"
        );
    }

    /// The target pane closed (`remove_pane`, a desk switch). No engine is written and **no other pane is substituted** —
    /// silently moving a pane the user did not pick is the same defect wearing
    /// a different hat. The outcome is distinct so the log line can say which
    /// "no axis moved" this was.
    #[test]
    fn a_target_that_vanished_writes_nothing_and_substitutes_nothing() {
        let (mut layout, a, b) = two_panes_with_a_focused();
        let gone: PaneId = 99;
        assert!(
            layout.chart_pane(gone).is_none(),
            "the fixture's premise: pane {gone} is not in this layout"
        );

        let outcome = apply_display_tz(Some(&mut layout), Some(gone), london());

        assert_eq!(outcome, TzWriteOutcome::TargetGone(gone));
        assert_eq!(
            zone_of(&layout, a),
            ny(),
            "the focused pane is NOT a fallback"
        );
        assert_eq!(zone_of(&layout, b), ny());
    }

    /// The two inputs that carry no target at all. Neither opener can produce
    /// the first (both refuse to open without a target), and the second is the
    /// `DeskLayout::Empty` desk — both must be a clean refusal rather than
    /// a panic or a guess.
    #[test]
    fn no_target_and_no_grid_both_refuse() {
        let (mut layout, a, _b) = two_panes_with_a_focused();
        assert_eq!(
            apply_display_tz(Some(&mut layout), None, london()),
            TzWriteOutcome::NoTarget,
        );
        assert_eq!(
            zone_of(&layout, a),
            ny(),
            "no target ⇒ no engine written, not 'write the focused one'"
        );
        assert_eq!(
            apply_display_tz(None, Some(a), london()),
            TzWriteOutcome::TargetGone(a),
        );
    }

    /// **The silent no-op, pinned.**
    ///
    /// Set pane B to London (the app-level selection follows), then set pane A
    /// to London. A per-pane write guarded on "the selection changed" skips
    /// pane A here, since the selection already equals London.
    ///
    /// Deliberately driven through [`commit_display_tz`], not the two halves
    /// separately: the defect was the *sequencing*, and every test that drives
    /// only the write half passed while the composite was broken.
    #[test]
    fn a_second_pane_gets_the_zone_the_first_one_already_moved_to() {
        let (mut layout, a, b) = two_panes_with_a_focused();
        let mut display_tz = ny();

        let first = commit_display_tz(&mut display_tz, Some(&mut layout), Some(b), london());
        assert_eq!(first, TzWriteOutcome::Wrote(b));
        assert_eq!(zone_of(&layout, b), london());
        // The premise, read rather than provoked: the app-level selection now
        // equals the zone about to be picked, while pane A's engine does not.
        // That divergence is the whole defect — it is what a guard on the selection could
        // not distinguish.
        assert_eq!(
            display_tz,
            london(),
            "fixture premise: B's pick already moved the app-level selection"
        );
        assert_eq!(
            zone_of(&layout, a),
            ny(),
            "fixture premise: B's pick left pane A alone, so A has NOT moved \
             with the selection"
        );

        let second = commit_display_tz(&mut display_tz, Some(&mut layout), Some(a), london());

        assert_eq!(second, TzWriteOutcome::Wrote(a));
        assert_eq!(
            zone_of(&layout, a),
            london(),
            "pane A's axis MUST move: the app-level selection is not a proxy \
             for the target pane's zone once two panes disagree"
        );
        assert_eq!(zone_of(&layout, b), london(), "B stays where it was");
    }
}

#[cfg(test)]
mod default_indicator_tests {
    use super::*;
    use taji_chart_objects::{AddIndicatorCmd, AgentCommand, IndicatorRegistry};
    use taji_pane_layout::Desk;
    use taji_pane_layout::persist::{IndicatorRecord, capture};

    fn chart_pane(id: PaneId) -> Box<dyn Pane> {
        Box::new(ChartPane::new(
            id,
            ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(crate::it("equity:AAPL"), Timeframe::FiveMinute),
        ))
    }

    /// A desk with one bare chart pane, and that pane's id.
    fn desk_with_pane() -> (Desks, PaneId) {
        let mut desks = Desks::empty();
        desks.add(Desk::new(PaneLayout::create()));
        let pane = desks.mint_pane_id();
        let desk = desks.active_mut().unwrap();
        let grid = desk.layout.as_grid_mut().expect("a grid");
        grid.insert_pane_with(pane, chart_pane);
        desk.set_workspace_layout(taji_pane_layout::Tree::single(pane))
            .expect("a single layout");
        (desks, pane)
    }

    fn apply(desks: &mut Desks, host: &taji_indicators_host::IndicatorHost, command: AgentCommand) {
        let desk = desks.active_id().unwrap();
        crate::agent_dispatch::dispatch_agent_chart_command(
            desks,
            desk,
            Some(taji_types::TurnId::new()),
            None,
            Some(host),
            command,
        )
        .expect("the add applies");
    }

    fn indicators(desks: &Desks) -> Vec<IndicatorRecord> {
        capture(desks.active().unwrap()).1.panes[0]
            .indicators
            .clone()
    }

    #[test]
    fn a_fresh_pane_holds_one_volume() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let (mut desks, pane) = desk_with_pane();
        apply(
            &mut desks,
            &host,
            default_indicator(&host, pane).expect("a default"),
        );
        let bound = indicators(&desks);
        assert_eq!(bound.len(), 1, "{bound:?}");
        assert_eq!(bound[0].snapshot.definition, "volume@1");
        assert_eq!(bound[0].snapshot.params["ma_length"], 20);
    }

    #[test]
    fn a_bare_name_binds_the_current_version() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let (mut desks, pane) = desk_with_pane();
        apply(
            &mut desks,
            &host,
            AgentCommand::AddIndicator(AddIndicatorCmd {
                pane_id: pane,
                definition: "macd".to_string(),
                params: serde_json::json!({ "fast": 12, "slow": 26, "signal": 9 }),
            }),
        );
        assert_eq!(indicators(&desks)[0].snapshot.definition, "macd@1");
    }

    /// A bare-name custom whose latest version gained an unset confirm input
    /// restores, for the store to show its fault.
    #[test]
    fn a_bare_custom_whose_new_version_gains_an_unset_confirm_input_restores() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let desk = DeskId::new();
        let version = |n: u32, inputs: &str| {
            taji_indicators_host::customs::Version {
            name: "foo".into(),
            n,
            source: "".into(),
            manifest: Some(serde_json::from_str(&format!(
                r#"{{"name":"Foo","pane":"own","inputs":[{inputs}],"plots":[["v",{{"kind":"line"}}]]}}"#
            ))
            .unwrap()),
            held: None,
        }
        };
        host.customs.insert(Some(desk), version(1, ""));
        host.customs.insert(
            Some(desk),
            version(2, r#"["level",{"kind":"price","confirm":true}]"#),
        );
        let rec = IndicatorRecord {
            id: taji_chart_objects::ObjectId::new(),
            snapshot: taji_chart_objects::IndicatorBindingSnapshot {
                definition: "foo".into(),
                params: serde_json::json!({}),
            },
            z_index: 0,
            visible: true,
            locked: false,
        };
        assert!(rebind_indicator(&host, desk, &rec).is_some());
    }

    /// Every record saved on a Desk restores: one whose version is written
    /// `@01` at the version it names, and one naming a version nothing has as
    /// it was, for the store to say why.
    #[test]
    fn a_record_at_a_version_not_written_as_it_is_restores_at_that_version() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let desk = DeskId::new();
        host.customs.insert(
            Some(desk),
            taji_indicators_host::customs::Version {
                name: "foo".into(),
                n: 1,
                source: "".into(),
                manifest: Some(crate::customs::tests::manifest()),
                held: None,
            },
        );
        for (saved, restored) in [
            ("foo@01", "foo@1"),
            ("foo@1", "foo@1"),
            ("foo", "foo"),
            ("foo@7", "foo@7"),
            ("ema@1", "ema@1"),
            ("ema@01", "ema@1"),
            ("ema@7", "ema@7"),
            ("gone@01", "gone@01"),
        ] {
            let rec = IndicatorRecord {
                id: taji_chart_objects::ObjectId::new(),
                snapshot: taji_chart_objects::IndicatorBindingSnapshot {
                    definition: saved.into(),
                    params: serde_json::json!({}),
                },
                z_index: 0,
                visible: true,
                locked: false,
            };
            let object = rebind_indicator(&host, desk, &rec).expect(saved);
            let binding = (object.as_any())
                .downcast_ref::<taji_indicators_host::IndicatorBinding>()
                .expect("a binding");
            assert_eq!(binding.definition, restored, "{saved}");
        }
    }

    #[test]
    fn a_restored_pane_holds_exactly_its_record() {
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let (mut desks, pane) = desk_with_pane();
        apply(
            &mut desks,
            &host,
            AgentCommand::AddIndicator(AddIndicatorCmd {
                pane_id: pane,
                definition: "sma".to_string(),
                params: serde_json::json!({ "period": 20 }),
            }),
        );
        let (meta, record) = capture(desks.active().unwrap());
        let mut rebind = |rec: &IndicatorRecord| {
            host.get_or_build(
                &rec.snapshot.definition,
                rec.snapshot.params.clone(),
                rec.id,
                taji_chart_objects::ChartObjectSource {
                    owner: taji_chart_objects::ObjectOwner::User,
                    desk_id: meta.id,
                    model: None,
                    turn_id: None,
                },
            )
            .ok()
        };
        let restored = Desk::from_record(
            meta.clone(),
            &record,
            HashMap::from([(pane, chart_pane(pane))]),
            &mut rebind,
        )
        .expect("the desk restores");
        assert_eq!(
            capture(&restored).1.panes[0].indicators,
            record.panes[0].indicators
        );
    }
}

#[cfg(test)]
mod link_venue_tests {
    use super::*;

    /// A vault that is not open refuses a pasted pair `vault` before any dial,
    /// not `storage_failed` after the probe.
    /// Its own state dir and no session: another test's open session, read
    /// against this machine's sealed state dir, would read `Unlocked`.
    #[test]
    fn a_pair_on_a_closed_vault_is_refused_vault_before_the_probe() {
        let _session = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        vault::lock_session();
        let dir = tempfile::tempdir().unwrap();
        vault::set_test_dir(Some(dir.path()));
        let pair = crate::wire::Typed(vec![
            ("key", "PKTEST".to_string()),
            ("secret", "secret".to_string()),
        ]);
        let auth = crate::wire::fixture::composed()
            .vendors()
            .auth(taji_alpaca::venue().wire());
        let refused =
            App::link_venue(taji_alpaca::venue(), taji_trading::Env::Paper, pair, auth).err();
        vault::set_test_dir(None);
        assert_eq!(refused, Some(Code::Vault));
    }

    use crate::entitlements::{Credentials, Linked, Seal};
    use crate::wire::LinkVerb;
    use serde_json::{Value, json};
    use std::sync::{Arc, OnceLock};
    use taji_plugin::Cx;
    use taji_plugin::vendor::{
        Accepted, Auth, Bind, BindError, Bound, Candidate, LinkFacts, LinkMethod, LinkVerdict,
        VendorError, VenueArm, VenueFacts,
    };
    use taji_trading::Env;

    static KEY: LinkFacts = LinkFacts::of(LinkMethod::Key);
    static GATEWAY: LinkFacts = LinkFacts::of(LinkMethod::Gateway);
    static LOGIN: LinkFacts = LinkFacts {
        method: LinkMethod::Login,
        typed: &["name", "word"],
        reveal: &["name"],
        ..LinkFacts::of(LinkMethod::Login)
    };
    static GRANT: LinkFacts = LinkFacts::of(LinkMethod::Oauth);
    static TOY_KEY: VenueFacts = VenueFacts {
        name: "Toy key",
        handle: "toykey",
        records: &[(Env::Paper, "toy-key"), (Env::Live, "toy-key-live")],
        link: Some(&KEY),
        ..VenueFacts::NONE
    };
    static TOY_GATEWAY: VenueFacts = VenueFacts {
        name: "Toy gateway",
        handle: "toygateway",
        records: &[(Env::Paper, "toy-gateway"), (Env::Live, "toy-gateway-live")],
        link: Some(&GATEWAY),
        ..VenueFacts::NONE
    };
    static TOY_LOGIN: VenueFacts = VenueFacts {
        name: "Toy login",
        handle: "toylogin",
        records: &[(Env::Paper, "toy-login")],
        link: Some(&LOGIN),
        ..VenueFacts::NONE
    };
    static TOY_GRANT: VenueFacts = VenueFacts {
        name: "Toy grant",
        handle: "toygrant",
        records: &[(Env::Live, "toy-grant")],
        public_client: true,
        link: Some(&GRANT),
        ..VenueFacts::NONE
    };
    static TOY_DENIED: VenueFacts = VenueFacts {
        name: "Toy denied",
        handle: "toydenied",
        records: &[(Env::Paper, "toy-denied")],
        link: Some(&KEY),
        ..VenueFacts::NONE
    };

    /// The stand-in venues: each one's id, facts, and the words its auth
    /// denies every login with, if it does.
    fn stand_ins() -> [(&'static str, &'static VenueFacts, Option<&'static str>); 5] {
        [
            ("toy-key", &TOY_KEY, None),
            ("toy-gateway", &TOY_GATEWAY, None),
            ("toy-login", &TOY_LOGIN, None),
            ("toy-grant", &TOY_GRANT, None),
            ("toy-denied", &TOY_DENIED, Some("first is not a login")),
        ]
    }

    /// A stand-in venue's arm: its facts, binding nothing.
    struct Toy(&'static str, &'static VenueFacts);

    #[async_trait::async_trait]
    impl VenueArm for Toy {
        fn id(&self) -> &'static str {
            self.0
        }
        async fn bind(&self, _: &Cx, _: Bind<'_>) -> Result<Bound, BindError> {
            Err(BindError::Never(VendorError::NoStoredCredentials))
        }
        fn facts(&self) -> &'static VenueFacts {
            self.1
        }
    }

    /// A stand-in venue's auth: denies in its words, or accepts the account
    /// `first`, named by the login's revealed `name` where it has one, its
    /// Gateway found at `toy:1`. A login that reveals an undeclared word is
    /// refused.
    struct Verdict(&'static str, Option<&'static str>);

    #[async_trait::async_trait]
    impl Auth for Verdict {
        fn id(&self) -> &'static str {
            self.0
        }
        fn hosts(&self, _: Env) -> Vec<String> {
            vec!["toy.invalid".to_string()]
        }
        async fn check(&self, candidate: Candidate<'_>) -> LinkVerdict {
            if let Some(words) = self.1 {
                return LinkVerdict::Denied(words.to_string());
            }
            let login = candidate.login;
            let undeclared = ["word", "key", "secret", "client_id", "refresh_token"];
            if login.is_some_and(|login| undeclared.iter().any(|w| login.reveal(w).is_ok())) {
                return LinkVerdict::Refused(taji_plugin::vendor::LinkRefusal::Key);
            }
            let named = login.and_then(|login| login.reveal("name").ok());
            LinkVerdict::Accepted(Accepted {
                accounts: vec![("first".into(), candidate.env == Env::Live, "toy".into())],
                named: Some(named.map_or_else(|| "first".to_string(), |name| name.to_string())),
                found: Some(("toy:1".into(), "first".into())),
                ..Accepted::default()
            })
        }
        async fn again(&self, candidate: Candidate<'_>) -> Option<LinkVerdict> {
            Some(self.check(candidate).await)
        }
    }

    /// The stand-ins registered as a plugin's are, once a process.
    fn vendors() -> &'static taji_trading::hub::Vendors {
        static VENDORS: OnceLock<taji_trading::hub::Vendors> = OnceLock::new();
        VENDORS.get_or_init(|| {
            let mut vendors = taji_trading::hub::Vendors::default();
            let arms = (stand_ins().into_iter())
                .map(|(id, facts, _)| Arc::new(Toy(id, facts)) as Arc<dyn VenueArm>)
                .collect();
            let auths = (stand_ins().into_iter())
                .map(|(id, _, denied)| Arc::new(Verdict(id, denied)) as Arc<dyn Auth>)
                .collect();
            vendors.add(Vec::new(), arms, auths).expect("the stand-ins");
            vendors
        })
    }

    /// A vault sealed and open in a state dir of its own, on this thread.
    struct Open {
        _dir: tempfile::TempDir,
        _session: std::sync::MutexGuard<'static, ()>,
    }

    impl Open {
        fn new() -> Self {
            Self::sealed(None)
        }

        /// Sealed with a device slot too: credential `id`, salt `[7; 32]`,
        /// secret `[9; 32]`.
        fn with_device() -> Self {
            Self::sealed(Some(vault::DeviceSlot {
                credential_id: b"id".to_vec(),
                salt: [7; 32],
                secret: zeroize::Zeroizing::new([9; 32]),
            }))
        }

        fn sealed(device: Option<vault::DeviceSlot>) -> Self {
            let session = vault::SESSION_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            vault::lock_session();
            let dir = tempfile::tempdir().expect("a state dir");
            vault::set_test_dir(Some(dir.path()));
            vault::seal_at(dir.path(), None, Some("toy-first-sealed"), device).expect("sealed");
            Self {
                _dir: dir,
                _session: session,
            }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            vault::lock_session();
            vault::set_test_dir(None);
        }
    }

    /// `link/venue/link`'s parse of `body`.
    fn parsed(body: &Value) -> (Venue, Env, crate::wire::Typed) {
        match crate::wire::link_verb("venue", "link", body.to_string().as_bytes()) {
            Some(Ok(LinkVerb::Venue { venue, env, typed })) => (venue, env, typed),
            Some(Err(reply)) => panic!("{body}: {}", String::from_utf8_lossy(&reply.body)),
            _ => panic!("{body}: not venue/link"),
        }
    }

    /// Each method links through `link/venue/link` on its venue's auth and
    /// seals what it proves: a key its typed pair, a Gateway the address it
    /// was found at (typed or not), a login its record, a public client's
    /// grant its tokens and nothing else. A venue the lookup finds no auth
    /// for is `method`.
    #[test]
    fn each_method_links_through_venue_link_and_seals_what_it_proves() {
        let _vault = Open::new();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let vendors = vendors();
        let link = |body: Value| -> Linked {
            let (venue, env, typed) = parsed(&body);
            let auth = vendors.auth(venue.wire());
            let (_, work) = App::link_venue(venue, env, typed, auth).expect("started");
            match runtime.block_on(work) {
                CeremonyOutcome::Linked(linked) => linked,
                other => panic!("{body}: {other:?}"),
            }
        };
        let pair = |linked: &Linked| {
            let Some(Seal::Pair(creds)) = &linked.seal else {
                panic!("a pair: {:?}", linked.seal);
            };
            crate::entitlements::store_venue_credential(linked.venue, linked.env, creds)
                .expect("sealed");
            let keys = vault::venue_keys(linked.venue).expect("read back");
            (keys.key().to_string(), keys.secret().to_string())
        };

        let key = link(json!({"venue": "toy-key", "key": "toy", "secret": "first"}));
        assert_eq!(key.env, Env::Paper);
        assert_eq!(key.accounts, [("first".into(), false, "toy".into())]);
        assert_eq!(pair(&key), ("toy".into(), "first".into()));

        for body in [
            json!({"venue": "toy-gateway", "key": "typed:1", "secret": "7"}),
            json!({"venue": "toy-gateway"}),
        ] {
            assert_eq!(pair(&link(body)), ("toy:1".into(), "first".into()));
        }

        let login = link(json!({"venue": "toy-login", "name": "toy", "word": "first"}));
        let Some(Seal::Login(record)) = &login.seal else {
            panic!("a login: {:?}", login.seal);
        };
        crate::entitlements::store_venue_login(login.venue, login.env, record, &[])
            .expect("sealed");
        let id = taji_secrets::ProviderId::new("toy-login").expect("an id");
        let sealed = (vault::session().expect("open").read(&id))
            .expect("read")
            .expect("sealed");
        let sealed: Value = serde_json::from_slice(sealed.expose()).expect("json");
        assert_eq!(
            [&sealed["method"], &sealed["name"], &sealed["word"]],
            [&json!("login"), &json!("toy"), &json!("first")]
        );
        assert!(
            sealed["device_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );

        let grant = link(json!({"venue": "toy-grant", "key": "toy", "secret": "first"}));
        assert_eq!(grant.env, Env::Live);
        let Some(Seal::Oauth(record)) = &grant.seal else {
            panic!("a grant: {:?}", grant.seal);
        };
        let words = [
            &record.env,
            &record.client_id,
            &record.refresh_token,
            &record.account,
            &record.client_secret,
            &record.access_token,
            &record.redirect_uri,
        ];
        assert_eq!(words, ["live", "first", "toy", "first", "", "", ""]);
        assert_eq!(record.expires_at_unix, 0);

        let (venue, env, typed) =
            parsed(&json!({"venue": "toy-key", "key": "toy", "secret": "first"}));
        assert_eq!(
            App::link_venue(venue, env, typed, None).err(),
            Some(Code::Method)
        );
    }

    /// A Gateway a link sealed on a port no venue declares is refused at every
    /// process plugin's CONNECT once the vault holding it is open, on either
    /// loopback; the next port is not.
    #[test]
    fn a_sealed_gateway_is_refused_at_connect() {
        let _vault = Open::new();
        let _ = vendors();
        let venue = Venue::from_wire("toy-gateway").expect("admitted");
        let creds = Credentials::new("127.0.0.1:4010".into(), "7".into());
        crate::entitlements::store_venue_credential(venue, Env::Live, &creds).expect("sealed");
        crate::plugin::fence(&vault::sealed_gateways([venue]));
        let at = |addr: &str| taji_host::proxy::venue_at(addr.parse().expect("an address"));
        assert_eq!(
            [at("127.0.0.1:4010"), at("[::1]:4010"), at("127.0.0.1:4011")],
            [Some("toy-gateway".into()), Some("toy-gateway".into()), None]
        );
    }

    /// The plugin a build registers the stand-ins through.
    struct StandIns;

    impl taji_plugin::Plugin for StandIns {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse("id = \"toys\"\nname = \"Toys\"\nversion = \"0.1.0\"\n")
        }
        fn build(&self, b: &mut taji_plugin::Build) {
            for (id, facts, denied) in stand_ins() {
                b.venue(Toy(id, facts));
                b.auth(Verdict(id, denied));
            }
        }
    }

    /// A plugin whose one node's read panics.
    struct Breaks;

    impl taji_plugin::Plugin for Breaks {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse(
                "id = \"breaks\"\nname = \"Breaks\"\nversion = \"0.1.0\"\n\n[[kernel.nodes]]\npath = \"breaks\"\ndescription = \"a read that panics\"\n",
            )
        }
        fn build(&self, b: &mut taji_plugin::Build) {
            b.node("breaks", |_| panic!("a read that breaks"));
        }
    }

    /// A read that panics is refused 500 `panicked`, and the loop answers on.
    #[test]
    fn a_read_that_panics_is_refused_and_the_loop_answers_on() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let mut registry = crate::plugin::Registry::default();
        registry.add(Arc::new(Breaks), &rig.app.wake, None);
        rig.app.plugins = Arc::new(registry);
        let (status, body) = app_fixture::got(&mut rig, "/read/breaks");
        assert_eq!(
            (status, &body["error"]),
            (500, &json!("panicked")),
            "{body}"
        );
        let (status, body) = app_fixture::got(&mut rig, "/read/desks");
        assert_eq!(status, 200, "{body}");
    }

    /// A rig whose plugins are the stand-ins.
    fn stand_in_rig() -> app_fixture::Rig {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let mut registry = crate::plugin::Registry::default();
        registry.add(Arc::new(StandIns), &rig.app.wake, None);
        rig.app.plugins = Arc::new(registry);
        rig
    }

    /// A venue that denies the login answers `link/venue/link` 409 with its
    /// own words, nothing sealed.
    #[test]
    fn a_denied_link_answers_409_with_the_venues_words() {
        let _vault = Open::new();
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-denied", "key": "toy", "secret": "first"});
        let ask = app_fixture::ask("POST", "/verb/link/venue/link", &body);
        let reply = rig.app.answer_wire(&ask);
        app_fixture::serve_through(&mut rig, "LinkCeremonyResult");
        let reply = reply.settled();
        let answered: Value = serde_json::from_slice(&reply.body).expect("json");
        assert_eq!(
            (reply.status, answered),
            (
                409,
                json!({"error": "denied", "reason": "first is not a login", "record": "toy-denied"})
            )
        );
        let id = taji_secrets::ProviderId::new("toy-denied").expect("an id");
        let vault = vault::session().expect("open");
        assert!(vault.read(&id).expect("read").is_none(), "nothing sealed");
    }

    /// The device faked in-process, its prompt answering `proved`, each
    /// prompt counted, and its key always [`Open::with_device`]'s secret; the
    /// OS's again when dropped. Made under [`Open`]'s session lock.
    struct Device(Arc<crate::entitlements::device::Fake>);

    impl Device {
        fn proving(proved: Result<(), crate::entitlements::device::DeviceError>) -> Self {
            use crate::entitlements::device;
            let fake = Arc::new(device::Fake {
                proved,
                derived: Ok([9; 32]),
                proves: 0.into(),
            });
            device::set_fake(Some(fake.clone()));
            Self(fake)
        }

        fn touched() -> Self {
            Self::proving(Ok(()))
        }

        fn cancelled() -> Self {
            Self::proving(Err(crate::entitlements::device::DeviceError::Cancelled))
        }

        /// Prompts shown.
        fn asks(&self) -> usize {
            self.0.proves.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            crate::entitlements::device::set_fake(None);
        }
    }

    /// The device as a stub `taji-unlock` running `answer` on every ask, each
    /// ask counted; the binary's own helper again when dropped. Made under
    /// [`Open`]'s session lock.
    #[cfg(target_os = "macos")]
    struct Helper(tempfile::TempDir);

    #[cfg(target_os = "macos")]
    impl Helper {
        /// [`Open::with_device`]'s secret.
        const TOUCH: &str =
            "printf '%s\\n' 0909090909090909090909090909090909090909090909090909090909090909";

        fn answering(answer: &str) -> Self {
            use crate::entitlements::device;
            let dir = tempfile::tempdir().expect("a helper dir");
            let asks = dir.path().join("asks");
            let body = format!("echo >> '{}'\n{answer}", asks.display());
            device::set_test_helper(Some(&device::stub_helper(dir.path(), &body)), device::ASK);
            Self(dir)
        }

        fn asks(&self) -> usize {
            std::fs::read_to_string(self.0.path().join("asks"))
                .map_or(0, |asks| asks.lines().count())
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Helper {
        fn drop(&mut self) {
            use crate::entitlements::device;
            device::set_test_helper(None, device::ASK);
        }
    }

    /// `link/venue/<verb>` of `body`, settled while the loop passes.
    fn linked(rig: &mut app_fixture::Rig, verb: &str, body: &Value) -> (u16, Value) {
        let ask = app_fixture::ask("POST", &format!("/verb/link/venue/{verb}"), body);
        let reply = rig.app.answer_wire(&ask);
        let asker = std::thread::spawn(move || {
            let reply = reply.settled();
            let body = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
            (reply.status, body)
        });
        super::vault_derive_tests::drive(rig, asker)
    }

    /// Whether `record` holds a sealed credential.
    fn sealed(record: &str) -> bool {
        let id = taji_secrets::ProviderId::new(record).expect("an id");
        let vault = vault::session().expect("open");
        vault.read(&id).expect("read").is_some()
    }

    const LIVE: &str = "toy-key-live";

    /// A live link on a vault with a device slot asks the device once, then
    /// links and seals the live record.
    #[test]
    fn a_live_venue_link_asks_the_device_once_then_links() {
        let _vault = Open::with_device();
        let device = Device::touched();
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-key", "env": "live", "key": "toy", "secret": "first"});
        let (status, answered) = linked(&mut rig, "link", &body);
        assert_eq!(status, 200, "{answered}");
        assert_eq!(answered["record"], json!(LIVE));
        assert_eq!(device.asks(), 1);
        assert!(sealed(LIVE));
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// A dismissed ask answers 409 `cancelled`: no ceremony ran, so nothing
    /// was dialed, and nothing is sealed. The slot's key still answers, as
    /// Windows Hello's signed with no prompt shown: the prompt proves.
    #[test]
    fn a_live_venue_link_the_device_cancels_dials_and_seals_nothing() {
        let _vault = Open::with_device();
        let device = Device::cancelled();
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-key", "env": "live", "key": "toy", "secret": "first"});
        let (status, answered) = linked(&mut rig, "link", &body);
        assert_eq!(
            (status, &answered["error"]),
            (409, &json!("cancelled")),
            "{answered}"
        );
        assert_eq!(device.asks(), 1);
        assert_eq!(
            rig.app.linking.node().1["verb"],
            Value::Null,
            "no ceremony ran"
        );
        assert!(!sealed(LIVE));
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// A paper link never asks the device.
    #[test]
    fn a_paper_venue_link_never_asks_the_device() {
        let _vault = Open::with_device();
        let device = Device::touched();
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-key", "key": "toy", "secret": "first"});
        let (status, answered) = linked(&mut rig, "link", &body);
        assert_eq!(status, 200, "{answered}");
        assert_eq!(device.asks(), 0);
    }

    /// With no device slot a live link asks nothing and links.
    #[test]
    fn a_live_venue_link_with_no_device_slot_asks_nothing() {
        let _vault = Open::new();
        let device = Device::touched();
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-key", "env": "live", "key": "toy", "secret": "first"});
        let (status, answered) = linked(&mut rig, "link", &body);
        assert_eq!(status, 200, "{answered}");
        assert_eq!(device.asks(), 0);
        assert!(sealed(LIVE));
    }

    /// A cancel while the device asks ends the live link as any cancel
    /// does: its call 409 `cancelled`, read at `last.err`, nothing dialed or
    /// sealed, the slot free, and the helper, so the OS prompt, gone.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_cancel_while_the_device_asks_ends_the_live_link() {
        use crate::entitlements::device;
        let _vault = Open::with_device();
        let device = Helper::answering(&format!(
            "echo $$ > \"${{0%/*}}/pid\"\nwhile [ ! -e \"${{0%/*}}/touched\" ]; do /bin/sleep 0.05; done\n{}",
            Helper::TOUCH
        ));
        // Past the hang guard, so only the cancel can end the helper in time.
        device::set_test_helper(
            Some(&device.0.path().join("taji-unlock")),
            taji_types::testing::HANG * 2,
        );
        let mut rig = stand_in_rig();
        let body = json!({"venue": "toy-key", "env": "live", "key": "toy", "secret": "first"});
        let reply = rig
            .app
            .answer_wire(&app_fixture::ask("POST", "/verb/link/venue/link", &body));
        // The pid's whole line, not the ask's: a cancel between the two kills
        // the helper before it names itself.
        let pid = device.0.path().join("pid");
        taji_types::testing::until("the device asks", || {
            std::fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'))
        });
        let cancelled = rig.app.answer_wire(&app_fixture::ask(
            "POST",
            "/verb/link/venue/cancel",
            &json!({}),
        ));
        let cancelled = cancelled.settled();
        assert_eq!(
            cancelled.status,
            200,
            "{}",
            String::from_utf8_lossy(&cancelled.body)
        );
        let asker = std::thread::spawn(move || {
            let reply = reply.settled();
            (reply.status, serde_json::from_slice::<Value>(&reply.body))
        });
        let (status, answered) = super::vault_derive_tests::drive(&mut rig, asker);
        let answered = answered.expect("json");
        assert_eq!(
            (status, &answered["error"]),
            (409, &json!("cancelled")),
            "{answered}"
        );
        let (linking, last) = rig.app.linking.node();
        assert_eq!(linking["verb"], Value::Null, "no link in flight");
        assert_eq!(
            [&last["verb"], &last["err"]],
            [&json!("venue/link"), &json!("cancelled")]
        );
        assert!(!sealed(LIVE));
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
        assert_eq!(device.asks(), 1);
        let pid: libc::pid_t = std::fs::read_to_string(pid)
            .expect("the helper's pid")
            .trim()
            .parse()
            .expect("a pid");
        // SAFETY: signal 0 sends nothing; it only asks whether `pid` lives.
        taji_types::testing::until("the helper is gone", || unsafe { libc::kill(pid, 0) != 0 });
    }

    /// `link/venue/oauth` on `id`'s stand-in, the device dismissing its ask:
    /// 409 `cancelled`, one ask, nothing exchanged or sealed, the slot free.
    fn an_oauth_sign_in_the_device_cancels(id: &'static str, facts: &'static VenueFacts) {
        let _vault = Open::with_device();
        let device = Device::cancelled();
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let mut registry = crate::plugin::Registry::default();
        registry.add(Arc::new(Given(id, facts)), &rig.app.wake, None);
        rig.app.plugins = Arc::new(registry);
        let body =
            json!({"venue": id, "key": "toy", "secret": "first", "refresh_token": "toy-refresh"});
        let (status, answered) = linked(&mut rig, "oauth", &body);
        assert_eq!(
            (status, &answered["error"]),
            (409, &json!("cancelled")),
            "{id}: {answered}"
        );
        assert_eq!(device.asks(), 1, "{id}");
        assert!(!sealed(id), "{id}");
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// A live OAuth sign-in asks the device as a live pair does.
    #[test]
    fn a_live_oauth_sign_in_asks_the_device_first() {
        an_oauth_sign_in_the_device_cancels("toy-given", &TOY_GIVEN);
    }

    /// A sign-in whose one record also holds paper asks the device too: it
    /// can mint live rows.
    #[test]
    fn a_sign_in_whose_record_holds_live_asks_the_device_first() {
        an_oauth_sign_in_the_device_cancels("toy-both", &TOY_BOTH);
    }

    /// The device proves before the sign-in begins: on a callback port
    /// already held, a refused proof answers `cancelled`, not `port`, so no
    /// listener was bound and no certificate trusted ahead of the prompt.
    #[test]
    fn a_live_sign_in_asks_the_device_before_it_binds_its_port() {
        let _vault = Open::with_device();
        let device = Device::cancelled();
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let mut registry = crate::plugin::Registry::default();
        registry.add(
            Arc::new(Given("toy-lapses", &TOY_LAPSES)),
            &rig.app.wake,
            None,
        );
        rig.app.plugins = Arc::new(registry);
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = held.local_addr().expect("bound").port();
        let body = json!({"venue": "toy-lapses", "key": "toy", "secret": "first",
            "callback": format!("http://localhost:{port}/cb")});
        let (status, answered) = linked(&mut rig, "oauth", &body);
        assert_eq!(
            (status, &answered["error"]),
            (409, &json!("cancelled")),
            "{answered}"
        );
        assert_eq!(device.asks(), 1);
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// A key venue re-detects on the pair sealed under its first record,
    /// sealing nothing; a Gateway re-detects nothing and is `method` at once.
    #[test]
    fn a_key_venue_re_detects_and_a_gateway_is_method_at_once() {
        let _vault = Open::new();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let vendors = vendors();
        let key = Venue::from_wire("toy-key").expect("registered");
        let typed = Credentials::new("toy".into(), "first".into());
        crate::entitlements::store_venue_credential(key, Env::Paper, &typed).expect("sealed");
        let (_, work) = App::redetect(key, vendors.auth("toy-key")).expect("started");
        let CeremonyOutcome::Linked(again) = runtime.block_on(work) else {
            panic!("re-detected");
        };
        assert!(again.seal.is_none(), "a re-detect seals nothing");

        let gateway = Venue::from_wire("toy-gateway").expect("registered");
        let refused = App::redetect(gateway, vendors.auth("toy-gateway")).err();
        assert_eq!(refused, Some(Code::Method));
    }

    static LAPSES: LinkFacts = LinkFacts {
        lapses_s: Some(604_800),
        callback: true,
        ..LinkFacts::of(LinkMethod::Oauth)
    };
    static FIXED: LinkFacts = LinkFacts::of(LinkMethod::Oauth);
    static TOY_LAPSES: VenueFacts = VenueFacts {
        name: "Toy lapses",
        handle: "toylapses",
        records: &[(Env::Live, "toy-lapses")],
        link: Some(&LAPSES),
        ..VenueFacts::NONE
    };
    static TOY_FIXED: VenueFacts = VenueFacts {
        name: "Toy fixed",
        handle: "toyfixed",
        records: &[(Env::Paper, "toy-fixed")],
        link: Some(&FIXED),
        ..VenueFacts::NONE
    };

    /// A stand-in venue's sign-in: its code exchanged at `token` in the form,
    /// no PKCE, called back at `callback`; every check accepts `first`.
    struct SignsIn {
        id: &'static str,
        token: String,
        callback: String,
    }

    #[async_trait::async_trait]
    impl Auth for SignsIn {
        fn id(&self) -> &'static str {
            self.id
        }
        fn hosts(&self, _: Env) -> Vec<String> {
            vec!["toy.invalid".to_string()]
        }
        async fn check(&self, _: Candidate<'_>) -> LinkVerdict {
            LinkVerdict::Accepted(Accepted {
                accounts: vec![("first".into(), true, "toy".into())],
                named: Some("first".into()),
                ..Accepted::default()
            })
        }
        fn sign_in(&self) -> Option<taji_plugin::SignInDecl> {
            Some(taji_plugin::SignInDecl {
                kind: taji_plugin::SignInKind::Oauth,
                hosts: Vec::new(),
                seal: Vec::new(),
                posts: Vec::new(),
                authorize: Some("https://toy.invalid/authorize".into()),
                token: Some(self.token.clone()),
                scopes: None,
                audience: None,
                resource: None,
                callback: Some(self.callback.clone()),
                client_auth: Some(taji_plugin::ClientAuth::Form),
                pkce: false,
            })
        }
    }

    static GIVEN: LinkFacts = LinkFacts {
        refresh_given: true,
        ..LinkFacts::of(LinkMethod::Oauth)
    };
    static TOY_GIVEN: VenueFacts = VenueFacts {
        name: "Toy given",
        handle: "toygiven",
        records: &[(Env::Live, "toy-given")],
        link: Some(&GIVEN),
        ..VenueFacts::NONE
    };

    /// One sign-in that lists paper and live accounts alike, so one record.
    static TOY_BOTH: VenueFacts = VenueFacts {
        name: "Toy both",
        handle: "toyboth",
        records: &[(Env::Paper, "toy-both"), (Env::Live, "toy-both")],
        link: Some(&GIVEN),
        ..VenueFacts::NONE
    };

    /// The plugin a build registers an OAuth venue through, which takes a
    /// refresh token given and so opens no sign-in page.
    struct Given(&'static str, &'static VenueFacts);

    impl taji_plugin::Plugin for Given {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse("id = \"given\"\nname = \"Given\"\nversion = \"0.1.0\"\n")
        }
        fn build(&self, b: &mut taji_plugin::Build) {
            b.venue(Toy(self.0, self.1));
            b.auth(SignsIn {
                id: self.0,
                token: "http://toy.invalid/token".into(),
                callback: "http://localhost:1/cb".into(),
            });
        }
    }

    /// A loopback port nothing holds right now.
    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .expect("a port")
            .port()
    }

    /// `id`'s stand-in sign-in, called back at `http://localhost:<port>/cb`.
    fn signs_in(id: &'static str, token: &str, port: u16) -> Arc<dyn Auth> {
        Arc::new(SignsIn {
            id,
            token: token.to_string(),
            callback: format!("http://localhost:{port}/cb"),
        })
    }

    /// `url`'s query value for `key`, as sent.
    fn query_of(url: &str, key: &str) -> Option<String> {
        let (_, query) = url.split_once('?')?;
        (query.split('&'))
            .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
            .map(str::to_string)
    }

    /// A sealed sign-in of `venue`'s, called back at `callback`.
    fn seal_sign_in(venue: Venue, callback: &str) {
        let record = taji_secrets::oauth::OAuthRecord {
            env: "live".into(),
            client_id: "toy".into(),
            client_secret: "first".into(),
            refresh_token: "toy-refresh".into(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: String::new(),
            redirect_uri: callback.into(),
            issued_at_unix: 0,
        };
        crate::entitlements::store_venue_oauth(venue, &record).expect("sealed");
    }

    /// With nothing typed, a venue whose sign-in lapses signs in again as its
    /// sealed client on its sealed callback; one whose sign-in does not is
    /// `key`, a record sealed or not.
    #[test]
    fn a_venue_whose_sign_in_lapses_signs_in_again_with_nothing_typed() {
        let _vault = Open::new();
        let lapses = taji_trading::venues::standin::venue("toy-lapses", &TOY_LAPSES);
        let fixed = taji_trading::venues::standin::venue("toy-fixed", &TOY_FIXED);
        let (declared, sealed) = (free_port(), free_port());
        let sealed_callback = format!("http://localhost:{sealed}/again");
        seal_sign_in(lapses, &sealed_callback);
        seal_sign_in(fixed, &sealed_callback);

        let auth = signs_in("toy-lapses", "http://toy.invalid/token", declared);
        let ((record, _), url) =
            App::link_oauth(lapses, None, None, None, None, Some(auth)).expect("signed in again");
        assert_eq!(record, "toy-lapses");
        let url = url.expect("a sign-in page");
        assert_eq!(query_of(&url, "client_id").as_deref(), Some("toy"));
        assert_eq!(
            query_of(&url, "redirect_uri"),
            Some(format!("http%3A%2F%2Flocalhost%3A{sealed}%2Fagain"))
        );

        let auth = signs_in("toy-fixed", "http://toy.invalid/token", declared);
        assert_eq!(
            App::link_oauth(fixed, None, None, None, None, Some(auth)).err(),
            Some(Code::Key)
        );
    }

    /// A stand-in venue's auth that counts the revokes it is asked for.
    struct Revokes(&'static str, Arc<std::sync::atomic::AtomicUsize>);

    #[async_trait::async_trait]
    impl Auth for Revokes {
        fn id(&self) -> &'static str {
            self.0
        }
        fn hosts(&self, _: Env) -> Vec<String> {
            vec!["toy.invalid".to_string()]
        }
        async fn check(&self, _: Candidate<'_>) -> LinkVerdict {
            LinkVerdict::Refused(taji_plugin::vendor::LinkRefusal::Unreachable)
        }
        async fn revoke(&self, candidate: Candidate<'_>) {
            assert!(candidate.login.is_some(), "the sealed sign-in's login");
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// An unlink asks the vendor to revoke a sealed OAuth sign-in, and asks
    /// nothing where none is sealed or the venue links by a key.
    #[test]
    fn an_unlink_asks_the_vendor_to_revoke_a_sealed_sign_in() {
        let _vault = Open::new();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let vendors = vendors();
        let fixed = taji_trading::venues::standin::venue("toy-fixed", &TOY_FIXED);
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let auth = || Some(Arc::new(Revokes("toy-fixed", asked.clone())) as Arc<dyn Auth>);

        assert!(App::revoke(fixed, auth()).is_none(), "nothing sealed");
        seal_sign_in(fixed, "http://localhost:1/cb");
        runtime.block_on(App::revoke(fixed, auth()).expect("a revoke"));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);

        let key = Venue::from_wire("toy-key").expect("registered");
        let typed = Credentials::new("toy".into(), "first".into());
        crate::entitlements::store_venue_credential(key, Env::Paper, &typed).expect("sealed");
        assert!(App::revoke(key, vendors.auth("toy-key")).is_none());
    }

    /// A typed callback must keep the declared one's scheme and host: another
    /// scheme or host is `callback`, another port or path signs in on it.
    #[test]
    fn a_callback_off_the_declared_scheme_and_host_is_callback() {
        let _vault = Open::new();
        let lapses = taji_trading::venues::standin::venue("toy-lapses", &TOY_LAPSES);
        let port = free_port();
        let begin = |callback: String| {
            let auth = signs_in("toy-lapses", "http://toy.invalid/token", free_port());
            let (key, secret) = (Some("toy".to_string()), Some("first".to_string()));
            App::link_oauth(lapses, key, secret, Some(callback), None, Some(auth))
        };
        for off in [
            format!("https://localhost:{port}/cb"),
            format!("http://127.0.0.1:{port}/cb"),
            format!("http://toy.invalid:{port}/cb"),
            "http://localhost/cb".to_string(),
        ] {
            assert_eq!(begin(off.clone()).err(), Some(Code::Callback), "{off}");
        }
        let on = format!("http://localhost:{port}/mine");
        let (_, url) = begin(on.clone()).expect("signed in on it");
        assert_eq!(
            query_of(&url.expect("a sign-in page"), "redirect_uri"),
            Some(format!("http%3A%2F%2Flocalhost%3A{port}%2Fmine"))
        );
    }

    /// An exchange that answers no `expires_in` seals an expiry of 0: the
    /// record refreshes before its first call.
    #[test]
    fn an_answer_with_no_expires_in_seals_0() {
        use std::io::{Read as _, Write as _};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let _vault = Open::new();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let server = runtime.block_on(MockServer::start());
        runtime.block_on(
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "access_token": "made-up-access", "refresh_token": "made-up-refresh",
                })))
                .expect(1)
                .mount(&server),
        );
        let lapses = taji_trading::venues::standin::venue("toy-lapses", &TOY_LAPSES);
        let port = free_port();
        let auth = signs_in("toy-lapses", &format!("{}/token", server.uri()), port);
        let (key, secret) = (Some("toy".to_string()), Some("first".to_string()));
        let ((_, work), url) =
            App::link_oauth(lapses, key, secret, None, None, Some(auth)).expect("begun");
        let state = query_of(&url.expect("a sign-in page"), "state").expect("a state");
        std::thread::spawn(move || {
            let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the loopback");
            tcp.write_all(
                format!("GET /cb?code=C-1&state={state} HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .as_bytes(),
            )
            .expect("sent");
            let _ = tcp.read_to_string(&mut String::new());
        });
        let CeremonyOutcome::Linked(linked) = runtime.block_on(work) else {
            panic!("linked");
        };
        let Some(Seal::Oauth(record)) = &linked.seal else {
            panic!("a record: {:?}", linked.seal);
        };
        assert_eq!(record.refresh_token, "made-up-refresh");
        assert_eq!(record.expires_at_unix, 0);
    }
}

#[cfg(test)]
mod watch_feed_tests {
    use super::*;
    use taji_brokerage::{DataProduct, QuoteTick};
    use taji_trading::hub::TickEvent;

    /// A mid f64 rounds (0.1 and 0.2 halve to 0.15000000000000002) reaches
    /// the watchlist row exact.
    #[test]
    fn a_watchlist_last_is_the_quotes_decimal() {
        let (tx, ticks) = taji_trading::hub::Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:AAPL"),
            taji_brokerage::EquitySession::H24,
            taji_alpaca::provider(),
        );
        let mut feed = WatchFeed {
            held: Ok(ticks),
            spot: None,
            spot_at: i64::MIN,
            asked: Some(Instant::now()),
            daily: crate::watchlist::Daily::default(),
            windows: HashMap::new(),
        };
        tx.send(TickEvent::Quote(QuoteTick {
            volume: None,
            symbol: "AAPL".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider: taji_alpaca::provider(),
            bid_price: Some(rust_decimal::Decimal::new(1, 1)),
            ask_price: Some(rust_decimal::Decimal::new(2, 1)),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 0,
            delayed: Some(false),
            halted: None,
            session: None,
        }))
        .expect("held");
        feed.drain();
        assert_eq!(feed.quote().last, Some(rust_decimal::Decimal::new(15, 2)));
        assert_eq!(
            serde_json::json!(crate::watchlist::figures(&feed.quote()))["last"],
            serde_json::json!("0.15")
        );
    }
}

/// What the loop gives a sweep of the written plugins ([`App::sweep_written`]).
#[cfg(test)]
mod sweep_written_tests {
    use super::*;

    /// A rig on one Desk, its Desks kept under the directory returned.
    fn keeping() -> (app_fixture::Rig, tempfile::TempDir) {
        let mut rig = app_fixture::app(crate::fake::stack_with_pane("equity:AAPL").0);
        let root = tempfile::tempdir().expect("a desks root");
        rig.keep_at(root.path());
        (rig, root)
    }

    fn pane() -> taji_pane_layout::persist::PaneKindRecord {
        taji_pane_layout::persist::PaneKindRecord::Plugin("mine.pane".into())
    }

    /// A boot keeping no Desk, stateless or a snapshot's, sweeps nothing (S1).
    #[test]
    fn a_boot_that_keeps_no_desk_never_sweeps() {
        let now = taji_types::clock::system_now();
        let (mut kept, _root) = keeping();
        assert!(kept.app.sweep_written(now).is_some(), "a boot that does");
        let mut stateless = app_fixture::app(Desks::empty());
        assert!(stateless.app.sweep_written(now).is_none());
        let snapshot = tempfile::tempdir().expect("a snapshot dir");
        crate::tree::tests::tree()
            .write(snapshot.path(), None)
            .expect("written");
        let mut rig = app_fixture::app(Desks::empty());
        assert!(rig.app.boot_snapshot(snapshot.path(), 800.0, 600.0));
        assert!(rig.app.sweep_written(now).is_none());
    }

    #[test]
    fn a_loop_with_work_waiting_does_not_sweep() {
        let now = taji_types::clock::system_now();
        let (mut rig, _root) = keeping();
        rig.app.asked.store(1, std::sync::atomic::Ordering::SeqCst);
        assert!(rig.app.sweep_written(now).is_none());
        rig.app.asked.store(0, std::sync::atomic::Ordering::SeqCst);
        assert!(rig.app.sweep_written(now).is_some());
    }

    #[test]
    fn every_desks_answers_and_shelved_layouts_are_named() {
        let (mut rig, _root) = keeping();
        assert!(!rig.app.named().contains("mine"));
        let desk = rig.app.desks.all()[0].id;
        rig.app
            .desks
            .answer_add(
                desk,
                pane(),
                serde_json::json!({}),
                None,
                None,
                now_utc_secs(),
            )
            .expect("an answer");
        assert!(rig.app.named().contains("mine.pane"), "an open answer");

        let (mut rig, _root) = keeping();
        let desk = rig.app.desks.all()[0].id;
        let desk = rig.app.desks.get_mut(desk).expect("the Desk");
        let mut shelf = taji_pane_layout::persist::capture_shelf(desk);
        shelf.panes = vec![taji_pane_layout::persist::PaneRecord::of_kind(1, pane())];
        desk.layouts.push(taji_pane_layout::persist::LayoutSlot {
            id: 2,
            name: "shelved".into(),
            shelved: Some(shelf),
        });
        assert!(rig.app.named().contains("mine.pane"), "a shelved layout");
    }

    /// A draft a plugin's pane staged, and one your agent staged having read it (A3).
    #[test]
    fn a_pending_draft_is_named() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (mut rig, _root) = keeping();
        let tokio = rig.app.tokio_handle.clone();
        let (trading, _rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        let model = rig.app.trading.models()[0].clone();
        model.mark(
            "AMD",
            rust_decimal::Decimal::new(20_000, 2),
            taji_types::clock::now(),
        );
        let mut draft = taji_trading::Draft::human(
            "equity:AMD".parse().unwrap(),
            rust_decimal::Decimal::new(10_000, 2),
            rust_decimal::Decimal::new(20_000, 2),
            taji_brokerage::intent::Side::Buy,
        );
        model.stage(draft.clone()).expect("the draft seats");
        assert!(!rig.app.named().contains("mine"), "yours");
        rig.app.agents.propose(
            model.account(),
            vec![crate::badge::Sourced::yours("mine@1".into())],
            None,
            false,
        );
        assert!(rig.app.named().contains("mine@1"), "read before the stage");
        (rig.app.agents).propose(model.account(), Vec::new(), None, false);
        assert!(!rig.app.named().contains("mine"));
        draft.actor = taji_trading::Actor::Pane(taji_trading::PaneRef {
            plugin: "mine".into(),
            version: "1".into(),
            written: true,
        });
        model.stage(draft).expect("the draft seats");
        assert!(rig.app.named().contains("mine"), "its pane's own");
    }
}

#[cfg(test)]
mod new_desk_tests {
    use super::*;

    /// A stack whose one desk's primary chart is bound to `symbol`.
    fn desk_on(symbol: &str) -> Desks {
        let (mut desks, pane) = crate::tree::tests::stack_with_pane(symbol);
        desks.active_mut().unwrap().set_primary_chart_pane_id(pane);
        desks
    }

    /// A fresh install's one desk opens on SPY, daily.
    #[test]
    fn with_no_desk_a_new_desk_opens_on_spy_daily() {
        if std::env::var_os("TAJI_SYMBOL").is_some() || std::env::var_os("TAJI_TIMEFRAME").is_some()
        {
            return;
        }
        let binding = new_desk_binding(None);
        assert_eq!(
            (binding.symbol, binding.timeframe),
            (crate::it("equity:SPY"), Timeframe::Daily)
        );
    }

    #[test]
    fn a_new_desk_from_a_users_desk_clones_its_binding() {
        let desks = desk_on("equity:SIMQ");
        let binding = new_desk_binding(desks.active());
        assert_eq!(binding.symbol, crate::it("equity:SIMQ"));
        assert_eq!(binding.timeframe, Timeframe::FiveMinute);
    }

    /// A layout may hold no chart: a new desk then opens on the desk's fallback, never refused.
    #[test]
    fn a_new_desk_from_a_desk_with_no_chart_opens_on_its_fallback() {
        let mut desks = desk_on("equity:SIMQ");
        let desk = desks.active_mut().unwrap();
        desk.layout = taji_pane_layout::DeskLayout::Empty;
        desk.primary_chart_pane_id = None;
        let want = desk.resolve_extra_pane_binding();
        assert_eq!(new_desk_binding(desks.active()), want);
    }

    /// A deleted Desk's converted bars leave the handles with it.
    #[test]
    fn deleting_a_desk_drops_its_bar_handles() {
        let (desks, _) = crate::tree::tests::desk_of_charts(2, 5);
        let mut rig = super::app_fixture::app(desks);
        let id = rig.app.desks.active_id().expect("a Desk");
        assert!(rig.app.tree_of(id).is_some());
        assert_eq!(rig.app.bar_handles.borrow().len(), 2);
        rig.app.delete_desk(id).expect("deleted");
        assert_eq!(rig.app.bar_handles.borrow().len(), 0);
    }

    /// The oracle: through a forming tick, a new period and a reload off the
    /// pipeline, the kernel's tree over its shared bar handles and the
    /// indicator series it rebuilt from their first written row is the tree a
    /// fresh `from_desk` builds off the same Desk with every series built
    /// whole, bar for bar, point for point and node for node.
    #[test]
    fn the_kernels_shared_bars_are_the_bars_from_desk_converts() {
        use super::lane_tests::{bar, bench_key, bench_tick, seated_rig};
        const SYMBOLS: [&str; 2] = ["AAPL", "MSFT"];
        let (mut rig, id, panes) = seated_rig(&SYMBOLS, 50);
        let ticks: [(&str, Vec<DataMessage>); 5] = [
            ("untouched", Vec::new()),
            (
                "a new period",
                vec![bench_tick("AAPL", 100, 50, 101.0, false)],
            ),
            (
                "a forming tick",
                vec![bench_tick("AAPL", 100, 50, 102.5, false)],
            ),
            (
                "a close and the next forming bar",
                vec![
                    bench_tick("AAPL", 100, 50, 103.0, true),
                    bench_tick("AAPL", 100, 51, 99.0, false),
                ],
            ),
            (
                "a reload",
                vec![DataMessage::AtomicLoad {
                    bars: (0..60).map(bar).collect(),
                    source: data::BarSource::Store,
                    request_id: 100,
                    key: bench_key("AAPL"),
                }],
            ),
        ];
        for (what, messages) in ticks {
            for message in messages {
                rig.feed.send(message).expect("the feed");
            }
            rig.app.turn();
            while !rig.app.backlog.is_empty() {
                rig.app.turn();
            }
            let written = |tree: crate::tree::Tree| {
                assert!(tree.cost().indicator_points > 0, "{what}: an SMA a pane");
                let dir = tempfile::tempdir().expect("a snapshot dir");
                tree.write(dir.path(), None).expect("the tree writes");
                let read = |name: String| std::fs::read_to_string(dir.path().join(name));
                let bars: Vec<_> = panes
                    .iter()
                    .map(|pane| read(format!("bars/{pane}.json")).expect("its bars"))
                    .collect();
                (read("tree.json".into()).expect("tree.json"), bars)
            };
            let shared = written(rig.app.tree_of(id).expect("the active Desk"));
            rig.app.indicators.forget_every_drawn();
            let fresh = written(
                crate::tree::Tree::from_desk(rig.app.desks.active().expect("a Desk"))
                    .with_indicators(&rig.app.indicators)
                    .with_loading(|pane| rig.app.loading(pane)),
            );
            assert_eq!(shared, fresh, "{what}");
        }
    }
}

/// The smallest whole [`App`]: no desks directory, no wire, an inert trading root, and a
/// pipeline whose messages are what the test sends ([`data::PipelineHandle::fed`]).
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod app_fixture {
    use super::{
        App, DailyPass, DeskId, Desks, HashMap, HashSet, Instant, UserEvent, VecDeque, data,
        default_tz, event_kind, mpsc,
    };
    use serde_json::Value;

    pub use taji_types::testing::HANG;

    /// The app, the runtime its handle names, the pipeline's sender and the
    /// state dir; all four live as long as the test.
    pub struct Rig {
        pub(super) app: App,
        #[cfg_attr(
            not(test),
            expect(dead_code, reason = "a dependent's rig only holds it open")
        )]
        pub(super) feed: data::MessageSender,
        /// What the pipeline was asked since the test last drained it.
        #[cfg_attr(
            not(test),
            expect(dead_code, reason = "a dependent's rig only holds it open")
        )]
        pub(super) commands: tokio::sync::mpsc::UnboundedReceiver<data::DataCommand>,
        pub(super) events: mpsc::Receiver<UserEvent>,
        _runtime: tokio::runtime::Runtime,
        pub(super) state: tempfile::TempDir,
        /// The seated flights' wakes, once [`Rig::seat`] has seated them.
        wakes: Option<mpsc::Receiver<crate::trading::Wake>>,
    }

    /// An [`App`] over `desks`.
    pub fn app(desks: Desks) -> Rig {
        #[cfg(test)]
        let _vendors = crate::wire::fixture::composed();
        let state = tempfile::tempdir().expect("a state dir");
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let tokio_handle = runtime.handle().clone();
        let (wake, lanes) = data::wake_lanes();
        let (pipeline, feed, commands) = data::PipelineHandle::fed_capturing(Some(wake.clone()));
        let changes = crate::wire::ws::Stamper::booted();
        let indicator_host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let studies = crate::study::runs::Runs::framing(changes.clone());
        let reaper = crate::written::reaper::Reaper::new(
            crate::written::reaper::Policy::default(),
            &changes,
        );
        let app = App {
            native: std::sync::Arc::new(crate::native::Native::new(None)),
            events: crate::wire::events::Events::new(changes.clone()),
            quit_requested: false,
            desks,
            restore_plan: None,
            loaded_desks: Vec::new(),
            desks_root: None,
            agents: std::sync::Arc::new(crate::wire::agents::Agents::boot(state.path())),
            update: std::sync::Arc::new(crate::update::Update::new(state.path().into())),
            series: HashMap::new(),
            plugins: std::sync::Arc::new(crate::plugin::Registry::default()),
            installed: crate::install::Installed::idle(state.path()),
            watch_feeds: HashMap::new(),
            dailies: DailyPass::default(),
            cells: crate::reach::Cells::default(),
            trades_as: HashMap::new(),
            last_persisted_desks: HashMap::new(),
            kv_refused: HashMap::new(),
            last_persist: Instant::now(),
            last_poll: Instant::now(),
            recorder: crate::recorder::Recorder::new(
                taji_types::clock::now(),
                crate::recorder::Listing::default(),
                changes.clone(),
            ),
            over_budget_turns: 0,
            changes,
            small: None,
            settings: Some(Box::leak(Box::new(crate::wire::settings::Settings::load(
                state.path(),
            )))),
            tokio_handle,
            wake,
            display_tz: default_tz(),
            stage: crate::wire::Stage::Paper,
            cursor: crate::wire::Crosshair::default(),
            point: crate::wire::Pointer::default(),
            takeaways: crate::wire::Takeaways::default(),
            sources: crate::wire::ToolSources::default(),
            pipeline,
            users: lanes.users,
            asked: lanes.asked,
            backlog: VecDeque::new(),
            persist_pending: VecDeque::new(),
            last_reconcile: Instant::now(),
            deep_history_in_flight: None,
            panned: HashSet::new(),
            deep_history_exhausted: HashSet::new(),
            deep_history_refused: HashMap::new(),
            load_refused: HashMap::new(),
            frozen_refused: HashMap::new(),
            pending_wire_range: None,
            previews: crate::preview_lease::Leases::default(),
            time_to_drawable_pending: None,
            reveal_context: None,
            deep_history_started_at: None,
            indicators: crate::indicators::Store::new(indicator_host.clone()),
            indicator_host,
            indicator_sinks: std::sync::Arc::new(crate::indicators::Sinks::default()),
            pane_edits: HashMap::new(),
            agent_props: HashMap::new(),
            undo_framed: std::cell::RefCell::default(),
            trading: crate::trading::TradingState::inert(),
            strategy_lanes: crate::strategies::lane::Lanes::default(),
            tickets: std::collections::BTreeMap::new(),
            draft_quotes: std::collections::BTreeMap::new(),
            link_slots: crate::entitlements::LinkSlots::default(),
            linking: crate::entitlements::linking::Linking::default(),
            vaulting: crate::entitlements::linking::Vaulting::default(),
            proving: None,
            dev_unlock: false,
            link_memo: std::cell::RefCell::default(),
            ticket_memo: std::cell::RefCell::default(),
            bar_handles: std::cell::RefCell::default(),
            link_wakes: (Instant::now(), 0),
            held: crate::wire::Held::default(),
            studies,
            reaper,
            ended_drafts: std::collections::BTreeSet::new(),
            loop_watch: crate::telemetry::LoopWatch::default(),
        };
        // As `run` seats it before any verb, so a plugin's `Native::hub` answers.
        app.native.seat_plane(app.trading.plane());
        app.seed_desks();
        Rig {
            app,
            feed,
            commands,
            events: lanes.events,
            _runtime: runtime,
            state,
            wakes: None,
        }
    }

    pub fn ask(method: &str, path: &str, body: &Value) -> crate::wire::Request {
        crate::wire::Request {
            method: method.into(),
            path: path.into(),
            body: if body.is_null() {
                Vec::new()
            } else {
                body.to_string().into_bytes()
            },
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    /// `GET path` as the wire answers it: the status and the body.
    pub fn got(rig: &mut Rig, path: &str) -> (u16, Value) {
        let reply = rig
            .app
            .answer_wire(&ask("GET", path, &Value::Null))
            .settled();
        let body = serde_json::from_slice(&reply.body).expect("json");
        (reply.status, body)
    }

    /// The rig's background lane served in order, as the loop serves it,
    /// through the first `kind`; an `Asked` serves the user lane it marks.
    pub fn serve_through(rig: &mut Rig, kind: &str) {
        loop {
            let event = rig
                .events
                .recv_timeout(HANG)
                .unwrap_or_else(|_| panic!("no {kind}"));
            let served = event_kind(&event);
            if served == "Asked" {
                rig.app.serve_users(usize::MAX);
            } else {
                rig.app.user_event(event);
            }
            if served == kind {
                return;
            }
        }
    }

    impl Rig {
        /// The registry replaced by `plugins`, each built on the rig's wake and door.
        pub fn plug(&mut self, plugins: Vec<std::sync::Arc<dyn taji_plugin::Plugin>>) {
            let mut registry = crate::plugin::Registry::default();
            for plugin in plugins {
                registry.add(
                    plugin,
                    &self.app.wake.clone(),
                    Some(&self.app.native.clone()),
                );
            }
            self.app.plugins = std::sync::Arc::new(registry);
            self.app.seed_desks();
        }

        /// The door a plugin's `build` is handed.
        pub fn native(&self) -> std::sync::Arc<crate::native::Native> {
            self.app.native.clone()
        }

        /// The door rebuilt over `desks`, a Desks root the loop keeps nothing
        /// under; before [`Self::plug`].
        pub fn door_at(&mut self, desks: &std::path::Path) {
            self.app.native =
                std::sync::Arc::new(crate::native::Native::new(Some(desks.to_path_buf())));
            self.app.native.seat_plane(self.app.trading.plane());
        }

        /// The loop keeps its Desks under `root`; the door stays as built.
        pub fn keep_at(&mut self, root: &std::path::Path) {
            self.app.desks_root = Some(root.to_path_buf());
        }

        pub fn remove_desk_dir(&mut self, id: DeskId) {
            self.app.remove_desk_dir(id);
        }

        pub fn state(&self) -> &std::path::Path {
            self.state.path()
        }

        /// The Desk's directory, made now if it has none.
        pub fn desk_dir(&mut self, id: DeskId) -> Option<std::path::PathBuf> {
            self.app.desk_dir(id)
        }

        /// What the wire answers, never held.
        pub fn answer(&mut self, request: &crate::wire::Request) -> crate::wire::Reply {
            self.app.answer_wire(request)
        }

        /// `event` as the loop handles it: a request held when the loop would hold it.
        pub fn event(&mut self, event: UserEvent) {
            self.app.user_event(event);
        }

        pub fn changed(&self, path: &str) -> u64 {
            self.app.changed(path)
        }

        /// What `/ws/live` would send a socket the window opens now.
        pub fn live(&self) -> crate::wire::ws::LiveFrames {
            crate::wire::ws::LiveFrames::opened(
                self.app.changes.clone(),
                self.app.small.clone().unwrap_or_default(),
            )
        }

        pub fn trading(&self) -> &crate::trading::TradingState {
            &self.app.trading
        }

        /// The requests held through a flight or a held verb.
        pub fn held(&self) -> usize {
            self.app.held.waiting()
        }

        /// The state dir's rows seated over a quiet hub, `link`'s memo off them.
        pub fn seat(&mut self) {
            let tokio = self.app.tokio_handle.clone();
            let (trading, wakes) =
                crate::trading::TradingState::seated_at(self.state.path(), &tokio);
            self.app.trading = trading;
            self.app.native.seat_plane(self.app.trading.plane());
            self.wakes = Some(wakes);
            self.seat_link(self.state.path());
        }

        /// The flight landed, then what it held answered, as the loop does on
        /// the settling wake.
        pub fn land(&mut self) {
            let tokio = self.app.tokio_handle.clone();
            let wakes = self.wakes.as_ref().expect("a seated rig");
            self.app.trading.land_at(wakes, self.state.path(), &tokio);
            self.app.answer_held();
        }

        /// `link`'s memo seated off `state`'s rows, as a read over that state dir
        /// fills it, so no test reads the process's own state dir for its rows.
        pub fn seat_link(&self, state: &std::path::Path) {
            *self.app.link_memo.borrow_mut() = Some(crate::entitlements::link::skeleton_at(
                state,
                &taji_trading::accounts::read_all(state),
                self.app.plugins.vendors(),
                Vec::new,
            ));
        }
    }
}

/// The priority lane: a user's request is answered between the pipeline's
/// messages, not after them.
#[cfg(test)]
mod lane_tests {
    use super::*;

    fn read_ui() -> crate::wire::Request {
        crate::wire::Request {
            method: "GET".into(),
            path: "/read/ui".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    fn key() -> data::SubscriptionKey {
        data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute)
    }

    pub(super) fn bar(i: i64) -> taji_types::OHLCV {
        taji_types::OHLCV {
            time: 1_600_000_000 + i * 300,
            open: px::from_f64(100.0).unwrap(),
            high: px::from_f64(101.0).unwrap(),
            low: px::from_f64(99.0).unwrap(),
            close: px::from_f64(100.5).unwrap(),
            volume: px::from_f64(1.0).unwrap(),
            ..taji_types::OHLCV::default()
        }
    }

    /// A closed bar for a subscription no pane holds: cheap, never conflated.
    fn closed(i: i64) -> DataMessage {
        DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: Timeframe::FiveMinute,
                bar: bar(i),
                is_closed: true,
            }],
            request_id: 99,
            key: key(),
            provider: taji_alpaca::provider(),
        }
    }

    /// A message whose application logs `tag`, so another thread sees how far
    /// the drain has come.
    fn marker(tag: &str) -> DataMessage {
        DataMessage::Error {
            error: taji_brokerage::ReadError::BadAsk { reason: tag.into() },
            request_id: 99,
            key: key(),
        }
    }

    /// The 400,000-bar load of the pane `request_id` holds: the slow history.
    fn slow(request_id: u64) -> DataMessage {
        DataMessage::AtomicLoad {
            bars: (0..400_000).map(bar).collect(),
            source: data::BarSource::Store,
            request_id,
            key: key(),
        }
    }

    fn seated(request_id: u64) -> app_fixture::Rig {
        seated_on(&[request_id])
    }

    /// One chart pane per subscription in `request_ids`, on AAPL.
    fn seated_on(request_ids: &[u64]) -> app_fixture::Rig {
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut panes = vec![first];
        for _ in 1..request_ids.len() {
            let pane = desks.mint_pane_id();
            desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .expect("a grid")
                .insert_pane_with(pane, |id| {
                    Box::new(taji_chart::ChartPane::new(
                        id,
                        taji_chart::ChartEngine::new(800.0, 600.0),
                        taji_chart::ChartBinding::new(
                            crate::it("equity:AAPL"),
                            Timeframe::FiveMinute,
                        ),
                    ))
                });
            panes.push(pane);
        }
        for (&pane, &request_id) in panes.iter().zip(request_ids) {
            desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .and_then(|grid| grid.chart_pane_mut(pane))
                .expect("the pane")
                .set_pipeline_subscription(Box::new(Seat(request_id)));
        }
        app_fixture::app(desks)
    }

    struct Seat(u64);

    impl taji_chart::PipelineSubscription for Seat {
        fn request_id(&self) -> u64 {
            self.0
        }
    }

    /// Whether the process's log holds a line naming `tag`.
    fn heard(tag: &str) -> bool {
        crate::logged()
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains(tag))
    }

    /// A 50-message burst on `rig`'s feed with a slow history past the
    /// first slice for each of `slows`, the subscriptions' first loads, from
    /// message 30 on every fifth; the tags messages 10 and 49 log.
    fn burst(rig: &app_fixture::Rig, slows: &[u64]) -> (String, String) {
        let tag = format!("lane-burst-{:?}", Instant::now());
        let (tenth, last) = (format!("{tag}-10"), format!("{tag}-49"));
        for i in 1..=50 {
            let at = (i as usize)
                .checked_sub(30)
                .filter(|n| n % 5 == 0)
                .map(|n| n / 5);
            let msg = match (i, at.and_then(|n| slows.get(n))) {
                (10, _) => marker(&tenth),
                (49, _) => marker(&last),
                (_, Some(&request_id)) => slow(request_id),
                _ => closed(i),
            };
            rig.feed.send(msg).expect("the feed");
        }
        (tenth, last)
    }

    /// The messages the in-process chart has nothing to draw from are
    /// dropped without a warning: none is an unrouted variant.
    #[test]
    fn a_message_the_chart_ignores_logs_no_unhandled_variant() {
        crate::logged();
        let mut rig = seated(7);
        let tag = format!("ignored-{:?}", Instant::now());
        let (request_id, key) = (7, key());
        for msg in [
            DataMessage::LivenessUpdate {
                state: taji_types::LivenessState::Live,
                delay_s: None,
                last_event_wall_secs: -1,
                session: taji_types::Session::Open,
                request_id,
                key: key.clone(),
            },
            DataMessage::Gaps {
                gaps: Vec::new(),
                request_id,
                key: key.clone(),
            },
            DataMessage::Segments {
                segments: Vec::new(),
                request_id,
                key: key.clone(),
            },
            DataMessage::Partial {
                partial: false,
                request_id,
                key: key.clone(),
            },
            DataMessage::PrevClose {
                prev_close: None,
                request_id,
                key,
            },
            DataMessage::Rows {
                request_id,
                rows: Vec::new(),
            },
            marker(&tag),
        ] {
            rig.feed.send(msg).expect("the feed");
        }
        while !heard(&tag) {
            assert!(rig.app.pass(&rig.events).is_none());
        }
        assert!(
            !heard("unhandled DataMessage"),
            "a known variant fell to the wildcard"
        );
    }

    /// A read posted once message 10 is applied is answered by the next
    /// pass, with the burst still ahead: a slow history every fifth message
    /// from 30 ends each turn, so message 49 is three passes off.
    #[test]
    fn a_verb_posted_mid_burst_answers_before_the_burst_ends() {
        crate::logged();
        let slows = [7, 8, 9, 10];
        let mut rig = seated_on(&slows);
        let (tenth, last) = burst(&rig, &slows);
        while !heard(&tenth) {
            assert!(rig.app.pass(&rig.events).is_none());
        }
        assert!(!heard(&last), "the burst ended before the read was posted");
        let answer = post_read(&rig);
        assert!(rig.app.pass(&rig.events).is_none());
        assert_eq!(answer.try_recv().expect("answered in one pass").status, 200);
        assert!(!heard(&last), "the read waited out the burst");
    }

    /// Through the wire's own door ([`ask_loop`] behind [`crate::wire::serve`])
    /// a request rides the user lane: one pass answers it past twice a pass's
    /// background burst queued ahead of it.
    #[test]
    fn a_wire_request_rides_the_user_lane_past_a_background_burst() {
        use std::io::{Read, Write};
        let mut rig = seated(7);
        for i in 0..20 {
            rig.feed.send(closed(i)).expect("the feed");
        }
        for _ in 0..2 * BACKGROUND_BURST {
            rig.app
                .wake
                .send_event(UserEvent::PipelineReady)
                .expect("the loop");
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let addr = listener.local_addr().expect("the port it took");
        let state = std::path::PathBuf::from("/nonexistent/taji-lane-tests");
        let (wake, runtime) = (rig.app.wake.clone(), rig.app.tokio_handle.clone());
        crate::wire::serve(
            listener,
            crate::wire::Tokens::fixed("lane-token", "lane-agent", "lane-page", "lane-sheet"),
            state.clone(),
            std::sync::Arc::new(crate::plugin::Registry::default()),
            || false,
            move |request| ask_loop(&wake, request),
            |_, _| {},
            rig.app.changes.clone(),
            crate::wire::events::Events::new(rig.app.changes.clone()),
            crate::wire::ws::Carried::default(),
            std::sync::Arc::new(crate::wire::agents::Agents::boot(&state)),
            data::Subscriber::none(),
            crate::views::Host::new(
                Vec::new,
                crate::views::tests::unlinked(),
                crate::wire::ws::Stamper::booted(),
                runtime.clone(),
            ),
            runtime,
        );
        let (status, heard) = mpsc::channel();
        std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(addr).expect("the wire accepts");
            stream
                .write_all(
                    b"GET /read/ui HTTP/1.1\r\nHost: localhost\r\nx-taji-token: lane-token\r\n\r\n",
                )
                .expect("the request goes out");
            let mut raw = String::new();
            let _ = stream.read_to_string(&mut raw);
            let _ = status.send(raw.get(9..12).map(str::to_string));
        });
        // Sent on the user lane beside the events' boot read of the link (it
        // blocks on its answer, so no third); misrouted it never is, and the
        // one pass below leaves it behind the burst.
        taji_types::testing::until("both requests sent", || rig.app.wake.users_sent() == 2);
        assert!(rig.app.pass(&rig.events).is_none());
        let status = heard.recv_timeout(app_fixture::HANG);
        assert_eq!(status.ok().flatten().as_deref(), Some("200"));
    }

    /// A read posted on the user lane; its answer's receiver.
    fn post_read(rig: &app_fixture::Rig) -> mpsc::Receiver<crate::wire::Reply> {
        let (reply, answer) = mpsc::sync_channel(1);
        rig.app
            .wake
            .send_event(UserEvent::Wire {
                request: read_ui(),
                reply,
            })
            .expect("the loop");
        answer
    }

    /// A turn serves a waiting read where a slice of cheap messages ends.
    #[test]
    fn a_turn_serves_a_waiting_read_after_a_slice_of_messages() {
        let mut rig = seated(7);
        let answer = post_read(&rig);
        for i in 0..2 * SLICE_MSGS as i64 {
            rig.feed.send(closed(i)).expect("the feed");
        }
        rig.app.turn();
        assert!(answer.try_recv().is_ok(), "answered inside the turn");
        assert!(!rig.app.users_pending());
    }

    /// A turn serves a waiting read right after a history, however few
    /// messages it has applied.
    #[test]
    fn a_turn_serves_a_waiting_read_after_a_history() {
        let mut rig = seated(7);
        let answer = post_read(&rig);
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: (0..10).map(bar).collect(),
                source: data::BarSource::Store,
                request_id: 7,
                key: key(),
            })
            .expect("the feed");
        rig.feed.send(closed(20)).expect("the feed");
        rig.app.turn();
        assert!(answer.try_recv().is_ok(), "answered inside the turn");
    }

    /// A bar that rolls over inside one turn's intake: its forming ticks
    /// conflate to the newest, its close is applied, and the next bar's
    /// forming ticks conflate to theirs, on the pane's own chart engine.
    #[test]
    fn a_bar_burst_for_one_key_is_conflated_to_its_newest() {
        crate::logged();
        let mut rig = seated(7);
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: (0..10).map(bar).collect(),
                source: data::BarSource::Store,
                request_id: 7,
                key: key(),
            })
            .expect("the feed");
        // The load's turn stays under a budget it cannot reach: an over-budget
        // turn here would take the one warn the measured turn below must log.
        telemetry::set_frame(Some(Duration::from_secs(60)));
        rig.app.turn();
        telemetry::set_frame(None);
        let tick = |i: i64, close: f64, is_closed: bool| DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: Timeframe::FiveMinute,
                bar: taji_types::OHLCV {
                    close: px::from_f64(close).unwrap(),
                    ..bar(i)
                },
                is_closed,
            }],
            request_id: 7,
            key: key(),
            provider: taji_alpaca::provider(),
        };
        for (i, close, is_closed) in [
            (10, 100.6, false),
            (10, 100.7, false),
            (10, 100.8, false),
            (10, 100.9, true),
            (11, 100.2, false),
            (11, 100.3, false),
            (11, 100.4, false),
        ] {
            rig.feed.send(tick(i, close, is_closed)).expect("the feed");
        }
        let lines = || {
            crate::logged()
                .lock()
                .unwrap()
                .iter()
                .filter(|line| line.starts_with("turn ") && line.contains(" conflated=4 "))
                .count()
        };
        let before = lines();
        // Any turn is over a zero budget, so its line is logged.
        telemetry::set_frame(Some(Duration::ZERO));
        rig.app.turn();
        telemetry::set_frame(None);
        assert_eq!(lines(), before + 1, "four ticks conflated at intake");
        // How many of the three a turn applies is TURN_BUDGET's, on the wall clock.
        while !rig.app.backlog.is_empty() {
            rig.app.turn();
        }

        let grid = rig
            .app
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid());
        let pane = recipients(grid, Some(7)).first().copied();
        let engine = chart_engine_ref(grid, pane).expect("the pane's engine");
        let closes: Vec<f64> = engine.bars()[9..]
            .iter()
            .map(|bar| px::to_f64(bar.close))
            .collect();
        assert_eq!(closes, [100.5, 100.9, 100.4]);
    }

    #[test]
    fn a_slice_ends_after_a_history_sixteen_messages_or_four_ms() {
        assert!(!slice_ends(false, 1, Duration::ZERO));
        assert!(slice_ends(true, 1, Duration::ZERO));
        assert!(!slice_ends(
            false,
            SLICE_MSGS - 1,
            SLICE - Duration::from_micros(1)
        ));
        assert!(slice_ends(false, SLICE_MSGS, Duration::ZERO));
        assert!(slice_ends(false, 1, SLICE));
    }

    #[test]
    fn the_boot_line_names_the_build() {
        let line = boot_line(42, Some("debug"));
        for part in [
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            "pid=42",
            "RUST_LOG=debug",
        ] {
            assert!(line.contains(part), "{line:?} lacks {part:?}");
        }
        assert!(boot_line(1, None).contains("RUST_LOG=<unset>"));
    }

    /// Messages the pipeline routes to the kernel's loop that no pane takes
    /// (the wire's and the tree's own handles read them) are dropped without a
    /// warning: a clean boot logs none.
    #[test]
    fn a_routed_message_no_pane_takes_is_dropped_quietly() {
        crate::logged();
        let mut rig = seated(7);
        let (request_id, key) = (99, key());
        for msg in [
            DataMessage::Rows {
                request_id,
                rows: Vec::new(),
            },
            DataMessage::LivenessUpdate {
                state: taji_types::LivenessState::Live,
                delay_s: None,
                last_event_wall_secs: 0,
                session: taji_types::Session::Closed,
                request_id,
                key: key.clone(),
            },
            DataMessage::Gaps {
                gaps: Vec::new(),
                request_id,
                key: key.clone(),
            },
            DataMessage::Segments {
                segments: Vec::new(),
                request_id,
                key: key.clone(),
            },
            DataMessage::Partial {
                partial: true,
                request_id,
                key: key.clone(),
            },
            DataMessage::PrevClose {
                prev_close: None,
                request_id,
                key: key.clone(),
            },
        ] {
            rig.app.apply_message(msg);
        }
        assert!(!heard("unhandled DataMessage"));
    }

    #[test]
    fn the_loop_sleeps_to_its_deadline_only_with_no_backlog() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(3);
        assert_eq!(
            deadline_of(now + Duration::from_secs(5), now, false),
            Duration::ZERO
        );
        assert_eq!(deadline_of(soon, now, false), Duration::ZERO);
        assert_eq!(
            deadline_of(now + Duration::from_secs(5), now, true),
            IDLE_WAIT
        );
        assert_eq!(deadline_of(soon, now, true), Duration::from_millis(3));
        assert_eq!(deadline_of(now, soon, true), Duration::ZERO);
    }

    /// A message carried from a turn's budget is taken by the next pass at
    /// once, with nothing posted to wake it.
    #[test]
    fn a_pass_over_a_carried_backlog_does_not_sleep() {
        let mut rig = seated(7);
        rig.app.backlog.push_back(closed(1));
        assert_eq!(rig.app.wait(), Duration::ZERO);
        assert!(rig.app.pass(&rig.events).is_none());
        assert!(rig.app.backlog.is_empty());
    }

    /// A read whose marker an earlier pass took is served by the next one at
    /// once.
    #[test]
    fn a_read_with_its_marker_taken_is_served_without_a_sleep() {
        let mut rig = seated(7);
        let answer = post_read(&rig);
        assert!(matches!(rig.events.try_recv(), Ok(UserEvent::Asked)));
        assert_eq!(rig.app.wait(), Duration::ZERO);
        assert!(rig.app.pass(&rig.events).is_none());
        assert_eq!(answer.try_recv().expect("answered").status, 200);
    }

    /// Run by [`Acts`] on the loop's thread, as the background event it is.
    struct Act(Box<dyn Fn() + Send>);

    /// A plugin whose every event is an [`Act`].
    struct Acts;

    impl taji_plugin::Plugin for Acts {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse("id = \"acts\"\nname = \"Acts\"\nversion = \"0.1.0\"\n")
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
        fn on_event(&self, event: &dyn std::any::Any, _: &mut taji_plugin::Emit) {
            (event.downcast_ref::<Act>().expect("an act").0)();
        }
    }

    /// A click posted while a background event runs is answered before the
    /// next one, not after the burst.
    #[test]
    fn a_click_mid_burst_is_answered_before_the_next_background_event() {
        let mut rig = seated(7);
        rig.plug(vec![std::sync::Arc::new(Acts)]);
        let acts = crate::plugin::tests::slot(&rig.app.plugins, "acts");
        let act = |run: Box<dyn Fn() + Send>| {
            let event = crate::plugin::Event(Box::new(Act(run)));
            (rig.app.wake)
                .send_event(UserEvent::Plugin(acts, event))
                .expect("the loop");
        };
        let (wake, (reply, answer)) = (rig.app.wake.clone(), mpsc::sync_channel(1));
        let (seen, order) = mpsc::channel();
        act(Box::new(|| {}));
        act(Box::new(move || {
            let (request, reply) = (read_ui(), reply.clone());
            wake.send_event(UserEvent::Wire { request, reply })
                .expect("the loop");
        }));
        act(Box::new(move || {
            seen.send(answer.try_recv().map(|reply| reply.status))
                .expect("heard");
        }));
        assert!(rig.app.pass(&rig.events).is_none());
        assert_eq!(order.try_recv(), Ok(Ok(200)));
    }

    /// A turn serves a burst of clicks before each of its reconcile, its poll
    /// and its persist.
    #[test]
    fn a_turn_serves_clicks_before_its_reconcile_its_poll_and_its_persist() {
        let mut rig = seated(7);
        let answers: Vec<_> = (0..3 * USER_BURST).map(|_| post_read(&rig)).collect();
        rig.app.last_poll = Instant::now()
            .checked_sub(crate::persist_capture::POLL_INTERVAL)
            .expect("a clock past the interval");
        rig.app.turn();
        let answered = answers.iter().filter(|a| a.try_recv().is_ok()).count();
        assert_eq!(answered, 3 * USER_BURST);
    }

    /// At the default log level a pass writes a line for the event and for
    /// each step of its turn that held the loop, by name.
    #[test]
    fn a_pass_names_the_event_and_the_poll_step_that_held_the_loop() {
        crate::logged();
        let mut rig = seated(7);
        let path = format!("/read/held-{}", std::process::id());
        let (reply, _answer) = mpsc::sync_channel(1);
        let request = crate::wire::Request {
            path: format!("{path}?q=1"),
            ..read_ui()
        };
        (rig.app.wake)
            .send_event(UserEvent::Wire { request, reply })
            .expect("the loop");
        rig.app.last_poll = Instant::now()
            .checked_sub(crate::persist_capture::POLL_INTERVAL)
            .expect("a clock past the interval");
        assert!(!telemetry::timing_on(), "the default level");
        // Any step is a hold over a zero threshold.
        telemetry::set_hold(Some(Duration::ZERO));
        assert!(rig.app.pass(&rig.events).is_none());
        telemetry::set_hold(None);
        assert!(heard(&format!(" ms by Wire {path}, the worst of 1")));
        assert!(heard(" ms by recorder, the worst of "));
    }

    /// A drain past its budget carries the rest, and the turns after take it.
    #[test]
    fn a_drain_past_its_budget_carries_the_rest() {
        let mut rig = seated(7);
        rig.feed.send(slow(7)).expect("the feed");
        for i in 0..5 {
            rig.feed.send(closed(i)).expect("the feed");
        }
        rig.app.turn();
        assert_eq!(rig.app.backlog.len(), 5, "the load spent the budget");
        // How many a turn applies is TURN_BUDGET's, on a loaded wall clock: one at least.
        while !rig.app.backlog.is_empty() {
            let carried = rig.app.backlog.len();
            rig.app.turn();
            assert!(rig.app.backlog.len() < carried, "a turn takes one at least");
        }
    }

    /// A restored chart is `loading` until its first load answers, and one
    /// that answers with no bars leaves it drawing the live bars that follow.
    #[test]
    fn a_restored_chart_is_loading_until_its_first_load_answers() {
        let (mut rig, [desk, _], _root) = restored_pair();
        let loading = |rig: &app_fixture::Rig| {
            let tree = rig.app.tree_of(desk).expect("a tree");
            tree.read(&format!("desk/{desk}/chart/view"))
                .expect("the view")["loading"]
                .clone()
        };
        let chart = |rig: &app_fixture::Rig| {
            let grid = rig.app.desks.active().and_then(|d| d.layout.as_grid());
            let chart = grid.and_then(|g| g.panes_iter().find_map(|(id, _)| g.chart_pane(id)));
            let chart = chart.expect("the chart");
            (chart.pipeline_request_id(), chart.engine_ref().bars().len())
        };
        assert_eq!(loading(&rig), true, "its first load asked");
        let request_id = chart(&rig).0.expect("subscribed");
        rig.app.apply_message(DataMessage::AtomicLoad {
            bars: Vec::new(),
            source: data::BarSource::Store,
            request_id,
            key: key(),
        });
        assert_eq!(loading(&rig), false, "answered");
        rig.app.apply_message(DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: Timeframe::FiveMinute,
                bar: bar(1),
                is_closed: true,
            }],
            request_id,
            key: key(),
            provider: taji_alpaca::provider(),
        });
        assert_eq!(chart(&rig).1, 1, "the live bar drew");
    }

    /// A chart pane on `symbol` added to `desk`'s grid.
    fn chart_on(desks: &mut Desks, desk: DeskId, symbol: &str) {
        let pane = desks.mint_pane_id();
        let grid = (desks.get_mut(desk))
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(pane, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it(symbol), Timeframe::FiveMinute),
            ))
        });
        grid.set_workspace_layout(taji_pane_layout::Tree::single(pane))
            .expect("the one pane is the root");
    }

    /// An AAPL Desk and an MSFT one kept and restored as a boot does, the
    /// first active: the rig and the two Desks' ids.
    fn restored_pair() -> (app_fixture::Rig, [DeskId; 2], tempfile::TempDir) {
        let (mut desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let first = desks.active_id().expect("a Desk");
        let second = desks.add(taji_pane_layout::Desk::new(
            taji_pane_layout::PaneLayout::create(),
        ));
        chart_on(&mut desks, second, "equity:MSFT");
        let mut kept = app_fixture::app(desks);
        let root = tempfile::tempdir().expect("a desks root");
        kept.app.desks_root = Some(root.path().to_path_buf());
        assert!(
            kept.app
                .persist_step(kept.app.last_persist + crate::persist_capture::PERSIST_INTERVAL)
        );
        let mut rig = app_fixture::app(Desks::empty());
        rig.app.restore_desks(
            crate::desks_dir::load(root.path()),
            Some(first),
            800.0,
            600.0,
        );
        (rig, [first, second], root)
    }

    /// Whether `desk`'s only chart holds a subscription.
    fn subscribed(rig: &app_fixture::Rig, desk: DeskId) -> bool {
        let row = rig.app.desks.all().iter().find(|row| row.id == desk);
        let grid = row.and_then(|row| row.layout.as_grid()).expect("a grid");
        let charts: Vec<_> = grid
            .panes_iter()
            .filter_map(|(_, pane)| pane.as_any().downcast_ref::<taji_chart::ChartPane>())
            .collect();
        assert_eq!(charts.len(), 1, "one chart on the Desk");
        charts[0].pipeline_request_id().is_some()
    }

    /// Only the active Desk's messages are applied, so only its panes hold
    /// a subscription: a restore opens none on the others, and a switch moves
    /// the one set from the Desk left to the Desk reached.
    #[test]
    fn only_the_active_desks_panes_hold_a_subscription() {
        use crate::wire::AppVerb;
        let (mut rig, [first, second], _root) = restored_pair();
        assert!(subscribed(&rig, first), "the active Desk's chart");
        assert!(!subscribed(&rig, second), "restored inactive");
        rig.app
            .wire_verb(AppVerb::Switch { desk: second })
            .expect("a held Desk");
        assert!(subscribed(&rig, second), "switched to");
        assert!(!subscribed(&rig, first), "switched from");
    }

    /// A Desk not active reads no history, so its panes are not loading
    /// until a switch makes it active.
    #[test]
    fn a_pane_on_a_desk_not_active_is_loading_once_switched_to() {
        let (mut rig, [_, second], _root) = restored_pair();
        let loading = |rig: &app_fixture::Rig| {
            let tree = rig.app.tree_of(second).expect("a tree");
            tree.read(&format!("desk/{second}/chart/view"))
                .expect("the view")["loading"]
                .clone()
        };
        assert_eq!(loading(&rig), false, "not active");
        rig.app
            .wire_verb(crate::wire::AppVerb::Switch { desk: second })
            .expect("a held Desk");
        assert_eq!(loading(&rig), true, "active, its first load asked");
    }

    /// A signal reaches the loop as the quit `ui/quit` takes, so `stop` runs.
    #[test]
    fn a_signal_posts_the_quit_the_loop_ends_on() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        assert!(!rig.app.quit_requested);
        rig.app.user_event(UserEvent::Signaled);
        assert!(rig.app.quit_requested);
    }

    /// A state dir lock that errors ends the boot, as another Taji's does not
    /// but with its own code: no single-instance protection to boot on.
    #[test]
    fn a_state_dir_lock_that_errors_ends_the_boot() {
        let dir = std::path::Path::new("/state");
        assert_eq!(lock_refusal(&Ok(Some(())), dir), None);
        let owned = lock_refusal::<()>(&Ok(None), dir).expect("another Taji's");
        assert_eq!(owned.0, 0);
        let broken = std::io::Error::other("locks unsupported");
        let (code, why) = lock_refusal::<()>(&Err(broken), dir).expect("an error");
        assert_eq!(code, 1);
        assert!(why.contains("locks unsupported"), "{why}");
        let full = std::io::ErrorKind::StorageFull.into();
        assert_eq!(
            lock_refusal::<()>(&Err(full), dir),
            Some((1, taji_trading::hub::store::disk_full(dir)))
        );
    }

    /// A kernel with a package identity would keep its state in the package's
    /// private store; one with none, or one that cannot say, boots.
    #[test]
    fn a_kernel_with_a_package_identity_refuses_to_boot() {
        assert_eq!(package_refusal(None), None);
        let why = package_refusal(Some("Claude_1.0_x64__abc")).expect("a packaged kernel");
        assert!(
            why.contains("Claude_1.0_x64__abc") && why.contains("taji ui"),
            "{why}"
        );
    }

    /// A kernel refuses to boot on a state dir stamped by a newer major.minor,
    /// a release's or a prerelease's, and leaves the newer stamp intact; any
    /// other state dir, a later patch's among them, is stamped with the
    /// kernel's own version.
    #[test]
    fn a_state_dir_stamped_newer_refuses_to_boot() {
        let dir = tempfile::tempdir().expect("state dir");
        let version_file = dir.path().join("version");

        // Fresh state dir gets stamped with the booting kernel's version.
        state_version_gate(dir.path(), "0.1.0").expect("fresh dir boots");
        assert_eq!(
            std::fs::read_to_string(&version_file)
                .expect("version written")
                .trim(),
            "0.1.0"
        );

        // Same version boots cleanly.
        state_version_gate(dir.path(), "0.1.0").expect("same version boots");

        // Upgrade from older version updates the stamp (including numeric 0.9 -> 0.10).
        state_version_gate(dir.path(), "0.9.0").expect("upgrade to 0.9.0 boots");
        assert_eq!(
            std::fs::read_to_string(&version_file).unwrap().trim(),
            "0.9.0"
        );
        state_version_gate(dir.path(), "0.10.0").expect("upgrade to 0.10.0 boots");
        assert_eq!(
            std::fs::read_to_string(&version_file).unwrap().trim(),
            "0.10.0"
        );

        // A patch release rolls back, and a prerelease is its major.minor.
        for (stamped, booting) in [
            ("0.5.1", "0.5.0"),
            ("0.6.0-rc.1", "0.6.0"),
            ("0.6.0", "0.6.0-rc.2"),
            ("0.5.9", "0.6.0-rc.1"),
        ] {
            std::fs::write(&version_file, format!("{stamped}\n")).unwrap();
            state_version_gate(dir.path(), booting)
                .unwrap_or_else(|why| panic!("{booting} on {stamped}: {why}"));
            assert_eq!(
                std::fs::read_to_string(&version_file).unwrap().trim(),
                booting
            );
        }

        // Downgrade onto a newer state dir is refused and leaves the stamp intact.
        for (stamped, booting) in [
            ("0.10.0", "0.9.0"),
            ("0.2.0", "0.1.0"),
            ("1.0.0", "0.9.9"),
            ("0.6.0-rc.1", "0.5.9"),
        ] {
            std::fs::write(&version_file, format!("{stamped}\n")).unwrap();
            let why = state_version_gate(dir.path(), booting)
                .expect_err(&format!("booting {booting} on {stamped} must be refused"));
            assert!(
                why.contains(&format!("{stamped}, which is newer")) && why.contains(booting),
                "refusal should name both versions: {why}"
            );
            assert_eq!(
                std::fs::read_to_string(&version_file).unwrap().trim(),
                stamped,
                "refused boot must not overwrite newer version stamp"
            );
        }

        // An unreadable stamp is refused without overwriting it, saying when it can go.
        for unread in [&b"corrupt\n"[..], b"", b"\xff\xfe"] {
            std::fs::write(&version_file, unread).unwrap();
            let why =
                state_version_gate(dir.path(), "0.1.0").expect_err("unreadable stamp refused");
            assert_eq!(
                why,
                format!(
                    "taji: {} does not read as a version, so Taji 0.1.0 won't start on this \
                     folder: delete that file if this is the newest Taji that has used the folder",
                    version_file.display()
                )
            );
            assert_eq!(std::fs::read(&version_file).unwrap(), unread);
        }
    }

    /// A Desk whose `desk.json` does not read stays on disk as it is, and a
    /// note on the Desk that opens names the file, once however many starts.
    #[test]
    fn a_desk_that_does_not_read_is_left_and_a_note_names_it() {
        let (mut kept, root, due) = persisting();
        assert!(kept.app.persist_step(due));
        crate::behind::flush();
        let loaded = crate::desks_dir::load(root.path());
        let unread = loaded[2].0.join(crate::desks_dir::DESK_JSON);
        std::fs::write(&unread, "{\"id\":").unwrap();
        for _ in 0..2 {
            let mut rig = app_fixture::app(Desks::empty());
            rig.app.desks_root = Some(root.path().to_path_buf());
            rig.app.loaded_desks = crate::desks_dir::load(root.path());
            assert_eq!(rig.app.loaded_desks.len(), 2);
            rig.app.start();
            let told: Vec<_> = (rig.app.desks.all().iter())
                .flat_map(|desk| &desk.notes)
                .filter(|note| note.text.contains(&unread.display().to_string()))
                .collect();
            assert_eq!(told.len(), 1, "{told:?}");
            rig.app
                .persist_step(rig.app.last_persist + crate::persist_capture::PERSIST_INTERVAL);
        }
        assert_eq!(std::fs::read_to_string(&unread).unwrap(), "{\"id\":");
    }

    /// A closed pane's undo history and a deleted Desk's go with them.
    #[test]
    fn closing_a_pane_and_deleting_a_desk_drop_their_undo_history() {
        let (desks, panes) = crate::tree::tests::desk_of_charts(2, 5);
        let mut rig = app_fixture::app(desks);
        let desk = rig.app.desks.active_id().expect("a Desk");
        for pane in &panes {
            rig.app.pane_edits.insert((desk, *pane), Default::default());
        }
        rig.app
            .undo_framed
            .borrow_mut()
            .insert(desk.to_string(), (panes[1], None, None));
        assert!(rig.app.close_pane_by_id(panes[0]));
        assert!(!rig.app.pane_edits.contains_key(&(desk, panes[0])));
        assert!(rig.app.pane_edits.contains_key(&(desk, panes[1])));
        rig.app.delete_desk(desk).expect("deleted");
        assert!(rig.app.pane_edits.is_empty());
        assert!(rig.app.undo_framed.borrow().is_empty());
    }

    /// Three Desks under one desks root, the persist pass due.
    fn persisting() -> (app_fixture::Rig, tempfile::TempDir, Instant) {
        let (mut desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        for _ in 0..2 {
            desks.add(taji_pane_layout::Desk::new(
                taji_pane_layout::PaneLayout::create(),
            ));
        }
        let mut rig = app_fixture::app(desks);
        let root = tempfile::tempdir().expect("a desks root");
        rig.app.desks_root = Some(root.path().to_path_buf());
        let due = rig.app.last_persist + crate::persist_capture::PERSIST_INTERVAL;
        (rig, root, due)
    }

    fn asked(app: &App, n: usize) {
        app.asked.store(n, std::sync::atomic::Ordering::SeqCst);
    }

    /// A Desk holds a bounded number of notes of bounded size, newest kept:
    /// every persist pass copies them all.
    #[test]
    fn a_desks_notes_are_bounded_in_count_and_size() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _due) = persisting();
        let desk = rig.app.desks.active_id().expect("a Desk");
        let mut note = |text: String| {
            rig.app
                .wire_verb(AppVerb::Note {
                    desk,
                    author: "agent".to_string(),
                    text,
                })
                .expect("a note");
        };
        for n in 0..1_005 {
            note(n.to_string());
        }
        note("x".repeat(70 * 1024));
        let notes = &rig.app.desks.get_mut(desk).expect("the Desk").notes;
        assert!(
            notes.len() <= crate::desks_dir::MAX_NOTES,
            "{} notes",
            notes.len()
        );
        assert_eq!(notes[notes.len() - 2].text, "1004", "the newest are kept");
        let last = notes.last().expect("a note");
        assert!(
            last.text.len() <= crate::desks_dir::MAX_NOTE,
            "{} bytes",
            last.text.len()
        );
    }

    /// While a user event waits a pass writes one Desk a turn.
    #[test]
    fn a_waiting_user_event_holds_the_persist_pass_to_one_desk_a_turn() {
        let (mut rig, _root, due) = persisting();
        asked(&rig.app, 1);
        assert!(rig.app.persist_step(due));
        assert_eq!(rig.app.last_persisted_desks.len(), 1);
        assert_eq!(rig.app.persist_pending.len(), 2);
        assert!(rig.app.persist_step(due + Duration::from_millis(1)));
        assert_eq!(rig.app.last_persisted_desks.len(), 2);
    }

    /// With none waiting a pass writes every Desk at once.
    #[test]
    fn with_no_user_event_waiting_a_pass_writes_every_desk() {
        let (mut rig, _root, due) = persisting();
        assert!(rig.app.persist_step(due));
        assert_eq!(rig.app.last_persisted_desks.len(), 3);
        assert!(rig.app.persist_pending.is_empty());
        assert!(!rig.app.persist_step(due), "not due again yet");
    }

    /// A user lane that never empties holds a pass no longer than its ceiling.
    #[test]
    fn a_pass_twice_overdue_writes_every_desk_left() {
        let (mut rig, _root, due) = persisting();
        asked(&rig.app, 1);
        assert!(rig.app.persist_step(due));
        assert_eq!(rig.app.last_persisted_desks.len(), 1);
        assert!(rig.app.persist_step(rig.app.last_persist + PERSIST_CEILING));
        assert_eq!(rig.app.last_persisted_desks.len(), 3);
        assert!(rig.app.persist_pending.is_empty());
    }

    /// The quit flush writes every Desk, whatever a pass has left queued or
    /// already written.
    #[test]
    fn the_quit_flush_writes_every_desk_past_the_queue() {
        let (mut rig, root, due) = persisting();
        asked(&rig.app, 1);
        assert!(rig.app.persist_step(due));
        let first = rig.app.desks.all()[0].id;
        assert!(rig.app.last_persisted_desks.contains_key(&first));
        rig.app.desks.get_mut(first).expect("the desk").name = Some("renamed".into());
        rig.app.persist_quit_flush();
        assert_eq!(rig.app.last_persisted_desks.len(), 3);
        crate::behind::flush();
        let path = rig.app.native.desk_dir(first).expect("its directory");
        assert!(path.starts_with(root.path()));
        let meta = std::fs::read_to_string(path.join("desk.json")).expect("desk.json");
        assert!(meta.contains("renamed"), "{meta}");
    }

    /// The `ui/settings` frames sent since the last call.
    fn settings_frames(
        heard: &mut tokio::sync::broadcast::Receiver<crate::wire::ws::Stamped>,
    ) -> usize {
        std::iter::from_fn(|| heard.try_recv().ok())
            .filter(|crate::wire::ws::Stamped(_, event)| {
                matches!(event, taji_trading::ModelEvent::Changed { path } if path == "ui/settings")
            })
            .count()
    }

    /// A verb that moves a kept global keeps it, its `ui/settings` framed,
    /// before it answers: a wire verb after it counts that frame in its `seq`,
    /// not one the next persist pass sends whenever it runs.
    #[test]
    fn a_switch_keeps_the_active_desk_before_it_answers() {
        let (mut rig, _root, _due) = persisting();
        let mut heard = rig.app.changes.subscribe();
        let second = rig.app.desks.all()[1].id;
        rig.app
            .wire_verb(crate::wire::AppVerb::Switch { desk: second })
            .expect("switched");
        assert_eq!(settings_frames(&mut heard), 1, "kept as it switched");
        let kept = crate::wire::settings::Settings::load(rig.state.path());
        let plan = crate::restore_plan::RestorePlan::from_settings(&kept);
        assert_eq!(plan.active_id(), Some(second));
    }

    /// The active Desk and the zone are kept in the settings, one push a pass,
    /// and the next launch's restore plan reads them back.
    #[test]
    fn the_active_desk_and_zone_outlive_a_relaunch_in_settings() {
        let (mut rig, _root, due) = persisting();
        let mut heard = rig.app.changes.subscribe();
        let second = rig.app.desks.all()[1].id;
        rig.app.desks.set_active(second).expect("a held Desk");
        rig.app.display_tz = jiff::tz::TimeZone::get("Europe/London").unwrap();
        assert!(rig.app.persist_step(due));
        assert_eq!(
            settings_frames(&mut heard),
            1,
            "one push per pass, three keys kept"
        );
        rig.app.persist_kv();
        assert_eq!(settings_frames(&mut heard), 0, "idle keeps nothing");

        let relaunch = crate::wire::settings::Settings::load(rig.state.path());
        let plan = crate::restore_plan::RestorePlan::from_settings(&relaunch);
        assert_eq!(plan.active_id(), Some(second));
        assert_eq!(
            plan.display_tz(),
            Some(jiff::tz::TimeZone::get("Europe/London").unwrap())
        );
    }

    /// `desks/order` and `layouts/order` set what the lists read and the next
    /// launch's plan reads the desks' order back; a set that is not each id once
    /// is refused and moves nothing.
    #[test]
    fn the_order_verbs_reorder_and_a_wrong_set_moves_nothing() {
        use crate::wire::AppVerb;
        let (mut rig, _root, due) = persisting();
        let held: Vec<DeskId> = rig.app.desks.all().iter().map(|desk| desk.id).collect();
        let order =
            |app: &App| -> Vec<DeskId> { app.desks.all().iter().map(|desk| desk.id).collect() };
        let flipped = vec![held[2], held[0], held[1]];

        for wrong in [
            vec![held[0], held[1]],
            vec![held[0], held[0], held[1]],
            vec![held[0], held[1], held[2], held[2]],
            vec![held[0], held[1], DeskId::new()],
        ] {
            let refused = rig
                .app
                .wire_verb(AppVerb::DeskOrder { ids: wrong })
                .expect_err("not the set");
            assert_eq!(refused.status, 400);
            assert_eq!(order(&rig.app), held);
        }
        rig.app
            .wire_verb(AppVerb::DeskOrder {
                ids: flipped.clone(),
            })
            .expect("the set");
        assert_eq!(order(&rig.app), flipped);

        assert!(rig.app.persist_step(due));
        let relaunch = crate::wire::settings::Settings::load(rig.state.path());
        let plan = crate::restore_plan::RestorePlan::from_settings(&relaunch);
        let kept = plan.kv[crate::restore_plan::KV_DESK_ORDER]
            .split(',')
            .map(str::to_string)
            .collect::<Vec<_>>();
        assert_eq!(
            kept,
            flipped.iter().map(ToString::to_string).collect::<Vec<_>>()
        );

        let desk = held[0];
        let strip = |app: &App| -> Vec<u32> {
            app.desks
                .all()
                .iter()
                .find(|row| row.id == desk)
                .expect("the desk")
                .layouts
                .iter()
                .map(|slot| slot.id)
                .collect()
        };
        let first = strip(&rig.app)[0];
        rig.app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("a second layout");
        let both = strip(&rig.app);
        assert_eq!(both.len(), 2);
        for wrong in [vec![first], vec![first, first], vec![first, 99]] {
            let refused = rig
                .app
                .wire_verb(AppVerb::LayoutOrder { desk, ids: wrong })
                .expect_err("not the set");
            assert_eq!(refused.status, 400);
            assert_eq!(strip(&rig.app), both);
        }
        rig.app
            .wire_verb(AppVerb::LayoutOrder {
                desk,
                ids: vec![both[1], both[0]],
            })
            .expect("the set");
        assert_eq!(strip(&rig.app), [both[1], both[0]]);
    }

    /// `move_pane {layout}` lands a pane in another of the Desk's layouts,
    /// which becomes the active one, from the active layout or a shelved one.
    #[test]
    fn a_pane_moved_to_another_layout_lands_there_and_that_layout_is_active() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let command = |tool: &str, body: serde_json::Value| {
            taji_chart_objects::ingest_chart_command(tool, &body).expect("a pane command")
        };
        let watchlist = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command("chart.add_pane", serde_json::json!({"kind": "watchlist"})),
            )
            .expect("added")[0];
        rig.app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("a second layout");
        fn row(app: &App, desk: DeskId) -> &taji_pane_layout::Desk {
            app.desks
                .all()
                .iter()
                .find(|row| row.id == desk)
                .expect("the desk")
        }
        let panes = |app: &App| row(app, desk).layout.as_grid().expect("a grid").pane_ids();
        let shelved = |app: &App, id: u32| {
            row(app, desk)
                .layouts
                .iter()
                .find(|slot| slot.id == id)
                .and_then(|slot| slot.shelved.clone())
        };
        let moved = |layout: u32| {
            command(
                "chart.move_pane",
                serde_json::json!({"pane_id": watchlist, "position": "right", "layout": layout}),
            )
        };

        rig.app
            .wire_layout(desk, taji_plugin::Scope::Agent, None, moved(2))
            .expect("from the shelved layout 1");
        assert_eq!(row(&rig.app, desk).active_layout(), Some(2));
        assert!(panes(&rig.app).contains(&watchlist));
        assert!(
            !shelved(&rig.app, 1)
                .expect("layout 1 shelved")
                .pane_ids()
                .contains(&watchlist)
        );

        rig.app
            .wire_layout(desk, taji_plugin::Scope::Agent, None, moved(1))
            .expect("from the active layout 2");
        assert_eq!(row(&rig.app, desk).active_layout(), Some(1));
        assert_eq!(panes(&rig.app).len(), 2, "back beside the chart");
        assert!(
            !shelved(&rig.app, 2)
                .expect("layout 2 shelved")
                .pane_ids()
                .contains(&watchlist)
        );

        let refused = rig
            .app
            .wire_layout(desk, taji_plugin::Scope::Agent, None, moved(9))
            .expect_err("no layout 9");
        assert_eq!(refused, "unknown_layout: no layout 9");
    }

    /// A pane refusal's did-you-mean reaches the wire's reason with its code and message.
    #[test]
    fn a_pane_refusal_carries_its_suggestion() {
        use taji_chart_objects::{IngestRejection, SchemaViolation, ViolationCode};
        let rejection = IngestRejection::single(
            "chart.add_pane",
            SchemaViolation::with_suggestion(
                ViolationCode::UnsupportedCommand,
                "/kind",
                "orders is not a pane kind",
                "built-in kinds: chart, ladder",
            ),
        );
        assert_eq!(
            pane_refusal(&rejection.into()),
            "unsupported_command: orders is not a pane kind (built-in kinds: chart, ladder)"
        );
    }

    /// A `move_pane {layout}` refused `no_room` leaves the active layout as it
    /// was: not shelved and rebuilt, its panes the same objects.
    #[test]
    fn a_refused_move_to_another_layout_leaves_the_active_one_untouched() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let command = |tool: &str, body: serde_json::Value| {
            taji_chart_objects::ingest_chart_command(tool, &body).expect("a pane command")
        };
        // Layout 1: the chart, then two charts right of it, 12, 6 and 6 wide.
        let mut narrow = 0;
        for _ in 0..2 {
            narrow = rig
                .app
                .wire_layout(
                    desk,
                    taji_plugin::Scope::Agent,
                    None,
                    command("chart.add_pane", serde_json::json!({})),
                )
                .expect("added")[0];
        }
        let first = rig.app.desks.all()[0].active_layout();
        rig.app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("a second layout");
        let watchlist = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command("chart.add_pane", serde_json::json!({"kind": "watchlist"})),
            )
            .expect("added")[0];
        let row = |app: &App| -> taji_pane_layout::persist::ShelvedLayout {
            taji_pane_layout::persist::capture_shelf(
                app.desks
                    .all()
                    .iter()
                    .find(|row| row.id == desk)
                    .expect("the desk"),
            )
        };
        fn grid(app: &mut App, desk: DeskId) -> &mut taji_pane_layout::PaneLayout {
            app.desks
                .get_mut(desk)
                .and_then(|row| row.layout.as_grid_mut())
                .expect("a grid")
        }
        let chart = grid(&mut rig.app, desk)
            .pane_ids()
            .into_iter()
            .find(|&id| id != watchlist)
            .expect("layout 2's chart");
        grid(&mut rig.app, desk)
            .chart_pane_mut(chart)
            .expect("a chart")
            .set_atomic_load_received(true);
        let before = row(&rig.app);

        // Left of a chart 6 wide, each half would be 3: a chart spans 6.
        let refused = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command(
                    "chart.move_pane",
                    serde_json::json!({
                        "pane_id": watchlist,
                        "anchor_pane_id": narrow,
                        "position": "left",
                        "layout": first,
                    }),
                ),
            )
            .expect_err("no room");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert_eq!(row(&rig.app), before, "the same arrangement");
        assert!(
            grid(&mut rig.app, desk)
                .chart_pane(chart)
                .expect("a chart")
                .atomic_load_received(),
            "the same pane, not one rebuilt"
        );
    }

    /// A `move_pane {layout}` into the active layout, as a drop after a held
    /// tab picks it, takes the pane out of its shelved layout, its record,
    /// view and indicators with it, and rebuilds no pane of the active one;
    /// refused `no_room`, it changes neither. A pane in no layout is unknown,
    /// into an Empty active layout too.
    #[test]
    fn a_move_into_the_active_layout_rebuilds_none_of_its_panes() {
        use crate::wire::AppVerb;
        use app_fixture::ask;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let command = |tool: &str, body: serde_json::Value| {
            taji_chart_objects::ingest_chart_command(tool, &body).expect("a pane command")
        };
        let added = |app: &mut App, body: serde_json::Value| {
            app.wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command("chart.add_pane", body),
            )
            .expect("added")[0]
        };
        // Layout 1: the chart and a second chart, linked, with an SMA.
        let carried = added(&mut rig.app, serde_json::json!({}));
        rig.app
            .wire_verb(AppVerb::SetLink {
                desk,
                pane: carried,
                link: Some(taji_pane_layout::Link::Rhomb),
            })
            .expect("linked");
        let reply = rig.app.answer_wire(&ask(
            "POST",
            &format!("/verb/desk/{desk}/chart/{carried}/add_indicator"),
            &serde_json::json!({ "definition": "sma", "params": { "period": 20 } }),
        ));
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let first = rig.app.desks.all()[0].active_layout().expect("layout 1");
        // Layout 2, active: its chart, then two charts right of it, 12, 6 and 6 wide.
        rig.app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("a second layout");
        let second = rig.app.desks.all()[0].active_layout().expect("layout 2");
        fn row(app: &App, desk: DeskId) -> &taji_pane_layout::Desk {
            app.desks
                .all()
                .iter()
                .find(|row| row.id == desk)
                .expect("the desk")
        }
        fn grid(app: &mut App, desk: DeskId) -> &mut taji_pane_layout::PaneLayout {
            app.desks
                .get_mut(desk)
                .and_then(|row| row.layout.as_grid_mut())
                .expect("a grid")
        }
        let chart = grid(&mut rig.app, desk).pane_ids()[0];
        let mut narrow = 0;
        for _ in 0..2 {
            narrow = added(&mut rig.app, serde_json::json!({}));
        }
        grid(&mut rig.app, desk)
            .chart_pane_mut(chart)
            .expect("a chart")
            .set_atomic_load_received(true);
        let shelf = |app: &App| {
            row(app, desk)
                .layouts
                .iter()
                .find(|slot| slot.id == first)
                .and_then(|slot| slot.shelved.clone())
                .expect("layout 1 shelved")
        };
        let live = |app: &App| taji_pane_layout::persist::capture_shelf(row(app, desk));
        let moved = |pane: u32, anchor: u32, position: &str| {
            command(
                "chart.move_pane",
                serde_json::json!({
                    "pane_id": pane,
                    "anchor_pane_id": anchor,
                    "position": position,
                    "layout": second,
                }),
            )
        };
        let rebuilt = |app: &mut App| {
            !grid(app, desk)
                .chart_pane(chart)
                .expect("a chart")
                .atomic_load_received()
        };

        // Left of a chart 6 wide, each half would be 3: a chart spans 6.
        let (before, held) = (live(&rig.app), shelf(&rig.app));
        let refused = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                moved(carried, narrow, "left"),
            )
            .expect_err("no room");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert_eq!(live(&rig.app), before, "the active layout as it was");
        assert_eq!(shelf(&rig.app), held, "layout 1 as it was");
        assert!(!rebuilt(&mut rig.app), "refused, no pane rebuilt");

        let record = held
            .panes
            .iter()
            .find(|p| p.pane_id == carried)
            .cloned()
            .expect("the chart's record");
        let sma: Vec<_> = record.indicators.iter().map(|ind| ind.id).collect();
        assert!(
            record
                .indicators
                .iter()
                .any(|ind| ind.snapshot.definition.starts_with("sma@")),
            "the SMA recorded"
        );
        rig.app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                moved(carried, chart, "below"),
            )
            .expect("moved");
        assert_eq!(row(&rig.app, desk).active_layout(), Some(second));
        assert!(!rebuilt(&mut rig.app), "the same pane, not one rebuilt");
        let tree = grid(&mut rig.app, desk).tree().cloned().expect("a tree");
        let rects = taji_pane_layout::tree::rects(&tree).panes;
        assert_eq!(tree.stack(carried).expect("in layout 2").0, [carried]);
        assert_eq!(
            rects[&carried].y,
            rects[&chart].y + rects[&chart].h,
            "below the chart"
        );
        let after = live(&rig.app);
        let now = after
            .panes
            .iter()
            .find(|p| p.pane_id == carried)
            .expect("its record");
        assert_eq!(
            (&now.symbol, now.timeframe),
            (&record.symbol, record.timeframe)
        );
        assert_eq!(
            now.indicators.iter().map(|ind| ind.id).collect::<Vec<_>>(),
            sma,
            "its indicators"
        );
        assert_eq!(
            after.pane_views.get(&carried).and_then(|view| view.link),
            Some(taji_pane_layout::Link::Rhomb),
            "its link"
        );
        {
            let pane = grid(&mut rig.app, desk)
                .chart_pane(carried)
                .expect("a chart");
            let engine = pane.engine_ref();
            for id in &sma {
                assert!(
                    engine.chart_objects().objects.contains_key(id),
                    "indicator {id:?} bound"
                );
            }
        }
        assert!(!shelf(&rig.app).pane_ids().contains(&carried));
        assert!(shelf(&rig.app).panes.iter().all(|p| p.pane_id != carried));

        // The plan refuses a pane in no layout first; the kernel's own answer.
        let empty = rig.app.desks.all()[1].id;
        rig.app.desks.get_mut(empty).expect("the desk").layout =
            taji_pane_layout::DeskLayout::Empty;
        let layout = row(&rig.app, empty).active_layout().expect("its layout");
        let refused =
            rig.app
                .move_to_layout(empty, 999, layout, None, taji_pane_layout::Position::Right);
        assert!(
            matches!(
                refused,
                Err(taji_pane_layout::PaneLayoutError::Tree(
                    taji_pane_layout::TreeError::UnknownPane(999)
                ))
            ),
            "{refused:?}"
        );
    }

    /// A docked stock pane carried into the active layout is rebuilt from its
    /// record with its props.
    #[test]
    fn a_pane_carried_into_the_active_layout_keeps_its_props() {
        use crate::wire::AppVerb;
        use taji_pane_layout::{KindPane, PaneKindRecord};
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let card = PaneKindRecord::Plugin("taji.card".into());
        let props = serde_json::json!({ "study": "s1" });
        let pane = rig
            .app
            .desks
            .add_pane(&card, None, taji_pane_layout::Position::Right, |id| {
                Box::new(KindPane {
                    id,
                    kind: card.clone(),
                    props: props.clone(),
                })
            })
            .expect("docked");
        rig.app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("a second layout");
        let second = rig.app.desks.all()[0].active_layout().expect("layout 2");
        rig.app
            .move_to_layout(desk, pane, second, None, taji_pane_layout::Position::Right)
            .expect("carried");
        let grid = rig.app.desks.all()[0].layout.as_grid().expect("a grid");
        let (_, record) = taji_pane_layout::persist::capture(&rig.app.desks.all()[0]);
        assert!(grid.pane_ids().contains(&pane));
        let rebuilt = record
            .panes
            .iter()
            .find(|p| p.pane_id == pane)
            .expect("its record");
        assert_eq!((&rebuilt.kind, &rebuilt.props), (&card, &props));
    }

    /// A calendar pane holds props over the wire: a view it draws is 200, any
    /// other 400 `bad_props`.
    #[test]
    fn a_calendar_panes_props_are_held_to_its_schema() {
        use app_fixture::ask;
        use serde_json::{Value, json};
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut asked = |path: String, body: Value| {
            let reply = rig.app.answer_wire(&ask("POST", &path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("json");
            (reply.status, answer)
        };
        let (status, added) = asked(
            format!("/verb/desk/{id}/layout/add_pane"),
            json!({"kind": "calendar"}),
        );
        assert_eq!(status, 200, "{added}");
        let pane = added["pane_ids"][0].clone();
        let set_props = format!("/verb/desk/{id}/layout/set_props");
        let (status, body) = asked(
            set_props.clone(),
            json!({"pane": pane, "props": {"view": "today"}}),
        );
        assert_eq!(status, 200, "{body}");
        let (status, body) = asked(set_props, json!({"pane": pane, "props": {"view": "month"}}));
        assert_eq!(
            (status, body["error"].as_str()),
            (400, Some("bad_props")),
            "{body}"
        );
    }

    /// An agent's view on a rig's Desk, and `set_props` posted to it on a scope's token.
    struct ViewPane {
        rig: app_fixture::Rig,
        desk: DeskId,
        pane: PaneId,
    }

    const AGENT: taji_plugin::Scope = taji_plugin::Scope::Agent;
    const PAGE: taji_plugin::Scope = taji_plugin::Scope::Page;

    impl ViewPane {
        /// Two sliders and a figure, an answer or docked; `strike` as an agent writes it and a page never does.
        fn added(provisional: bool) -> Self {
            use serde_json::json;
            let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
            let desk = desks.active_id().expect("a Desk");
            let mut rig = app_fixture::app(desks);
            rig.app.plugins = std::sync::Arc::new(crate::wire::fixture::composed());
            let mut viewed = Self { rig, desk, pane: 0 };
            let props = json!({
                "title": "Vol",
                "params": {
                    "days": {"type": "number", "default": 30, "min": 1, "max": 90},
                    "strike": {"type": "number", "default": 5.0, "min": 0, "max": 10}},
                "root": {"type": "stack", "children": [
                    {"type": "slider", "param": "days"},
                    {"type": "slider", "param": "strike"},
                    {"type": "stat", "label": "Last", "value":
                        {"product": "quotes", "words": {"symbols": "equity:SPY"}, "column": "last"}}]}});
            let body = json!({"kind": "taji.view", "provisional": provisional, "props": props});
            let (status, added) = viewed.post(AGENT, "add_pane", &body);
            assert_eq!(status, 200, "{added}");
            viewed.pane = serde_json::from_value(added["pane_ids"][0].clone()).expect("an id");
            viewed
        }

        fn post(
            &mut self,
            scope: taji_plugin::Scope,
            verb: &str,
            body: &serde_json::Value,
        ) -> (u16, serde_json::Value) {
            let path = format!("/verb/desk/{}/layout/{verb}", self.desk);
            let mut asked = app_fixture::ask("POST", &path, body);
            asked.scope = scope;
            let reply = self.rig.app.answer_wire(&asked);
            let answer = serde_json::from_slice(&reply.body).expect("json");
            (reply.status, answer)
        }

        fn edit(&mut self, edits: serde_json::Value) -> (u16, serde_json::Value) {
            let body = serde_json::json!({"pane": self.pane, "edits": edits});
            self.post(AGENT, "set_props", &body)
        }

        fn props(&self) -> serde_json::Value {
            let mut rows = self.rig.app.desks.all().iter();
            let row = rows.find(|row| row.id == self.desk).expect("the Desk");
            holds(row, self.pane).expect("the pane").1
        }

        /// The window's own write: the props it drew, one param moved, its numbers as a page prints them.
        fn slide(&mut self, param: &str, to: i64) {
            let mut props = self.props();
            props["params"]["strike"]["default"] = serde_json::json!(5);
            props["params"][param]["default"] = serde_json::json!(to);
            let body = serde_json::json!({"pane": self.pane, "props": props});
            let (status, answer) = self.post(PAGE, "set_props", &body);
            assert_eq!(status, 200, "{answer}");
        }
    }

    /// The answer's refusal: its status, its code and what is there now.
    fn told(answer: &(u16, serde_json::Value)) -> (u16, &str, &serde_json::Value) {
        let (status, body) = answer;
        (*status, body["error"].as_str().unwrap_or(""), &body["now"])
    }

    /// An agent's edit leaves what the trader moved elsewhere; over the moved
    /// value it is refused once with that value, then taken. An answer and a
    /// docked pane alike.
    #[test]
    fn set_props_keeps_what_the_trader_moved_and_tells_the_agent_once() {
        use serde_json::json;
        for provisional in [true, false] {
            let mut view = ViewPane::added(provisional);
            view.slide("days", 45);
            let (status, answer) = view.edit(
                json!([{"op": "replace", "path": "/root/children/2/label", "value": "Spot"}]),
            );
            assert_eq!(status, 200, "{answer}");
            let mut both = view.props();
            assert_eq!(both["root"]["children"][2]["label"], "Spot");
            assert_eq!(both["params"]["days"]["default"], 45);

            let days = json!([{"op": "replace", "path": "/params/days/default", "value": 60}]);
            let refused = view.edit(days.clone());
            assert_eq!(
                told(&refused),
                (409, "changed", &json!({"/params/days/default": 45})),
                "the edit before it wrote elsewhere, so it told nothing of the slider"
            );
            assert_eq!(view.props(), both, "refused, nothing changes");
            let (status, answer) = view.edit(days);
            assert_eq!(status, 200, "{answer}");
            both["params"]["days"]["default"] = json!(60);
            assert_eq!(view.props(), both);
        }
    }

    /// A number the window posts back as a page prints it, `5` for `5.0`, is no
    /// move of the trader's.
    #[test]
    fn set_props_refuses_no_path_the_trader_left_alone() {
        let mut view = ViewPane::added(true);
        view.slide("days", 45);
        let (status, answer) = view.edit(
            serde_json::json!([{"op": "replace", "path": "/params/strike/default", "value": 7}]),
        );
        assert_eq!(status, 200, "{answer}");
    }

    /// The whole props from the agent would wipe the trader's move, so they are
    /// refused once as an edit is; the window's are never.
    #[test]
    fn set_props_whole_from_the_agent_is_held_to_the_same_rule() {
        use serde_json::json;
        let mut view = ViewPane::added(true);
        let mut whole = view.props();
        whole["title"] = json!("Mine");
        view.slide("days", 45);
        view.slide("days", 50);
        let held = view.props();
        let body = json!({"pane": view.pane, "props": whole});
        let refused = view.post(AGENT, "set_props", &body);
        assert_eq!(told(&refused), (409, "changed", &json!({"": held})));
        let (status, answer) = view.post(AGENT, "set_props", &body);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(view.props(), whole);
        view.slide("days", 55);
        assert_eq!(view.props()["title"], "Mine");
    }

    /// An insert or a remove moves the items after it, so a move of the
    /// trader's anywhere in the list refuses it, with the list; both paths of a
    /// `move` are held.
    #[test]
    fn set_props_holds_an_insert_to_its_list_and_a_move_to_both_its_paths() {
        use serde_json::json;
        let part = json!({"type": "slider", "param": "days", "label": "Again"});
        for edit in [
            json!({"op": "add", "path": "/root/children/0", "value": part}),
            json!({"op": "add", "path": "/root/children/-", "value": part}),
            json!({"op": "remove", "path": "/root/children/0"}),
            json!({"op": "move", "from": "/root/children/0", "path": "/root/children/1"}),
            json!({"op": "copy", "from": "/title", "path": "/root/children/2/label"}),
        ] {
            let mut view = ViewPane::added(true);
            let mut props = view.props();
            props["root"]["children"][2]["label"] = json!("By hand");
            let body = json!({"pane": view.pane, "props": props});
            assert_eq!(view.post(PAGE, "set_props", &body).0, 200);
            let now = if edit["op"] == "copy" {
                json!({"/root/children/2/label": "By hand"})
            } else {
                json!({"/root/children": props["root"]["children"]})
            };
            let refused = view.edit(json!([edit]));
            assert_eq!(told(&refused), (409, "changed", &now), "{edit}");
            let (status, answer) = view.edit(json!([edit]));
            assert_eq!(status, 200, "{edit}: {answer}");
        }
    }

    /// One wrong edit takes none of the list: a path that is not there is named
    /// by its first missing part with the names beside it, a range narrowed past
    /// its value by its param, a failed `test` by its path on any token.
    #[test]
    fn set_props_takes_every_edit_or_none() {
        use serde_json::json;
        let mut view = ViewPane::added(true);
        let before = view.props();
        let title = json!({"op": "replace", "path": "/title", "value": "Half"});
        for (edit, words) in [
            (
                json!({"op": "replace", "path": "/params/day/default", "value": 1}),
                "no day in /params: it has days, strike",
            ),
            (
                json!({"op": "remove", "path": "/root/children/3/label"}),
                "no 3 in /root/children: a list of 3, counted from 0",
            ),
            (
                json!({"op": "move", "from": "/titel", "path": "/title"}),
                "no titel in the props: it has params, root, title",
            ),
            (
                json!({"op": "replace", "path": "/params/days/max", "value": 20}),
                "params.days: 30 is outside min and max",
            ),
        ] {
            let (status, body) = view.edit(json!([title, edit]));
            assert_eq!(
                (status, body["error"].as_str(), body["reason"].as_str()),
                (400, Some("bad_props"), Some(words)),
                "{edit}"
            );
            assert_eq!(view.props(), before, "{edit}");
        }
        let test = json!([title, {"op": "test", "path": "/params/days/default", "value": 31}]);
        let failed = view.edit(test.clone());
        assert_eq!(
            told(&failed),
            (409, "changed", &json!({"/params/days/default": 30}))
        );
        let body = json!({"pane": view.pane, "edits": test});
        assert_eq!(view.post(PAGE, "set_props", &body).0, 409);
        assert_eq!(view.props(), before);
    }

    /// A body names the whole or the edits, never both or neither; `null` is
    /// the whole of a pane not yet configured.
    #[test]
    fn set_props_takes_props_or_edits() {
        use serde_json::json;
        let mut view = ViewPane::added(true);
        for body in [
            json!({"pane": view.pane}),
            json!({"pane": view.pane, "props": null, "edits": []}),
            json!({"pane": view.pane, "edits": [{"op": "set", "path": "/title", "value": "x"}]}),
            json!({"pane": view.pane, "edits": [{"op": "replace", "path": "title", "value": "x"}]}),
        ] {
            let (status, answer) = view.post(AGENT, "set_props", &body);
            assert_eq!(
                (status, answer["error"].as_str()),
                (400, Some("bad_ask")),
                "{body}"
            );
        }
        let body = json!({"pane": view.pane, "props": null});
        assert_eq!(view.post(AGENT, "set_props", &body).0, 200);
        assert_eq!(view.props(), serde_json::Value::Null);
    }

    /// What the agent knew of a pane goes with it, and with its kind.
    #[test]
    fn set_props_forgets_a_pane_that_closed_or_changed_kind() {
        use serde_json::json;
        for provisional in [true, false] {
            let mut view = ViewPane::added(provisional);
            assert_eq!(view.rig.app.agent_props.len(), 1);
            let body = json!({"pane_id": view.pane});
            let (status, answer) = view.post(PAGE, "close_pane", &body);
            assert_eq!(status, 200, "{answer}");
            assert!(view.rig.app.agent_props.is_empty());
        }
        let mut view = ViewPane::added(false);
        let body = json!({"pane_id": view.pane, "kind": "calendar"});
        let (status, answer) = view.post(AGENT, "set_kind", &body);
        assert_eq!(status, 200, "{answer}");
        let body = json!({"pane": view.pane, "props": {"view": "today"}});
        let (status, answer) = view.post(AGENT, "set_props", &body);
        assert_eq!(status, 200, "its own set_kind is no hand's: {answer}");
        let desk = view.desk;
        view.rig.app.delete_desk(desk).expect("deleted");
        assert!(view.rig.app.agent_props.is_empty());
    }

    /// The panes' kinds and the tree, to compare a refused verb's before and after.
    fn arrangement(
        app: &App,
    ) -> (
        Option<taji_pane_layout::Tree>,
        Vec<Option<taji_pane_layout::PaneKindRecord>>,
    ) {
        let grid = app
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .expect("a grid");
        let kinds = grid
            .pane_ids()
            .into_iter()
            .map(|id| grid.pane_kind(id))
            .collect();
        (grid.tree().cloned(), kinds)
    }

    /// `set_kind` into a stack under the kind's least size is 409 `no_room`
    /// and changes nothing, as `add_pane` is.
    #[test]
    fn a_pane_is_rekinded_only_into_a_stack_that_spans_its_kind() {
        use app_fixture::ask;
        use serde_json::{Value, json};
        use taji_pane_layout::PaneKindRecord;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let command = |tool: &str, body: serde_json::Value| {
            taji_chart_objects::ingest_chart_command(tool, &body).expect("a pane command")
        };
        // Three charts, 8 lines across each: a book spans 7, a chain 9.
        let panes = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command(
                    "chart.set_layout",
                    serde_json::json!({"preset": "three_col"}),
                ),
            )
            .expect("laid out");
        let before = arrangement(&rig.app);
        let refused = rig
            .app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command(
                    "chart.set_kind",
                    serde_json::json!({"pane_id": panes[1], "kind": "chain"}),
                ),
            )
            .expect_err("no room");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert_eq!(arrangement(&rig.app), before);

        let reply = rig.answer(&ask(
            "POST",
            &format!("/verb/desk/{desk}/layout/set_kind"),
            &serde_json::json!({"pane_id": panes[1], "kind": "chain"}),
        ));
        let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(
            (reply.status, body["error"].clone()),
            (409, json!("no_room")),
            "{body}"
        );

        rig.app
            .wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command(
                    "chart.set_kind",
                    serde_json::json!({"pane_id": panes[1], "kind": "book"}),
                ),
            )
            .expect("room for a book");
        assert_eq!(arrangement(&rig.app).1[1], Some(PaneKindRecord::Book));
    }

    /// `set_layout` that would put a kind in a slot under its least size, or
    /// squeeze a held pane under its own, is `no_room` and changes nothing,
    /// the Desk empty or not.
    #[test]
    fn a_layout_that_leaves_a_pane_under_its_kinds_least_size_is_refused() {
        use serde_json::json;
        use taji_pane_layout::PaneKindRecord;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("a held Desk");
        let command = |tool: &str, body: serde_json::Value| {
            taji_chart_objects::ingest_chart_command(tool, &body).expect("a pane command")
        };
        let lay = |app: &mut App, desk, body: serde_json::Value| {
            app.wire_layout(
                desk,
                taji_plugin::Scope::Agent,
                None,
                command("chart.set_layout", body),
            )
        };

        // A slot 8 lines across, under a chain's 9: the one chart stays.
        let before = arrangement(&rig.app);
        let refused = lay(
            &mut rig.app,
            desk,
            json!({"preset": "three_col", "panes": [{"slot": 1, "kind": "chain"}]}),
        )
        .expect_err("no room");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert_eq!(arrangement(&rig.app), before);

        // 12 across each holds a chain; three 8-wide slots would squeeze it.
        lay(
            &mut rig.app,
            desk,
            json!({"preset": "two_col", "panes": [{"slot": 0, "kind": "chain"}]}),
        )
        .expect("room for a chain");
        let before = arrangement(&rig.app);
        assert_eq!(before.1[0], Some(PaneKindRecord::Chain));
        let refused =
            lay(&mut rig.app, desk, json!({"preset": "three_col"})).expect_err("squeezed");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert_eq!(arrangement(&rig.app), before);

        let empty = rig.app.desks.all()[1].id;
        rig.app.desks.set_active(empty).expect("a held Desk");
        let refused = lay(
            &mut rig.app,
            empty,
            json!({"preset": "three_col", "panes": [{"slot": 0, "kind": "chain"}]}),
        )
        .expect_err("no room");
        assert!(refused.starts_with("no_room"), "{refused}");
        assert!(arrangement(&rig.app).1.is_empty(), "the Desk stays empty");
    }

    /// A `ui/settings/set` that clears or changes a kernel key is rewritten by
    /// the next pass, so a relaunch reads the kernel's value.
    #[test]
    fn a_kernel_key_a_client_clears_or_changes_is_kept_again() {
        let (mut rig, _root, due) = persisting();
        let second = rig.app.desks.all()[1].id;
        rig.app.desks.set_active(second).expect("a held Desk");
        rig.app.display_tz = jiff::tz::TimeZone::get("Europe/London").unwrap();
        assert!(rig.app.persist_step(due));
        let settings = rig.app.settings.expect("the rig's settings");
        for (key, value) in [
            (crate::restore_plan::KV_DISPLAY_TZ, serde_json::Value::Null),
            (
                crate::restore_plan::KV_ACTIVE_DESK,
                serde_json::json!("not-a-desk"),
            ),
        ] {
            let set = crate::wire::Request {
                method: "POST".into(),
                path: "/verb/ui/settings/set".into(),
                body: serde_json::json!({ "key": key, "value": value })
                    .to_string()
                    .into_bytes(),
                token: None,
                scope: taji_plugin::Scope::Local,
                hand: false,
                nonce: None,
                origin: None,
                upgrade: None,
                ws_key: None,
                accept_encoding: None,
                chat: None,
                client: None,
                by: None,
                asked: None,
                pane: None,
            };
            let reply = crate::wire::settings::intercept(
                &set,
                settings,
                &rig.app.changes,
                &Default::default(),
            )
            .expect("the settings route");
            assert_eq!(reply.status, 200, "{key}");
        }
        assert!(
            rig.app
                .persist_step(due + crate::persist_capture::PERSIST_INTERVAL)
        );

        let relaunch = crate::wire::settings::Settings::load(rig.state.path());
        let plan = crate::restore_plan::RestorePlan::from_settings(&relaunch);
        assert_eq!(plan.active_id(), Some(second));
        assert_eq!(
            plan.display_tz(),
            Some(jiff::tz::TimeZone::get("Europe/London").unwrap())
        );
    }

    /// While the disk refuses the settings a keep is refused too, and not
    /// asked again for the same value: once the write can land, what was held
    /// lands, and the next pass keeps nothing until the value moves.
    #[test]
    fn a_refused_keep_is_not_retried_until_its_value_moves() {
        let (mut rig, _root, due) = persisting();
        let kept = |rig: &app_fixture::Rig| {
            let file = std::fs::read(rig.state.path().join("settings.json")).ok()?;
            let map: serde_json::Value = serde_json::from_slice(&file).expect("JSON");
            Some(map["ui.display_tz"].as_str().expect("a zone").to_string())
        };
        let zone = |name| jiff::tz::TimeZone::get(name).unwrap();
        let blocker = rig.state.path().join("settings.json.tmp");
        std::fs::create_dir(&blocker).expect("a directory where the write's temp file goes");
        rig.app.display_tz = zone("Asia/Tokyo");
        assert!(rig.app.persist_step(due));
        crate::behind::flush();
        assert_eq!(kept(&rig), None, "the write was refused");
        rig.app.display_tz = zone("Europe/Paris");
        let mut next = due + crate::persist_capture::PERSIST_INTERVAL;
        assert!(rig.app.persist_step(next));
        std::fs::remove_dir(&blocker).expect("the blocker goes");
        crate::behind::flush();
        next += crate::persist_capture::PERSIST_INTERVAL;
        assert!(rig.app.persist_step(next));
        crate::behind::flush();
        assert_eq!(kept(&rig).as_deref(), Some("Asia/Tokyo"), "not asked again");
        rig.app.display_tz = zone("Europe/London");
        next += crate::persist_capture::PERSIST_INTERVAL;
        assert!(rig.app.persist_step(next));
        crate::behind::flush();
        assert_eq!(kept(&rig).as_deref(), Some("Europe/London"));
    }

    /// A Desk switch answers while the disk holds the settings' write, which
    /// lands once the disk lets it, and the quit waits for it.
    #[cfg(unix)]
    #[test]
    fn a_switch_answers_while_the_disk_is_stuck() {
        use std::os::unix::ffi::OsStrExt;
        let (mut rig, _root, _due) = persisting();
        // Opening a pipe to write waits for a reader: a disk that takes nothing.
        let stuck = rig.state.path().join("settings.json.tmp");
        let name = std::ffi::CString::new(stuck.as_os_str().as_bytes()).expect("a path");
        // SAFETY: `name` is a NUL-terminated string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (let_go, held) = mpsc::channel::<()>();
        let disk = std::thread::spawn(move || {
            let answered = held.recv_timeout(app_fixture::HANG).is_ok();
            let pipe = std::fs::File::open(&stuck).expect("the pipe opens");
            std::fs::remove_file(&stuck).expect("the pipe goes");
            drop(pipe);
            answered
        });
        let second = rig.app.desks.all()[1].id;
        rig.app
            .wire_verb(crate::wire::AppVerb::Switch { desk: second })
            .expect("switched");
        let _ = let_go.send(());
        assert!(
            disk.join().expect("the disk"),
            "the switch waited for the disk"
        );
        rig.app.stop();
        let file = std::fs::read(rig.state.path().join("settings.json")).expect("written");
        let map: serde_json::Value = serde_json::from_slice(&file).expect("JSON");
        assert_eq!(map["desks.active"], second.to_string());
    }

    /// With no desks directory, as `TAJI_STATELESS=1` boots
    /// (`desks_dir::desks_dir`), neither a pass nor the quit flush keeps a
    /// global, though the wire's settings are installed.
    #[test]
    fn nothing_is_kept_when_stateless() {
        let (mut rig, _root, due) = persisting();
        rig.app.desks_root = None;
        let mut heard = rig.app.changes.subscribe();
        rig.app.display_tz = jiff::tz::TimeZone::get("Europe/London").unwrap();
        assert!(rig.app.persist_step(due));
        rig.app.persist_quit_flush();
        assert_eq!(settings_frames(&mut heard), 0);
        assert!(!rig.state.path().join("settings.json").exists());
    }

    #[test]
    fn closing_a_pane_sweeps_its_per_pane_settings() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        let other_desk = rig.app.desks.all()[1].id;
        rig.app.desks.set_active(desk).expect("active desk");
        let primary = rig
            .app
            .desks
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .pane_ids()[0];
        let cmd = taji_chart_objects::ingest_chart_command(
            "chart.add_pane",
            &serde_json::json!({"kind": "book"}),
        )
        .expect("add_pane");
        let added = rig
            .app
            .wire_layout(desk, taji_plugin::Scope::Agent, None, cmd)
            .expect("added")[0];

        let settings = rig.app.settings.expect("settings");
        let mut heard = rig.app.changes.subscribe();
        assert!(settings.put(
            &format!("taji.trading.tab.{desk}.{added}"),
            serde_json::json!("orders")
        ));
        assert!(settings.put(
            &format!("taji.screener.{desk}.{added}"),
            serde_json::json!("custom")
        ));
        assert!(settings.put(
            &format!("taji.trading.tab.{desk}.{primary}"),
            serde_json::json!("history")
        ));
        assert!(settings.put(
            &format!("taji.trading.tab.{other_desk}.{added}"),
            serde_json::json!("trades")
        ));
        assert!(settings.put("taji.trading.tab", serde_json::json!("orders")));

        rig.app
            .wire_verb(AppVerb::ClosePane { desk, pane: added })
            .expect("closed");
        assert_eq!(settings_frames(&mut heard), 1);

        let on_disk = crate::wire::settings::Settings::load(rig.state.path());
        assert_eq!(
            on_disk.string(&format!("taji.trading.tab.{desk}.{added}")),
            None
        );
        assert_eq!(
            on_disk.string(&format!("taji.screener.{desk}.{added}")),
            None
        );
        assert_eq!(
            on_disk
                .string(&format!("taji.trading.tab.{desk}.{primary}"))
                .as_deref(),
            Some("history")
        );
        assert_eq!(
            on_disk
                .string(&format!("taji.trading.tab.{other_desk}.{added}"))
                .as_deref(),
            Some("trades")
        );
        assert_eq!(
            on_disk.string("taji.trading.tab").as_deref(),
            Some("orders")
        );
    }

    #[test]
    fn removing_a_layout_sweeps_its_panes_settings() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _) = persisting();
        let desk = rig.app.desks.all()[0].id;
        rig.app.desks.set_active(desk).expect("active desk");
        let pane1 = rig
            .app
            .desks
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .pane_ids()[0];
        let added = rig
            .app
            .wire_verb(AppVerb::LayoutAdd {
                desk,
                name: None,
                arrangement: None,
                scope: taji_plugin::Scope::Local,
            })
            .expect("second layout");
        let layout2 = u32::try_from(added["id"].as_u64().unwrap()).unwrap();
        let pane2 = rig
            .app
            .desks
            .active()
            .unwrap()
            .layout
            .as_grid()
            .unwrap()
            .pane_ids()[0];

        let settings = rig.app.settings.expect("settings");
        let mut heard = rig.app.changes.subscribe();
        assert!(settings.put(
            &format!("taji.trading.tab.{desk}.{pane2}"),
            serde_json::json!("orders")
        ));
        assert!(settings.put(
            &format!("taji.trading.tab.{desk}.{pane1}"),
            serde_json::json!("positions")
        ));
        assert!(settings.put("taji.trading.tab", serde_json::json!("orders")));

        rig.app
            .wire_verb(AppVerb::LayoutRemove { desk, id: layout2 })
            .expect("layout removed");
        assert_eq!(settings_frames(&mut heard), 1);

        let on_disk = crate::wire::settings::Settings::load(rig.state.path());
        assert_eq!(
            on_disk.string(&format!("taji.trading.tab.{desk}.{pane2}")),
            None
        );
        assert_eq!(
            on_disk
                .string(&format!("taji.trading.tab.{desk}.{pane1}"))
                .as_deref(),
            Some("positions")
        );
        assert_eq!(
            on_disk.string("taji.trading.tab").as_deref(),
            Some("orders")
        );
    }

    #[test]
    fn deleting_a_desk_sweeps_every_setting_of_that_desk() {
        use crate::wire::AppVerb;
        let (mut rig, _root, _) = persisting();
        let desk1 = rig.app.desks.all()[0].id;
        let desk2 = rig.app.desks.all()[1].id;

        let settings = rig.app.settings.expect("settings");
        let mut heard = rig.app.changes.subscribe();
        assert!(settings.put(
            &format!("taji.trading.tab.{desk2}.1"),
            serde_json::json!("orders")
        ));
        assert!(settings.put(
            &format!("taji.screener.{desk2}.2"),
            serde_json::json!("custom")
        ));
        assert!(settings.put(
            &format!("taji.trading.tab.{desk1}.1"),
            serde_json::json!("history")
        ));
        assert!(settings.put("taji.trading.tab", serde_json::json!("orders")));

        rig.app
            .wire_verb(AppVerb::Delete { desk: desk2 })
            .expect("desk deleted");
        assert_eq!(
            settings_frames(&mut heard),
            2,
            "the sweep's, and the kept desks' the delete moved"
        );

        let on_disk = crate::wire::settings::Settings::load(rig.state.path());
        assert_eq!(on_disk.string(&format!("taji.trading.tab.{desk2}.1")), None);
        assert_eq!(on_disk.string(&format!("taji.screener.{desk2}.2")), None);
        assert_eq!(
            on_disk
                .string(&format!("taji.trading.tab.{desk1}.1"))
                .as_deref(),
            Some("history")
        );
        assert_eq!(
            on_disk.string("taji.trading.tab").as_deref(),
            Some("orders")
        );
    }

    /// The bench's symbols, one chart pane each: as many panes as the reference
    /// snapshot has rows.
    const BENCH_SYMBOLS: [&str; 9] = [
        "AAPL", "MSFT", "NVDA", "AMZN", "META", "GOOGL", "TSLA", "SPY", "QQQ",
    ];
    /// Bars each pane loads: `TAJI_BENCH_BARS`, else the reference snapshot's
    /// 29,859 over nine, so a run at another count shows what scales with bars.
    fn bench_bars() -> i64 {
        std::env::var("TAJI_BENCH_BARS")
            .ok()
            .and_then(|n| n.parse().ok())
            .filter(|&n: &i64| n > 0)
            .unwrap_or(3_318)
    }
    /// Ticks a second the stream runs at, one run each, the first none; the
    /// last three runs' answers timed under [`telemetry::TIMING`], so their
    /// own numbers carry the lines' cost.
    const BENCH_RUNS: [(u64, bool); 8] = [
        (0, false),
        (100, false),
        (1_000, false),
        (5_000, false),
        (20_000, false),
        (0, true),
        (1_000, true),
        (20_000, true),
    ];
    const BENCH_RUN: Duration = Duration::from_secs(10);
    /// A read of `ui`, a read of a chart node and a chart verb each, a second.
    const BENCH_ASKS: u32 = 20;
    /// How often a symbol's forming bar closes and the next opens: faster
    /// than a five-minute bar, so a run closes bars.
    const BENCH_ROLL: Duration = Duration::from_secs(2);

    pub(super) fn bench_key(symbol: &str) -> data::SubscriptionKey {
        data::SubscriptionKey::new(
            crate::it(&format!("equity:{symbol}")),
            Timeframe::FiveMinute,
        )
    }

    pub(super) fn bench_tick(
        symbol: &str,
        request_id: u64,
        i: i64,
        close: f64,
        is_closed: bool,
    ) -> DataMessage {
        DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: symbol.into(),
                timeframe: Timeframe::FiveMinute,
                bar: taji_types::OHLCV {
                    close: px::from_f64(close).unwrap(),
                    ..bar(i)
                },
                is_closed,
            }],
            request_id,
            key: bench_key(symbol),
            provider: taji_alpaca::provider(),
        }
    }

    fn bench_ask(method: &str, path: &str, body: &serde_json::Value) -> crate::wire::Request {
        crate::wire::Request {
            method: method.into(),
            path: path.into(),
            body: if body.is_null() {
                Vec::new()
            } else {
                body.to_string().into_bytes()
            },
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    /// A timed turn writes one `crate::timing` line per reconciler over its
    /// threshold, naming it and counting the active Desk's chart panes, their
    /// bars and their bound indicators, the indicator pass's split by stage
    /// beside its own; under a threshold none reaches, or untimed, it writes
    /// none. The threshold and the timing switch are this thread's, so the
    /// test never waits on the clock or the process's log.
    #[test]
    fn a_timed_turn_names_each_slow_reconciler_with_the_desks_charts() {
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let second = desks.mint_pane_id();
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid")
            .insert_pane_with(second, |id| {
                Box::new(taji_chart::ChartPane::new(
                    id,
                    taji_chart::ChartEngine::new(800.0, 600.0),
                    taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
                ))
            });
        for (n, &pane) in [first, second].iter().enumerate() {
            desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .and_then(|grid| grid.chart_pane_mut(pane))
                .expect("the pane")
                .set_pipeline_subscription(Box::new(Seat(200 + n as u64)));
        }
        let desk = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        for (n, (symbol, bars)) in [("AAPL", 300), ("MSFT", 200)].into_iter().enumerate() {
            rig.feed
                .send(DataMessage::AtomicLoad {
                    bars: (0..bars).map(bar).collect(),
                    source: data::BarSource::Store,
                    request_id: 200 + n as u64,
                    key: bench_key(symbol),
                })
                .expect("the feed");
        }
        rig.app.turn();
        while !rig.app.backlog.is_empty() {
            rig.app.turn();
        }
        let (reply, answer) = mpsc::sync_channel(1);
        rig.app.user_event(UserEvent::Wire {
            request: bench_ask(
                "POST",
                &format!("/verb/desk/{desk}/chart/{first}/add_indicator"),
                &serde_json::json!({ "definition": "sma", "params": { "period": 20 } }),
            ),
            reply,
        });
        assert_eq!(answer.recv().expect("answered").status, 200);
        rig.app.turn();

        let lines = |over: Duration, on: bool, app: &mut App| {
            telemetry::set_timing(Some(on));
            telemetry::set_reconciler_over(Some(over));
            telemetry::take_timing_lines();
            app.turn();
            telemetry::set_reconciler_over(None);
            telemetry::set_timing(None);
            telemetry::take_timing_lines()
                .into_iter()
                .filter(|line| line.starts_with("reconcile "))
                .collect::<Vec<_>>()
        };
        // Over a zero threshold every reconciler is slow: one line each, and
        // the indicator pass's split beside its own.
        let (split, slow): (Vec<_>, Vec<_>) = lines(Duration::ZERO, true, &mut rig.app)
            .into_iter()
            .partition(|line| line.starts_with("reconcile indicators split "));
        assert_eq!(split.len(), 1, "{split:?}");
        let stages = split[0]
            .strip_prefix("reconcile indicators split ")
            .and_then(|rest| rest.strip_suffix(" recomputed=0 bars=0"))
            .unwrap_or_else(|| panic!("{split:?}"));
        let names: Vec<_> = stages
            .split(',')
            .filter_map(|stage| stage.split_once(':'))
            .inspect(|(_, ms)| assert!(ms.parse::<f64>().is_ok(), "{split:?}"))
            .map(|(name, _)| name)
            .collect();
        assert_eq!(
            names,
            [
                "setup",
                "resolve",
                "instances",
                "bars",
                "ends",
                "feeds",
                "advance",
                "watched",
                "settle",
                "hold",
                "list"
            ],
            "{split:?}"
        );
        let names: Vec<_> = slow
            .iter()
            .filter_map(|line| line.split(' ').nth(1))
            .collect();
        assert_eq!(
            names,
            [
                "resize",
                "indicators",
                "mark_panes",
                "echo",
                "push_indicators",
                "requote_drafts"
            ],
            "{slow:?}"
        );
        assert!(
            slow.iter()
                .all(|line| line.ends_with(" ms panes=2 bars=500 indicators=1")),
            "{slow:?}"
        );
        let fast = lines(Duration::from_secs(60), true, &mut rig.app);
        assert!(fast.is_empty(), "{fast:?}");
        let untimed = lines(Duration::ZERO, false, &mut rig.app);
        assert!(untimed.is_empty(), "{untimed:?}");
    }

    /// A pane restored with its binding, its bars loaded: the first turn's
    /// indicator warm computes the series, nothing else does, so the first
    /// read after a boot answers every bar's point (`0 pts` without it).
    #[test]
    fn the_first_indicator_read_after_a_boot_answers_its_points() {
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let chart = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane");
        chart.set_pipeline_subscription(Box::new(Seat(300)));
        let binding = crate::indicators::tests::binding(crate::indicators::tests::VOLUME);
        let id = binding.id;
        chart
            .engine_mut(taji_chart::DirtyReasons::empty())
            .chart_objects_mut()
            .add(Box::new(binding))
            .expect("seats");
        let desk = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: (0..300).map(bar).collect(),
                source: data::BarSource::Store,
                request_id: 300,
                key: key(),
            })
            .expect("the feed");
        rig.app.turn();
        while !rig.app.backlog.is_empty() {
            rig.app.turn();
        }
        let (reply, answer) = mpsc::sync_channel(1);
        rig.app.user_event(UserEvent::Wire {
            request: bench_ask(
                "GET",
                &format!("/describe/desk/{desk}/chart/{pane}/indicators/{}", id.0),
                &serde_json::Value::Null,
            ),
            reply,
        });
        let reply = answer.recv().expect("answered");
        let body = String::from_utf8_lossy(&reply.body);
        assert_eq!(reply.status, 200, "{body}");
        assert!(body.contains(" · 300 pts · "), "{body}");
    }

    /// Nine chart panes, one a symbol, each loaded with [`bench_bars`] and
    /// bound to an SMA; the Desk and the panes' ids.
    fn bench_rig() -> (app_fixture::Rig, DeskId, Vec<PaneId>) {
        seated_rig(&BENCH_SYMBOLS, bench_bars())
    }

    /// A chart pane on each of `symbols`, five-minute, the `n`th seated as
    /// request `100 + n`, each loaded with `bars` bars and bound to an SMA;
    /// the Desk and the panes' ids.
    pub(super) fn seated_rig(
        symbols: &[&str],
        bars: i64,
    ) -> (app_fixture::Rig, DeskId, Vec<PaneId>) {
        let (mut desks, first) =
            crate::tree::tests::stack_with_pane(&format!("equity:{}", symbols[0]));
        let mut panes = vec![first];
        for symbol in &symbols[1..] {
            let pane = desks.mint_pane_id();
            desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .expect("a grid")
                .insert_pane_with(pane, |id| {
                    Box::new(taji_chart::ChartPane::new(
                        id,
                        taji_chart::ChartEngine::new(800.0, 600.0),
                        taji_chart::ChartBinding::new(
                            crate::it(&format!("equity:{symbol}")),
                            Timeframe::FiveMinute,
                        ),
                    ))
                });
            panes.push(pane);
        }
        for (n, &pane) in panes.iter().enumerate() {
            desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut())
                .and_then(|grid| grid.chart_pane_mut(pane))
                .expect("the pane")
                .set_pipeline_subscription(Box::new(Seat(100 + n as u64)));
        }
        let desk = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        for (n, symbol) in symbols.iter().enumerate() {
            rig.feed
                .send(DataMessage::AtomicLoad {
                    bars: (0..bars).map(bar).collect(),
                    source: data::BarSource::Store,
                    request_id: 100 + n as u64,
                    key: bench_key(symbol),
                })
                .expect("the feed");
        }
        rig.app.turn();
        while !rig.app.backlog.is_empty() {
            rig.app.turn();
        }
        for &pane in &panes {
            let (reply, answer) = mpsc::sync_channel(1);
            rig.app.user_event(UserEvent::Wire {
                request: bench_ask(
                    "POST",
                    &format!("/verb/desk/{desk}/chart/{pane}/add_indicator"),
                    &serde_json::json!({ "definition": "sma", "params": { "period": 20 } }),
                ),
                reply,
            });
            let reply = answer.recv().expect("answered");
            assert_eq!(
                reply.status,
                200,
                "add_indicator: {}",
                String::from_utf8_lossy(&reply.body)
            );
        }
        rig.app.turn();
        (rig, desk, panes)
    }

    /// A chart put away with its layout keeps its `indicators` stream: silent
    /// while away, then its indicator whole once the layout is back.
    #[test]
    fn a_chart_put_away_with_its_layout_streams_whole_on_its_return() {
        use crate::indicators::Pushed;
        use crate::wire::AppVerb;
        let (mut rig, desk, panes) = seated_rig(&["AAPL"], 60);
        let first = (rig.app.desks.active()).and_then(taji_pane_layout::Desk::active_layout);
        let (tx, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let chart = format!("desk/{desk}/chart/{}", panes[0]);
        rig.app.indicator_sinks.watch(chart, tx);
        let mut turned = |rig: &mut app_fixture::Rig| -> Vec<Pushed> {
            rig.app.turn();
            std::iter::from_fn(|| heard.try_recv().ok()).collect()
        };
        assert!(matches!(turned(&mut rig)[..], [Pushed::Rows(_)]));

        let added = AppVerb::LayoutAdd {
            desk,
            name: None,
            arrangement: None,
            scope: taji_plugin::Scope::Local,
        };
        rig.app.wire_verb(added).expect("a second layout");
        let away = turned(&mut rig);
        assert!(away.is_empty(), "{away:?}");

        let id = first.expect("layout 1");
        (rig.app.wire_verb(AppVerb::LayoutPick { desk, id })).expect("back");
        (rig.app.desks.active_mut())
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(panes[0]))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seat(200)));
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: (0..61).map(bar).collect(),
                source: data::BarSource::Store,
                request_id: 200,
                key: bench_key("AAPL"),
            })
            .expect("the feed");
        let back = turned(&mut rig);
        assert!(
            matches!(back.last(), Some(Pushed::Whole(slice)) if slice.times.len() == 61),
            "{back:?}"
        );
    }

    /// Nearest-rank percentile of `sorted`, in ms.
    fn pct(sorted: &[f64], p: f64) -> f64 {
        if sorted.is_empty() {
            return f64::NAN;
        }
        let rank = ((sorted.len() as f64 * p / 100.0).ceil() as usize).clamp(1, sorted.len());
        sorted[rank - 1]
    }

    /// A field `name=<n>` of a turn line.
    fn turn_field(line: &str, name: &str) -> Option<f64> {
        let at = line.find(&format!(" {name}="))? + name.len() + 2;
        line[at..].split([' ', ',']).next()?.parse().ok()
    }

    /// `asks` a second of `ask(n)` on the user lane until `until`, each
    /// answer's time from its post, in ms.
    fn bench_asker(
        wake: data::Wake,
        until: Instant,
        offset: Duration,
        ask: impl Fn(u32) -> crate::wire::Request + Send + 'static,
    ) -> std::thread::JoinHandle<(Vec<f64>, usize)> {
        std::thread::spawn(move || {
            let every = Duration::from_secs(1) / BENCH_ASKS;
            let started = Instant::now() + offset;
            let (mut took, mut refused) = (Vec::new(), 0);
            for n in 0.. {
                let at = started + every * n;
                if at >= until {
                    break;
                }
                if let Some(wait) = at.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                let (reply, answer) = mpsc::sync_channel(1);
                let posted = Instant::now();
                wake.send_event(UserEvent::Wire {
                    request: ask(n),
                    reply,
                })
                .expect("the loop");
                let status = answer
                    .recv_timeout(Duration::from_secs(60))
                    .expect("answered")
                    .status;
                took.push(posted.elapsed().as_secs_f64() * 1000.0);
                refused += usize::from(status != 200);
            }
            (took, refused)
        })
    }

    /// The bench: forming ticks over nine loaded panes, each with an SMA, at
    /// each of [`BENCH_RUNS`] for [`BENCH_RUN`], while a read of `ui`, a read
    /// of the first pane's `chart/<pane>/view` (a tree read) and an
    /// `add_annotation` ride the user lane at [`BENCH_ASKS`] a second each;
    /// per rate, the answers' p50/p99 from post to reply, the turns over
    /// 16 ms, carried and conflated per turn, the longest message, and on
    /// a timed run the view read's and the verb's tree, the bars and points
    /// it copied, its stages and whole answer on the loop. One line of words
    /// and one `lane-bench-json` line a run.
    #[test]
    #[ignore = "a 60 s bench: cargo test -p taji --lib lane_bench -- --ignored --nocapture"]
    fn lane_bench_reads_and_verbs_under_ticks() {
        let logged = crate::logged();
        let build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        for (rate, timed) in BENCH_RUNS {
            let (mut rig, desk, panes) = bench_rig();
            let feed = rig.feed.clone();
            let from = logged.lock().unwrap().len();
            let level = log::max_level();
            if timed {
                log::set_max_level(log::LevelFilter::Debug);
            }
            // Every turn over a zero budget logs its line, the bench's record.
            telemetry::set_frame(Some(Duration::ZERO));
            let until = Instant::now() + BENCH_RUN;
            let ticker = std::thread::spawn(move || {
                let started = Instant::now();
                let every = Duration::from_secs(1).as_secs_f64() / rate as f64;
                let mut sent = 0u64;
                let mut at = vec![bench_bars(); BENCH_SYMBOLS.len()];
                let mut rolled = vec![started; BENCH_SYMBOLS.len()];
                while Instant::now() < until {
                    let due = (started.elapsed().as_secs_f64() / every) as u64;
                    while sent < due {
                        let n = (sent % BENCH_SYMBOLS.len() as u64) as usize;
                        let close = 100.5 + (sent as f64 / 7.0).sin();
                        let roll = rolled[n].elapsed() >= BENCH_ROLL;
                        let id = 100 + n as u64;
                        feed.send(bench_tick(BENCH_SYMBOLS[n], id, at[n], close, roll))
                            .expect("the feed");
                        if roll {
                            at[n] += 1;
                            rolled[n] = Instant::now();
                        }
                        sent += 1;
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
                sent as f64 / started.elapsed().as_secs_f64()
            });
            let reader = bench_asker(rig.app.wake.clone(), until, Duration::ZERO, |_| {
                bench_ask("GET", "/read/ui", &serde_json::Value::Null)
            });
            let view = format!("/read/desk/{desk}/chart/{}/view", panes[0]);
            let viewed = view.clone();
            let viewer = bench_asker(
                rig.app.wake.clone(),
                until,
                // A tree past 12.5 ms queues the verb behind this read; its wall time includes it.
                Duration::from_secs(1) / BENCH_ASKS / 4,
                move |_| bench_ask("GET", &viewed, &serde_json::Value::Null),
            );
            let path = format!("/verb/desk/{desk}/chart/{}/add_annotation", panes[0]);
            let posted = path.clone();
            let verber = bench_asker(
                rig.app.wake.clone(),
                until,
                Duration::from_secs(1) / BENCH_ASKS / 2,
                move |n| {
                    bench_ask(
                        "POST",
                        &posted,
                        &serde_json::json!({
                            "primitive": { "kind": "horizontal",
                                "payload": { "anchor": { "kind": "price_only",
                                    "price": 100.0 + f64::from(n) / 100.0 } } },
                            "style": { "color": "#3b82f6", "opacity": 0.8,
                                "width": "medium", "line_style": "solid" },
                            "scope": { "kind": "desk" },
                            "label": "lane_bench",
                        }),
                    )
                },
            );
            while !(ticker.is_finished()
                && reader.is_finished()
                && viewer.is_finished()
                && verber.is_finished())
            {
                assert!(rig.app.pass(&rig.events).is_none());
            }
            rig.app.turn();
            while !rig.app.backlog.is_empty() {
                rig.app.turn();
            }
            telemetry::set_frame(None);
            log::set_max_level(level);
            let ticked = ticker.join().expect("the ticker");
            let (mut reads, reads_refused) = reader.join().expect("the reader");
            let (mut views, views_refused) = viewer.join().expect("the viewer");
            let (mut verbs, verbs_refused) = verber.join().expect("the verber");
            reads.sort_by(f64::total_cmp);
            views.sort_by(f64::total_cmp);
            verbs.sort_by(f64::total_cmp);

            let lines: Vec<String> = logged.lock().unwrap()[from..]
                .iter()
                .filter(|line| line.starts_with("turn "))
                .cloned()
                .collect();
            let field = |name: &str| -> Vec<f64> {
                lines.iter().filter_map(|l| turn_field(l, name)).collect()
            };
            let mut turn_ms: Vec<f64> = lines
                .iter()
                .filter_map(|l| l.split(' ').nth(1)?.parse().ok())
                .collect();
            turn_ms.sort_by(f64::total_cmp);
            let (drained, carried, conflated) =
                (field("drained"), field("carried"), field("conflated"));
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
            let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
            let longest = lines
                .iter()
                .filter_map(|l| {
                    let at = l.find(" longest=")? + 9;
                    let mut words = l[at..].split(' ');
                    let kind = words.next()?.to_string();
                    Some((kind, words.next()?.parse::<f64>().ok()?))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let over = turn_ms.iter().filter(|&&ms| ms > 16.0).count();
            // A wire line's `<p50 ms>` per field, and per stage of `stages=`.
            let on_loop = |prefix: &str| -> serde_json::Value {
                let wired: Vec<String> = logged.lock().unwrap()[from..]
                    .iter()
                    .filter(|line| line.starts_with(prefix))
                    .cloned()
                    .collect();
                let p = |mut ms: Vec<f64>| -> serde_json::Value {
                    ms.sort_by(f64::total_cmp);
                    if ms.is_empty() {
                        return serde_json::Value::Null;
                    }
                    serde_json::json!({ "n": ms.len(), "p50_ms": pct(&ms, 50.0), "p99_ms": pct(&ms, 99.0) })
                };
                let field =
                    |name: &str| p(wired.iter().filter_map(|l| turn_field(l, name)).collect());
                let mut stages: Vec<(String, Vec<f64>)> = Vec::new();
                for line in &wired {
                    let Some(at) = line.find(" stages=") else {
                        continue;
                    };
                    for pair in line[at + 8..].split(' ').next().unwrap_or("").split(',') {
                        let Some((name, ms)) = pair.split_once(':') else {
                            continue;
                        };
                        let Ok(ms) = ms.parse::<f64>() else { continue };
                        match stages.iter_mut().find(|(n, _)| n == name) {
                            Some((_, v)) => v.push(ms),
                            None => stages.push((name.to_string(), vec![ms])),
                        }
                    }
                }
                serde_json::json!({
                    "tree": field("tree"),
                    "total": field("total"),
                    "copied": field("copied"),
                    "points_copied": field("points_copied"),
                    "stages": stages.into_iter().map(|(n, v)| (n, p(v))).collect::<serde_json::Map<_, _>>(),
                })
            };
            let verb_on_loop = on_loop(&format!("wire POST {path} "));
            let view_on_loop = on_loop(&format!("wire GET {view} "));
            if timed {
                println!(
                    "lane bench ({build}) {rate}/s timed: on the loop, add_annotation {verb_on_loop}, chart view {view_on_loop}"
                );
            }
            let summary = serde_json::json!({
                "build": build,
                "timed": timed,
                "add_annotation_on_loop": verb_on_loop,
                "chart_view_on_loop": view_on_loop,
                "rate": rate,
                "ticked_per_s": ticked,
                "seconds": BENCH_RUN.as_secs(),
                "panes": BENCH_SYMBOLS.len(),
                "bars_per_pane": bench_bars(),
                "indicators_per_pane": 1,
                "read_ui": { "n": reads.len(), "refused": reads_refused,
                    "p50_ms": pct(&reads, 50.0), "p99_ms": pct(&reads, 99.0),
                    "max_ms": max(&reads) },
                "chart_view": { "n": views.len(), "refused": views_refused,
                    "p50_ms": pct(&views, 50.0), "p99_ms": pct(&views, 99.0),
                    "max_ms": max(&views) },
                "add_annotation": { "n": verbs.len(), "refused": verbs_refused,
                    "p50_ms": pct(&verbs, 50.0), "p99_ms": pct(&verbs, 99.0),
                    "max_ms": max(&verbs) },
                "turns": { "n": turn_ms.len(), "over_16_ms": over,
                    "p50_ms": pct(&turn_ms, 50.0), "p99_ms": pct(&turn_ms, 99.0),
                    "max_ms": max(&turn_ms) },
                "drained_per_turn": { "mean": mean(&drained), "max": max(&drained),
                    "total": drained.iter().sum::<f64>() },
                "carried_per_turn": { "mean": mean(&carried), "max": max(&carried) },
                "conflated_per_turn": { "mean": mean(&conflated), "max": max(&conflated),
                    "total": conflated.iter().sum::<f64>() },
                "longest": longest.as_ref().map(|(kind, ms)| serde_json::json!({ "kind": kind, "ms": ms })),
            });
            let bars = bench_bars();
            println!(
                "lane bench ({build}) {rate}/s (sent {ticked:.0}/s) {}s, {} panes x {bars} bars, 1 SMA each: \
                 read/ui p50 {:.2} p99 {:.2} ms (n {}, refused {reads_refused}); \
                 chart view p50 {:.2} p99 {:.2} ms (n {}, refused {views_refused}); \
                 add_annotation p50 {:.2} p99 {:.2} ms (n {}, refused {verbs_refused}); \
                 turns {} over 16 ms {over}, p99 {:.2} max {:.2} ms; \
                 drained/turn {:.1}; carried/turn mean {:.1} max {:.0}; conflated/turn mean {:.1} max {:.0} total {:.0}; \
                 longest {:?}",
                BENCH_RUN.as_secs(),
                BENCH_SYMBOLS.len(),
                pct(&reads, 50.0),
                pct(&reads, 99.0),
                reads.len(),
                pct(&views, 50.0),
                pct(&views, 99.0),
                views.len(),
                pct(&verbs, 50.0),
                pct(&verbs, 99.0),
                verbs.len(),
                turn_ms.len(),
                pct(&turn_ms, 99.0),
                max(&turn_ms),
                mean(&drained),
                mean(&carried),
                max(&carried),
                mean(&conflated),
                max(&conflated),
                conflated.iter().sum::<f64>(),
                longest,
            );
            println!("lane-bench-json {summary}");
            assert_eq!(
                reads_refused + views_refused + verbs_refused,
                0,
                "every ask answered 200"
            );
        }
    }
}

/// The lazy root over the App: which fields a route builds, `link`'s memo and
/// what dirties it.
#[cfg(test)]
mod lazy_root_tests {
    use super::app_fixture::{ask, got, serve_through};
    use super::*;
    use serde_json::{Value, json};
    use taji_plugin::DeskMove;

    /// The rig's `/ws/live` door frames a verb's change as the socket does:
    /// `hello`, then `changed` envelopes naming the paths the verb moved, in
    /// order; its two changes may share a frame or not, as frames are paced by
    /// time, not by verb.
    #[test]
    fn a_verbs_changed_frame_arrives_on_the_live_door() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut live = rig.live();
        let hello = live.next(app_fixture::HANG).expect("the hello");
        assert_eq!(hello["type"], "hello", "{hello}");
        let path = format!("/verb/desk/{id}/chart/add_annotation");
        let reply = rig.answer(&ask("POST", &path, &annotation(150.0)));
        let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(reply.status, 200, "{answer}");
        let mut paths = Vec::new();
        while paths.len() < 2 {
            let frame = live.next(app_fixture::HANG).expect("a frame");
            assert_eq!(frame["type"], "changed", "{frame}");
            paths.extend(frame["paths"].as_array().expect("paths").iter().cloned());
        }
        assert_eq!(
            Value::from(paths),
            json!([{ "path": answer["node"] }, { "path": format!("desk/{id}/undo") }])
        );
    }

    /// A seat leaves the door's plane the seated state's, as `run` seats it.
    #[test]
    fn a_rig_seat_hands_the_door_the_seated_plane() {
        let plane = |rig: &app_fixture::Rig| {
            (
                std::sync::Arc::as_ptr(&rig.native().hub()).cast::<()>(),
                std::sync::Arc::as_ptr(&rig.trading().plane()).cast::<()>(),
            )
        };
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        taji_trading::accounts::ensure_sim(rig.state()).expect("the sim row");
        let (before, _) = plane(&rig);
        rig.seat();
        let (door, seated) = plane(&rig);
        assert_eq!(door, seated, "the door reads the seated plane");
        assert_ne!(door, before);
        rig.seat();
        let (door, seated) = plane(&rig);
        assert_eq!(door, seated, "a seat re-seats the door's plane");
    }

    fn annotation(price: f64) -> Value {
        json!({
            "primitive": { "kind": "horizontal",
                "payload": { "anchor": { "kind": "price_only", "price": price } } },
            "style": { "color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid" },
            "scope": { "kind": "desk" },
            "label": "resistance",
        })
    }

    /// A link that lands while a boot flies,
    /// here one that never lands, answers within the 500 ms budget with its
    /// minted row as the node says it now: `connecting`, not `unbound`.
    #[test]
    fn a_link_answers_connecting_while_a_flight_is_up() {
        let state = tempfile::tempdir().expect("a state dir");
        let sim = taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        rig.app.trading = crate::trading::TradingState::flying(vec![sim]);
        let pending = rig
            .app
            .linking
            .begin("venue/link", "alpaca", None)
            .expect("the lock");

        let landed = Instant::now();
        taji_trading::accounts::mint(
            state.path(),
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let tokio = rig.app.tokio_handle.clone();
        rig.app.trading.vault_opened_at(
            taji_trading::accounts::read_all(state.path()),
            state.path(),
            &tokio,
        );
        rig.seat_link(state.path());
        rig.app
            .link_answered(taji_alpaca::venue(), "alpaca", landed);

        let reply = pending
            .try_recv()
            .expect("the 200 as the seal lands, inside the 500 ms budget, the boot still flying");
        assert_eq!(reply.status, 200);
        let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(
            body["accounts"],
            json!([{ "id": "alpaca_paper_pa1", "state": "connecting", "bound": false,
                "reason": "connecting to alpaca", "settling": false }]),
            "{body}"
        );
    }

    /// A plugin of one held sign, `link/signs/<name>/sign`: the sign named
    /// `a` waits for `gate` when there is one, then panics when `panics`.
    struct Signs {
        gate: Option<std::sync::Arc<tokio::sync::Notify>>,
        panics: bool,
    }

    struct Sign {
        gate: Option<std::sync::Arc<tokio::sync::Notify>>,
        panics: bool,
    }

    #[async_trait::async_trait]
    impl taji_plugin::Verb for Sign {
        async fn call(
            &self,
            call: taji_plugin::Call,
            _: &taji_plugin::Cx,
        ) -> Result<Value, taji_plugin::Refusal> {
            if call.bindings["name"] == "a"
                && let Some(gate) = &self.gate
            {
                gate.notified().await;
                assert!(!self.panics, "the sign broke");
            }
            Ok(json!({}))
        }
    }

    impl taji_plugin::Plugin for Signs {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse(
                r#"
id = "signs"
name = "Signs"
version = "0.1.0"
claims = ["link/signs"]

[[kernel.verbs]]
route = "link/signs/{name}/sign"
name = "signs_sign"
scopes = ["local", "agent", "page"]
description = "Signs."
schema = { type = "object" }
held = true
"#,
            )
        }
        fn build(&self, k: &mut taji_plugin::Build) {
            k.verb(
                "link/signs/{name}/sign",
                Sign {
                    gate: self.gate.clone(),
                    panics: self.panics,
                },
            );
        }
    }

    /// A compiled-in plugin of the id it holds declaring `notices` when it
    /// says so, which builds nothing.
    struct Rows(&'static str, bool);

    impl taji_plugin::Plugin for Rows {
        fn manifest(&self) -> taji_plugin::Manifest {
            let toml = format!(
                "id = \"{}\"\nname = \"Rows\"\nversion = \"0.1.0\"\nnotices = {}\n",
                self.0, self.1
            );
            taji_plugin::Manifest::parse(&toml)
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
    }

    /// A plugin's `Event` frame lands in the boot's events log as a `plugin`
    /// row naming its plugin and node, its account handle named as the
    /// loop's own link lists it, and a toast only for a plugin declaring
    /// `notices`.
    #[test]
    fn a_plugins_event_frame_lands_in_the_events_log() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let mut rig = app_fixture::app(Desks::empty());
        rig.seat_link(state.path());
        rig.plug(vec![
            std::sync::Arc::new(Rows("breakout", false)),
            std::sync::Arc::new(Rows("taji-gex", true)),
        ]);
        let event = |account: Option<&str>| taji_plugin::Frame::Event {
            title: "breakout halted".into(),
            words: Some("daily loss".into()),
            node: Some("desk/alpha/things/breakout".into()),
            notice: true,
            account: account.map(str::to_string),
        };
        let (breakout, gex) = (crate::plugin::PluginId(0), crate::plugin::PluginId(1));
        rig.app
            .plugin_frames(breakout, vec![event(Some("taji_sim"))]);
        rig.app.plugin_frames(gex, vec![event(None)]);
        let reply = rig.app.events.read(None);
        let rows: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        let row = |i: usize| {
            let row = &rows["rows"][i];
            (
                &row["kind"],
                &row["plugin"],
                &row["node"],
                &row["title"],
                &row["notice"],
            )
        };
        let node = json!("desk/alpha/things/breakout");
        let (plugin, title) = (json!("plugin"), json!("breakout halted"));
        assert_eq!(
            row(0),
            (&plugin, &json!("breakout"), &node, &title, &json!(false)),
            "{rows}"
        );
        assert_eq!(
            row(1),
            (&plugin, &json!("taji-gex"), &node, &title, &json!(true)),
            "{rows}"
        );
        let account = &rows["rows"][0]["account"];
        assert_eq!(
            (&account["id"], &account["live"]),
            (&json!("taji_sim"), &json!(false)),
            "{rows}"
        );
        assert_eq!(rows["rows"][1]["account"], Value::Null, "{rows}");
    }

    /// A plugin of one Desk node, `desk/{desk}/seats`, reading `[]` for
    /// every Desk.
    struct DeskNode;

    impl taji_plugin::Plugin for DeskNode {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse(
                r#"
id = "desk_node"
name = "Desk node"
version = "0.1.0"
claims = ["seats"]

[[kernel.nodes]]
path = "desk/{desk}/seats"
description = "a Desk's seats"

[[kernel.verbs]]
route = "desk/{desk}/seats/take"
description = "Takes a seat."
schema = { type = "object" }
"#,
            )
        }
        fn build(&self, k: &mut taji_plugin::Build) {
            k.node("desk/{desk}/seats", |_| Some(Ok(json!([]))));
            k.verb("desk/{desk}/seats/take", Take);
        }
    }

    struct Take;
    #[taji_plugin::async_trait]
    impl taji_plugin::Verb for Take {
        async fn call(
            &self,
            call: taji_plugin::Call,
            _: &taji_plugin::Cx,
        ) -> Result<Value, taji_plugin::Refusal> {
            Ok(json!({ "desk": call.bindings["desk"] }))
        }
    }

    /// Each Desk move it is told, in order.
    #[derive(Default)]
    struct Told(std::sync::Mutex<Vec<taji_plugin::DeskMove>>);

    impl taji_plugin::Plugin for Told {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse("id = \"told\"\nname = \"Told\"\nversion = \"0.1.0\"\n")
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
        fn on_desk(&self, mv: &taji_plugin::DeskMove, _: &mut taji_plugin::Emit) {
            self.0.lock().unwrap().push(mv.clone());
        }
    }

    /// A rig over `desks` with [`DeskNode`] and a [`Told`] plugged.
    fn told(desks: Desks) -> (app_fixture::Rig, std::sync::Arc<Told>) {
        let mut rig = app_fixture::app(desks);
        let told = std::sync::Arc::new(Told::default());
        rig.plug(vec![std::sync::Arc::new(DeskNode), told.clone()]);
        (rig, told)
    }

    /// `POST /verb/desk/<desk>/seats/take` as the wire answers it.
    fn take(rig: &mut app_fixture::Rig, desk: &str) -> (u16, Value) {
        let path = format!("/verb/desk/{desk}/seats/take");
        let reply = rig.answer(&ask("POST", &path, &json!({}))).settled();
        (
            reply.status,
            serde_json::from_slice(&reply.body).expect("json"),
        )
    }

    /// A fresh boot's Desk lists the first watchlist; a `desks/new` one lists nothing.
    #[test]
    fn the_first_desk_lists_the_first_watchlist() {
        let mut rig = app_fixture::app(Desks::empty());
        rig.app.first_desk().expect("the first Desk");
        let listed = |rig: &app_fixture::Rig| -> Vec<String> {
            let desk = rig.app.desks.active().expect("an active Desk");
            desk.watchlist.iter().map(ToString::to_string).collect()
        };
        assert_eq!(listed(&rig), FIRST_WATCHLIST);
        let plain = crate::wire::Founded::Plain;
        (rig.app.found_desk(None, None, plain, false)).expect("a plain Desk");
        assert_eq!(listed(&rig), Vec::<String>::new());
    }

    /// A Desk with no directory is in the registry's set: its verbs answer.
    #[test]
    fn a_stateless_desk_verb_reaches_its_plugin() {
        let (mut rig, told) = told(Desks::empty());
        let plain = crate::wire::Founded::Plain;
        let founded = rig
            .app
            .found_desk(None, None, plain, false)
            .expect("a plain Desk");
        let id = founded.desk.expect("made");
        assert!(rig.app.desks_root.is_none(), "no directory");
        assert_eq!(take(&mut rig, &id), (200, json!({ "desk": id })));
        let desk = id.parse().expect("a Desk id");
        let deleted = rig.app.wire_verb(crate::wire::AppVerb::Delete { desk });
        assert!(deleted.is_ok(), "deleted");
        assert_eq!(take(&mut rig, &id).0, 404, "deleted, so no longer held");
        let moves = [DeskMove::Made(id.clone()), DeskMove::Deleted(id)];
        assert_eq!(*told.0.lock().unwrap(), moves);
    }

    /// Each Desk move it is told, with the directory the door held for it then.
    struct Dirs {
        native: std::sync::Arc<crate::native::Native>,
        seen: std::sync::Mutex<Vec<(DeskMove, Option<std::path::PathBuf>)>>,
    }

    impl taji_plugin::Plugin for Dirs {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse("id = \"dirs\"\nname = \"Dirs\"\nversion = \"0.1.0\"\n")
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
        fn on_desk(&self, mv: &taji_plugin::DeskMove, _: &mut taji_plugin::Emit) {
            let (DeskMove::Made(id) | DeskMove::Restored(id) | DeskMove::Deleted(id)) = mv;
            let dir = self.native.desk_dir(id.parse().expect("a Desk id"));
            self.seen.lock().unwrap().push((mv.clone(), dir));
        }
    }

    /// A Desk made with a directory is told its plugins once the door holds
    /// that directory, as a restored one is.
    #[test]
    fn a_made_desks_plugins_hear_it_after_its_directory() {
        let root = tempfile::tempdir().expect("a desks root");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        let dirs = std::sync::Arc::new(Dirs {
            native: rig.native(),
            seen: std::sync::Mutex::default(),
        });
        rig.plug(vec![dirs.clone()]);
        let plain = crate::wire::Founded::Plain;
        let founded = rig
            .app
            .found_desk(None, None, plain, false)
            .expect("a plain Desk");
        let id = founded.desk.expect("made");
        let made = rig.native().desk_dir(id.parse().expect("a Desk id"));
        assert!(made.is_some(), "a directory");
        assert_eq!(*dirs.seen.lock().unwrap(), [(DeskMove::Made(id), made)]);
    }

    /// A plugin's pushed search text scores its Desk in `desks?q=`, and the
    /// row shows its `found` under the plugin's id.
    #[test]
    fn a_pushed_search_text_scores_its_desk() {
        let root = tempfile::tempdir().expect("a desks root");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        rig.plug(vec![std::sync::Arc::new(Told::default())]);
        let plain = || crate::wire::Founded::Plain;
        let mut made = || {
            let founded = (rig.app.found_desk(None, None, plain(), false)).expect("a plain Desk");
            founded.desk.expect("made")
        };
        let (flip, other) = (made(), made());
        let search = taji_plugin::Frame::Search {
            desk: flip.clone(),
            texts: vec!["gamma flip at 5000".into()],
            found: Some("flip".into()),
        };
        rig.app
            .plugin_frames(crate::plugin::PluginId(0), vec![search]);
        let reply = rig
            .answer(&ask("GET", "/read/desks?q=gamma", &Value::Null))
            .settled();
        let rows: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        let ids: Vec<&Value> = (rows.as_array().expect("rows").iter())
            .map(|row| &row["id"])
            .collect();
        assert_eq!(ids, [&json!(flip)], "{rows}");
        assert_eq!(rows[0]["told"], json!("flip"), "{rows}");
        assert_ne!(flip, other);
    }

    /// A Desk with no directory is searched by its id as any other is.
    #[test]
    fn a_pushed_search_text_scores_a_desk_with_no_directory() {
        let mut rig = app_fixture::app(Desks::empty());
        rig.plug(vec![std::sync::Arc::new(Told::default())]);
        let plain = crate::wire::Founded::Plain;
        let founded = (rig.app.found_desk(None, None, plain, false)).expect("a plain Desk");
        let desk = founded.desk.expect("made");
        assert!(rig.app.desks_root.is_none(), "no directory");
        let search = taji_plugin::Frame::Search {
            desk: desk.clone(),
            texts: vec!["gamma".into()],
            found: Some("flip".into()),
        };
        (rig.app).plugin_frames(crate::plugin::PluginId(0), vec![search]);
        let reply = rig
            .answer(&ask("GET", "/read/desks?q=gamma", &Value::Null))
            .settled();
        let rows: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(rows[0]["id"], json!(desk), "{rows}");
        assert_eq!(rows[0]["told"], json!("flip"), "{rows}");
    }

    /// A compiled-in plugin of the id it holds, which builds nothing.
    struct Bare(&'static str);

    impl taji_plugin::Plugin for Bare {
        fn manifest(&self) -> taji_plugin::Manifest {
            let toml = format!(
                "id = \"{}\"\nname = \"Bare\"\nversion = \"0.1.0\"\n",
                self.0
            );
            taji_plugin::Manifest::parse(&toml)
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
    }

    /// P9: a plugin whose id is one of a ranked Desk row's own members
    /// never replaces that member with its `found`.
    #[test]
    fn a_search_found_never_replaces_a_desk_rows_own_key() {
        let root = tempfile::tempdir().expect("a desks root");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        rig.plug(vec![
            std::sync::Arc::new(Bare("id")),
            std::sync::Arc::new(Bare("name")),
        ]);
        let plain = || crate::wire::Founded::Plain;
        let mut made = || {
            let founded = (rig.app.found_desk(None, None, plain(), false)).expect("a plain Desk");
            founded.desk.expect("made")
        };
        let (mine, other) = (made(), made());
        for (slot, found) in [(0, other.clone()), (1, "Theirs".to_string())] {
            let search = taji_plugin::Frame::Search {
                desk: mine.clone(),
                texts: vec!["gamma".into()],
                found: Some(found),
            };
            (rig.app).plugin_frames(crate::plugin::PluginId(slot), vec![search]);
        }
        let reply = rig
            .answer(&ask("GET", "/read/desks?q=gamma", &Value::Null))
            .settled();
        let rows: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(rows[0]["id"], json!(mine), "{rows}");
        assert_eq!(rows[0]["name"], Value::Null, "{rows}");
    }

    /// A pushed field is read when its node is: neither a root nor a Desk
    /// summary field frames a path, so no read under `desk/<id>` goes stale.
    #[test]
    fn a_pushed_field_frames_nothing() {
        let mut rig = app_fixture::app(Desks::empty());
        rig.plug(vec![std::sync::Arc::new(crate::plugin::tests::Pushes)]);
        let plain = crate::wire::Founded::Plain;
        let founded = (rig.app.found_desk(None, None, plain, false)).expect("a plain Desk");
        let desk = founded.desk.expect("made");
        let mut heard = rig.app.changes.subscribe();
        let mut framed = || -> Vec<String> {
            std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some(path),
                    _ => None,
                })
                .collect()
        };
        let node = format!("desk/{desk}");
        let field = |node: &str, key: &str, value| taji_plugin::Frame::Field {
            node: node.to_string(),
            key: key.to_string(),
            value,
        };
        let pushes = crate::plugin::PluginId(0);
        let frames = vec![
            field("", "pushes", json!(1)),
            field(&node, "pushes_n", json!(2)),
        ];
        rig.app.plugin_frames(pushes, frames);
        assert_eq!(framed(), Vec::<String>::new());
        assert_eq!(rig.app.plugins.fields(""), [("pushes", json!(1))]);
        assert_eq!(rig.app.plugins.fields(&node), [("pushes_n", json!(2))]);
        rig.app
            .plugin_frames(pushes, vec![taji_plugin::Frame::Cleared]);
        assert_eq!(framed(), Vec::<String>::new(), "cleared");
        assert_eq!(rig.app.plugins.fields(&node), []);
    }

    /// The chains a plugin asks held reach the recorder and outlive its process.
    #[test]
    fn a_plugins_recorded_chains_outlive_its_process() {
        let mut rig = app_fixture::app(Desks::empty());
        rig.plug(vec![std::sync::Arc::new(crate::plugin::tests::Pushes)]);
        let spy: taji_brokerage::Subject = "equity:SPY".parse().expect("an item");
        let pushes = crate::plugin::PluginId(0);
        let record = taji_plugin::Frame::Record(vec![spy.clone()]);
        rig.app.plugin_frames(pushes, vec![record]);
        assert_eq!(
            rig.app.plugins.recorded(),
            std::slice::from_ref(&spy),
            "recorded"
        );
        rig.app
            .plugin_frames(pushes, vec![taji_plugin::Frame::Cleared]);
        assert_eq!(rig.app.plugins.recorded(), [spy], "cleared");
    }

    /// A plugin's `changed` frame drops its pulled reads under the path.
    #[test]
    fn a_plugins_changed_frame_drops_its_pulled_reads() {
        let mut rig = app_fixture::app(Desks::empty());
        let pulls = std::sync::Arc::default();
        rig.plug(vec![std::sync::Arc::new(crate::plugin::tests::Levels(
            pulls,
        ))]);
        let plain = crate::wire::Founded::Plain;
        let founded = (rig.app.found_desk(None, None, plain, false)).expect("a plain Desk");
        let desk = founded.desk.expect("made");
        let path = format!("desk/{desk}/levels/at");
        let pull = |app: &App| crate::plugin::tests::pulled(&app.plugins, &path);
        assert_eq!([pull(&rig.app), pull(&rig.app)], [json!(1), json!(1)]);
        let changed = taji_plugin::Frame::Changed(format!("desk/{desk}"));
        (rig.app).plugin_frames(crate::plugin::PluginId(0), vec![changed]);
        assert_eq!(pull(&rig.app), json!(2));
    }

    /// A plugin unseated with busy items pushed frames `busy` once the loop
    /// hears it moved, and Quit's list no longer names them.
    #[test]
    fn an_unseated_plugins_busy_items_frame_busy() {
        use crate::plugin::tests::{levels, of};
        let mut rig = app_fixture::app(Desks::empty());
        let registry = crate::plugin::Registry::new(&rig.app.wake, None);
        let installed = crate::plugin::Origin {
            source: crate::plugin::PluginSource::Installed,
            ..crate::plugin::Origin::default()
        };
        (registry.seat(of(&levels("bought")), None, None, installed)).expect("seated");
        rig.app.plugins = std::sync::Arc::new(registry);
        let mut heard = rig.app.changes.subscribe();
        let mut framed = || -> Vec<String> {
            std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some(path),
                    _ => None,
                })
                .collect()
        };
        let busy = taji_plugin::Frame::Busy(vec!["backfill SPY".into()]);
        rig.app
            .plugin_frames(crate::plugin::PluginId(0), vec![busy]);
        assert_eq!(framed(), ["busy"]);
        assert!(rig.app.plugins.unseat("bought").is_none(), "no process");
        rig.event(UserEvent::PluginsMoved { charts: false });
        assert!(framed().contains(&"busy".to_string()));
        let reply = rig
            .answer(&ask("GET", "/read/busy", &Value::Null))
            .settled();
        let read: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(read["running"], json!([]), "{read}");
        rig.event(UserEvent::PluginsMoved { charts: false });
        assert!(!framed().contains(&"busy".to_string()), "framed once");
    }

    /// A rig whose active Desk holds one subscribed chart, its plugins a
    /// registry posting to the loop; the chart's pane id.
    fn charted() -> (app_fixture::Rig, PaneId) {
        let (desks, pane) = crate::fake::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        rig.app.plugins = std::sync::Arc::new(crate::plugin::Registry::new(&rig.app.wake, None));
        rig.app.resubscribe_chart_panes();
        (rig, pane)
    }

    /// The `request_id` of the subscription chart `pane` holds.
    fn held_request(rig: &app_fixture::Rig, pane: PaneId) -> u64 {
        let grid = rig.app.desks.active().and_then(|d| d.layout.as_grid());
        (grid.and_then(|g| g.chart_pane(pane)))
            .and_then(taji_chart::ChartPane::pipeline_request_id)
            .expect("the chart subscribed")
    }

    /// The one `PluginsMoved` the registry posted, heard by the loop.
    fn hear_moved(rig: &mut app_fixture::Rig) {
        let moved: Vec<UserEvent> = (rig.events.try_iter())
            .filter(|e| matches!(e, UserEvent::PluginsMoved { .. }))
            .collect();
        assert_eq!(moved.len(), 1, "{moved:?}");
        moved.into_iter().for_each(|e| rig.event(e));
    }

    /// `plugin` seated as an installed one, the loop told.
    fn seat_heard(rig: &mut app_fixture::Rig, plugin: std::sync::Arc<dyn taji_plugin::Plugin>) {
        let installed = crate::plugin::Origin {
            source: crate::plugin::PluginSource::Installed,
            ..crate::plugin::Origin::default()
        };
        (rig.app.plugins.seat(plugin, None, None, installed)).expect("seated");
        hear_moved(rig);
    }

    /// A seat leaves the active Desk's chart on its subscription unless the
    /// plugin seated serves a chart's series, as a bars source does.
    #[test]
    fn a_source_less_seat_leaves_the_chart_and_a_bars_source_reloads_it() {
        let (mut rig, pane) = charted();
        let first = held_request(&rig, pane);
        seat_heard(
            &mut rig,
            crate::plugin::tests::of(&crate::plugin::tests::levels("bought")),
        );
        assert_eq!(held_request(&rig, pane), first, "a source-less seat");
        seat_heard(
            &mut rig,
            std::sync::Arc::new(crate::plugin::tests::Feedy("bars")),
        );
        assert_ne!(held_request(&rig, pane), first, "a bars source seated");
    }

    /// A quotes source seated loads the charts afresh: a spread's live side
    /// opens on quotes once, when its series loads.
    #[test]
    fn a_quotes_source_seated_reloads_the_chart() {
        let (mut rig, pane) = charted();
        let first = held_request(&rig, pane);
        seat_heard(
            &mut rig,
            std::sync::Arc::new(crate::plugin::tests::Feedy("quotes")),
        );
        assert_ne!(held_request(&rig, pane), first);
    }

    /// A bars source unseated loads the charts afresh, off the hub without it.
    #[test]
    fn a_bars_source_unseated_reloads_the_chart() {
        let (mut rig, pane) = charted();
        seat_heard(
            &mut rig,
            std::sync::Arc::new(crate::plugin::tests::Feedy("bars")),
        );
        let seated = held_request(&rig, pane);
        assert!(rig.app.plugins.unseat("feedy").is_none(), "no process");
        hear_moved(&mut rig);
        assert_ne!(held_request(&rig, pane), seated);
    }

    /// A plugin's busy items read into the root's `busy` behind its id, and
    /// each move of them, a clear included, frames `busy`; a repeat does not.
    #[test]
    fn busy_items_are_prefixed_and_framed() {
        let (mut rig, _) = told(Desks::empty());
        let mut heard = rig.app.changes.subscribe();
        let mut framed = || -> Vec<String> {
            std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some(path),
                    _ => None,
                })
                .collect()
        };
        let told = crate::plugin::PluginId(1);
        let busy = || taji_plugin::Frame::Busy(vec!["backfill SPY".into()]);
        rig.app.plugin_frames(told, vec![busy()]);
        assert_eq!(framed(), ["busy"]);
        let reply = rig
            .answer(&ask("GET", "/read/busy", &Value::Null))
            .settled();
        let read: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(read["running"], json!(["told: backfill SPY"]), "{read}");
        rig.app.plugin_frames(told, vec![busy()]);
        assert_eq!(framed(), Vec::<String>::new(), "unmoved");
        rig.app
            .plugin_frames(told, vec![taji_plugin::Frame::Cleared]);
        assert_eq!(framed(), ["busy"]);
        let reply = rig
            .answer(&ask("GET", "/read/busy", &Value::Null))
            .settled();
        let read: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(read["running"], json!([]), "{read}");
    }

    /// A Desk the boot restores is told its plugins after the swap, and in the set.
    #[test]
    fn a_restored_desk_is_told_and_in_the_set() {
        let (desks, _) = crate::fake::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let root = tempfile::tempdir().expect("a desks root");
        crate::desks_dir::create(root.path(), desks.active().unwrap()).expect("its directory");
        let (mut rig, told) = told(Desks::empty());
        rig.app
            .restore_desks(crate::desks_dir::load(root.path()), Some(id), 800.0, 600.0);
        let id = id.to_string();
        assert_eq!(*told.0.lock().unwrap(), [DeskMove::Restored(id.clone())]);
        assert_eq!(take(&mut rig, &id), (200, json!({ "desk": id })));
    }

    /// The snapshot boot's Desk is the list, so its verbs answer.
    #[test]
    fn a_snapshot_boots_own_desk_is_in_the_set() {
        let snapshot = tempfile::tempdir().expect("a snapshot dir");
        crate::tree::tests::tree()
            .write(snapshot.path(), None)
            .expect("written");
        let (mut rig, told) = told(Desks::empty());
        assert!(rig.app.boot_snapshot(snapshot.path(), 800.0, 600.0));
        let id = crate::tree::tests::desk_id().to_string();
        assert_eq!(take(&mut rig, &id), (200, json!({ "desk": id })));
        assert!(told.0.lock().unwrap().is_empty(), "a seed tells no plugin");
    }

    /// A Desk the desks directory holds but a snapshot boot does not
    /// restore is not in the set: the set is the list, not the directories.
    #[test]
    fn a_snapshot_boots_unrestored_desk_is_not_in_the_set() {
        let (root, snapshot) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (desks, _) = crate::fake::stack_with_pane("equity:AAPL");
        let kept = desks.active().expect("a Desk");
        crate::desks_dir::create(root.path(), kept).expect("its directory");
        crate::tree::tests::tree()
            .write(snapshot.path(), None)
            .expect("written");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        rig.app.loaded_desks = crate::desks_dir::load(root.path());
        rig.plug(vec![std::sync::Arc::new(DeskNode)]);
        assert!(rig.app.boot_snapshot(snapshot.path(), 800.0, 600.0));
        let id = crate::tree::tests::desk_id().to_string();
        assert_eq!(take(&mut rig, &id).0, 200);
        let unrestored = kept.id.to_string();
        let (status, body) = take(&mut rig, &unrestored);
        assert_eq!((status, &body["error"]), (404, &json!("no_node")));
    }

    /// A compiled-in plugin, `desk_records` as the bool says.
    struct Keeps(&'static str, bool);

    impl taji_plugin::Plugin for Keeps {
        fn manifest(&self) -> taji_plugin::Manifest {
            let (id, records) = (self.0, self.1);
            taji_plugin::Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"Keeps\"\nversion = \"0.1.0\"\ndesk_records = {records}\n"
            ))
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
    }

    /// Plugin `id`'s records folder for `desk` under `state`.
    fn records(state: &std::path::Path, id: &str, desk: &str) -> std::path::PathBuf {
        state
            .join("plugins")
            .join(id)
            .join("data")
            .join("desks")
            .join(desk)
    }

    /// A plain Desk made through `desks/new`: its id.
    fn made(rig: &mut app_fixture::Rig) -> String {
        let plain = crate::wire::Founded::Plain;
        let founded = rig.app.found_desk(None, None, plain, false);
        founded.expect("a plain Desk").desk.expect("made")
    }

    /// A plugin keeping records gets a folder for each Desk with a directory:
    /// at its seat, at each Desk made and at each restored; a plugin not
    /// keeping them, and a Desk with no directory, get none.
    #[test]
    fn a_seated_plugin_gets_a_folder_for_each_desk() {
        let root = tempfile::tempdir().expect("a desks root");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        let before = made(&mut rig);
        rig.plug(vec![
            std::sync::Arc::new(Keeps("keeps", true)),
            std::sync::Arc::new(Keeps("plain", false)),
        ]);
        rig.app.seat_records();
        let after = made(&mut rig);
        let state = rig.state().to_path_buf();
        for desk in [&before, &after] {
            assert!(records(&state, "keeps", desk).is_dir(), "{desk}'s folder");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(records(&state, "keeps", desk)).unwrap();
                assert_eq!(mode.permissions().mode() & 0o077, 0, "owner-only");
            }
            assert!(!records(&state, "plain", desk).exists(), "not kept");
        }

        let (desks, _) = crate::fake::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let kept = tempfile::tempdir().expect("a desks root");
        crate::desks_dir::create(kept.path(), desks.active().unwrap()).expect("its directory");
        let mut rig = app_fixture::app(Desks::empty());
        rig.plug(vec![std::sync::Arc::new(Keeps("keeps", true))]);
        rig.app
            .restore_desks(crate::desks_dir::load(kept.path()), Some(id), 800.0, 600.0);
        let state = rig.state().to_path_buf();
        assert!(
            records(&state, "keeps", &id.to_string()).is_dir(),
            "restored"
        );
        let stateless = made(&mut rig);
        assert!(
            !records(&state, "keeps", &stateless).exists(),
            "no directory"
        );
    }

    /// A recorded delete removes that Desk's folder under every plugin's
    /// directory on disk, a plugin no longer seated included, and no other.
    #[test]
    fn deleting_a_desk_removes_each_plugins_folder_seated_or_not() {
        let root = tempfile::tempdir().expect("a desks root");
        let mut rig = app_fixture::app(Desks::empty());
        rig.keep_at(root.path());
        rig.plug(vec![std::sync::Arc::new(Keeps("keeps", true))]);
        let (gone, stays) = (made(&mut rig), made(&mut rig));
        let state = rig.state().to_path_buf();
        let unseated = records(&state, "unseated", &gone);
        std::fs::create_dir_all(&unseated).expect("an unseated plugin's folder");
        std::fs::write(unseated.join("x"), "x").expect("a record");
        assert!(records(&state, "keeps", &gone).is_dir(), "made");
        let desk = gone.parse().expect("a Desk id");
        let deleted = rig.app.wire_verb(crate::wire::AppVerb::Delete { desk });
        assert!(deleted.is_ok(), "deleted");
        assert!(
            !records(&state, "keeps", &gone).exists(),
            "a seated plugin's"
        );
        assert!(!unseated.exists(), "an unseated plugin's");
        assert!(records(&state, "keeps", &stays).is_dir(), "another Desk's");
    }

    /// A snapshot boot without a Desk, and a restore boot that does not hold
    /// it, remove no plugin's records for it.
    #[test]
    fn a_snapshot_boot_removes_no_plugin_records() {
        let snapshot = tempfile::tempdir().expect("a snapshot dir");
        crate::tree::tests::tree()
            .write(snapshot.path(), None)
            .expect("written");
        let mut rig = app_fixture::app(Desks::empty());
        rig.plug(vec![std::sync::Arc::new(Keeps("p", true))]);
        let x = records(rig.state(), "p", "d1").join("x");
        std::fs::create_dir_all(x.parent().unwrap()).expect("its folder");
        std::fs::write(&x, "x").expect("a record");
        assert!(rig.app.boot_snapshot(snapshot.path(), 800.0, 600.0));
        assert!(x.exists(), "the snapshot boot removed it");
        rig.app.restore_desks(Vec::new(), None, 800.0, 600.0);
        assert!(x.exists(), "the restore boot removed it");
    }

    /// A rig seated on the sim row with `signs` added, and its flights' wakes.
    fn signing(signs: Signs) -> (app_fixture::Rig, mpsc::Receiver<crate::trading::Wake>) {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        taji_trading::accounts::ensure_sim(rig.state.path()).expect("the sim row");
        let mut registry = crate::plugin::Registry::default();
        registry.add(
            std::sync::Arc::new(signs),
            &rig.app.wake.clone(),
            Some(&rig.app.native.clone()),
        );
        rig.app.plugins = std::sync::Arc::new(registry);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, rx) = crate::trading::TradingState::seated_at(rig.state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(rig.state.path());
        (rig, rx)
    }

    /// `POST /verb/link/signs/<name>/sign` as the loop takes it; what answers.
    fn sign(rig: &mut app_fixture::Rig, name: &str) -> mpsc::Receiver<crate::wire::Reply> {
        let (reply, answer) = mpsc::sync_channel(1);
        rig.app.user_event(UserEvent::Wire {
            request: ask("POST", &format!("/verb/link/signs/{name}/sign"), &json!({})),
            reply,
        });
        answer
    }

    /// Two signs held through a flight run in turn once it lands: the first
    /// answered on its settle, the second held while the first runs.
    #[test]
    fn signs_held_through_a_flight_run_in_turn_once_it_lands() {
        let (mut rig, rx) = signing(Signs {
            gate: None,
            panics: false,
        });
        let (state, tokio) = (rig.state.path().to_path_buf(), rig.app.tokio_handle.clone());
        rig.app.trading.reseat_at(&state, &tokio);
        assert!(rig.app.trading.settling(), "the flight is up");
        let replies = [sign(&mut rig, "x"), sign(&mut rig, "y")];
        assert_eq!(rig.app.held.waiting(), 2, "both signs held");

        rig.app.trading.land_at(&rx, &state, &tokio);
        rig.app.answer_held();
        assert!(replies[0].try_recv().is_ok(), "the first sign answered");
        assert!(
            replies[1].try_recv().is_err(),
            "the second sign waits while the first runs"
        );
        serve_through(&mut rig, "HeldAnswered");
        assert!(replies[1].try_recv().is_ok(), "the next one runs");
    }

    #[test]
    fn a_held_sign_that_starts_no_flight_lets_the_next_run() {
        let gate = std::sync::Arc::new(tokio::sync::Notify::new());
        let (mut rig, _rx) = signing(Signs {
            gate: Some(gate.clone()),
            panics: false,
        });
        let _a = sign(&mut rig, "a");
        let b = sign(&mut rig, "b");
        assert!(b.try_recv().is_err(), "held while the first runs");

        gate.notify_one();
        serve_through(&mut rig, "HeldAnswered");
        assert!(!rig.app.trading.settling(), "no flight");
        assert!(b.try_recv().is_ok(), "the next one runs");
    }

    #[test]
    fn a_held_sign_that_panics_frees_the_queue() {
        let gate = std::sync::Arc::new(tokio::sync::Notify::new());
        let (mut rig, _rx) = signing(Signs {
            gate: Some(gate.clone()),
            panics: true,
        });
        let _a = sign(&mut rig, "a");
        let b = sign(&mut rig, "b");
        assert!(b.try_recv().is_err(), "held while the first runs");

        gate.notify_one();
        serve_through(&mut rig, "HeldAnswered");
        assert!(b.try_recv().is_ok(), "the next one runs");
    }

    /// A Desk id the stack does not hold has no seats node, as the tree
    /// answered it: 404 `no_node`.
    #[test]
    fn a_desk_not_in_the_stack_has_no_seats() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.plug(vec![std::sync::Arc::new(DeskNode)]);
        assert_eq!(got(&mut rig, &format!("/read/desk/{id}/seats")).0, 200);
        let stranger = DeskId(taji_types::ids::mint("desk"));
        for verb in ["read", "describe"] {
            let (status, body) = got(&mut rig, &format!("/{verb}/desk/{stranger}/seats"));
            assert_eq!((status, &body["error"]), (404, &json!("no_node")), "{verb}");
        }
    }

    /// Read through the wire, a row the
    /// flight keeps is `bound` and `settling` with its book and its ticket as
    /// they read before it, and `settling` lifts once the boot lands.
    #[test]
    fn a_kept_row_reads_its_book_and_ticket_through_a_flight() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        let model = rig.app.trading.models()[0].clone();
        // An order placed and cancelled: a terminal row only the history holds.
        model.mark(
            "AMZN",
            rust_decimal::Decimal::new(20_000, 2),
            taji_types::clock::now(),
        );
        model
            .stage(taji_trading::Draft::human(
                "equity:AMZN".parse().unwrap(),
                rust_decimal::Decimal::new(10_000, 2),
                rust_decimal::Decimal::new(20_000, 2),
                taji_brokerage::intent::Side::Buy,
            ))
            .expect("the draft seats");
        let placed = tokio
            .block_on(model.place(false))
            .expect("the sim rests it");
        tokio
            .block_on(model.cancel(placed))
            .expect("the sim cancels");
        model.mark(
            "AMD",
            rust_decimal::Decimal::new(20_000, 2),
            taji_types::clock::now(),
        );
        model
            .stage(taji_trading::Draft::human(
                "equity:AMD".parse().unwrap(),
                rust_decimal::Decimal::new(10_000, 2),
                rust_decimal::Decimal::new(20_000, 2),
                taji_brokerage::intent::Side::Buy,
            ))
            .expect("the draft seats");
        // The cancel's answer owes a refresh pass, which would stamp a later
        // `as_of` if it seated after the reads below: seat it first.
        tokio.block_on(model.sighted());
        drop(model);
        let read = |app: &mut App, path: &str| -> Value {
            let reply = app.answer_wire(&ask("GET", path, &Value::Null));
            assert_eq!(reply.status, 200, "{path}");
            serde_json::from_slice(&reply.body).expect("a JSON body")
        };
        let sim = |app: &mut App| -> Value {
            let link = read(app, "/read/link");
            (link["accounts"].as_array().expect("accounts").iter())
                .find(|row| row["id"] == "taji_sim")
                .cloned()
                .expect("the sim row")
        };
        let ticket = read(&mut rig.app, "/read/trading/taji_sim/ticket");
        assert_eq!(ticket["staged"], true, "{ticket}");
        let account = read(&mut rig.app, "/read/trading/taji_sim/account");
        let exits = read(&mut rig.app, "/read/trading/exits");
        let history = read(&mut rig.app, "/read/trading/taji_sim/orders/history");
        assert_eq!(history[0]["intent_id"], placed.to_string(), "{history}");
        let cancelled_path = format!("/read/trading/taji_sim/orders/{placed}");
        let cancelled = read(&mut rig.app, &cancelled_path);

        rig.app.trading.reseat_at(state.path(), &tokio);
        assert!(rig.app.trading.settling(), "the flight is up");
        // Off the kept model until the old root quiesces, then off its book
        // as the flight rendered it.
        for rendered in [false, true] {
            if rendered {
                rig.app.trading.render_at(&rx, state.path(), &tokio);
                assert!(rig.app.trading.settling(), "rendered before the boot");
            }
            let row = sim(&mut rig.app);
            assert_eq!(
                (&row["state"], &row["settling"]),
                (&json!("bound"), &json!(true)),
                "{row}"
            );
            assert_eq!(
                read(&mut rig.app, "/read/trading/taji_sim/account"),
                account
            );
            assert_eq!(read(&mut rig.app, "/read/trading/taji_sim/ticket"), ticket);
            assert_eq!(read(&mut rig.app, "/read/trading/exits"), exits);
            assert_eq!(
                read(&mut rig.app, "/read/trading/taji_sim/orders/history"),
                history
            );
            assert_eq!(read(&mut rig.app, &cancelled_path), cancelled);
        }

        rig.app.trading.land_at(&rx, state.path(), &tokio);
        let row = sim(&mut rig.app);
        assert_eq!(
            (&row["state"], &row["settling"]),
            (&json!("bound"), &json!(false)),
            "{row}"
        );
    }

    #[test]
    fn an_agent_drafts_face_lists_what_the_agent_read() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, _rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        let model = rig.app.trading.models()[0].clone();
        let account = model.account().to_string();
        model.mark(
            "AMD",
            rust_decimal::Decimal::new(20_000, 2),
            taji_types::clock::now(),
        );
        let draft = || {
            taji_trading::Draft::human(
                "equity:AMD".parse().unwrap(),
                rust_decimal::Decimal::new(10_000, 2),
                rust_decimal::Decimal::new(20_000, 2),
                taji_brokerage::intent::Side::Buy,
            )
        };
        let mut agents = draft();
        agents.actor = taji_trading::Actor::Agent {
            session_id: "sess-1".into(),
            rationale: "the shelf held".into(),
        };
        model.stage(agents).expect("the draft seats");
        rig.app.agents.propose(
            &account,
            vec![crate::badge::Sourced::yours("mine@2".into())],
            None,
            false,
        );
        let face = rig.app.ticket_payload_of(&account);
        assert_eq!(face["actor"]["origin"][0]["name"], "mine@2", "{face}");
        assert!(face["actor"]["instruments"].is_null(), "{face}");
        let kept = (rig.app.agents).compare(crate::trading::ticket::tests::compared(&[
            "equity:QQQ",
            "equity:AMD",
        ]));
        rig.app
            .agents
            .propose(&account, Vec::new(), Some(Some(kept.id)), false);
        let face = rig.app.ticket_payload_of(&account);
        assert_eq!(face["actor"]["instruments"]["staged"], 1, "{face}");
        model.stage(draft()).expect("the draft seats");
        let face = rig.app.ticket_payload_of(&account);
        assert!(face["actor"].is_null(), "{face}");
    }

    /// The ticket's route carries each row's sample off its journal: 20 stop
    /// legs each filled 0.25 under their stop serve `fills` 20 and a slippage.
    #[test]
    fn the_tickets_route_costs_the_rows_journaled_stop_fills() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        let sim = taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let lines: Vec<String> = (1..=20)
            .flat_map(|n| {
                let id = format!("01920000-0000-7000-8000-{n:012}");
                let at = "2026-11-02T14:31:00Z";
                let leg = |role: &str, side: &str, price: &str| {
                    json!({"stream_id": sim.id, "ts": at, "kind": {"kind": "LegFilled",
                        "intent_id": id, "broker": "sim", "order_id": format!("ord-{n}"),
                        "instrument_id": "AMD", "side": side, "price": price, "quantity": "1",
                        "fee": null, "fee_in_kind": null, "execution_id": format!("{role}-{n}"),
                        "fill_source": "BrokerWire", "role": role, "tranche": 0}})
                };
                [
                    json!({"stream_id": sim.id, "ts": at, "kind": {"kind": "IntentReceived",
                        "intent": {"intent_id": id, "account": sim.id, "source": "Human",
                        "ref_price": "105", "ref_price_asof": at, "kind": {"Order": {
                            "instrument": {"Equity": {"symbol": "AMD"}}, "side": "Buy", "qty": "1",
                            "entry": "Market", "tif": "Day",
                            "exits": [{"qty": "1", "take": "110", "stop": {"price": "100"}}]}}}}}),
                    leg("entry", "Buy", "105"),
                    leg("stop", "Sell", "99.75"),
                ]
                .map(|line| line.to_string())
            })
            .collect();
        let journal = state.path().join(format!("journal/{}.jsonl", sim.id));
        std::fs::create_dir_all(journal.parent().expect("its dir")).expect("the journal dir");
        std::fs::write(&journal, lines.join("\n") + "\n").expect("the journal");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, _rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        let model = rig.app.trading.models()[0].clone();
        model.mark(
            "AMD",
            rust_decimal::Decimal::new(10_500, 2),
            taji_types::clock::now(),
        );
        let mut draft = taji_trading::Draft::human(
            "equity:AMD".parse().unwrap(),
            rust_decimal::Decimal::new(10_000, 2),
            rust_decimal::Decimal::new(10_500, 2),
            taji_brokerage::intent::Side::Buy,
        );
        draft.pairs = vec![taji_trading::ExitPair {
            take: Some(rust_decimal::Decimal::new(11_000, 2)),
            stop: rust_decimal::Decimal::new(9_500, 2),
            on: None,
        }];
        model.stage(draft).expect("the draft seats");
        let face = rig.app.ticket_payload_of(&sim.id);
        let cost = &face["route"]["rows"][0]["cost"];
        assert_eq!(cost["fills"], 20, "{face}");
        assert_eq!(cost["slippage"]["points"], "0.2500", "{face}");
    }

    /// A link's 200 named each row on its
    /// record `{id, state, bound, reason}`, without the `settling` the node
    /// carries, so a client read a kept row `bound` whose exposure verbs
    /// answer 409 `settling`. A row the flight keeps reads `settling` true on
    /// the 200. The rig seats one row, the sim's, so the record is its own.
    #[test]
    fn a_kept_row_is_settling_on_the_link_200() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        rig.app.trading.reseat_at(state.path(), &tokio);
        assert!(rig.app.trading.settling(), "the flight is up");
        let pending = rig
            .app
            .linking
            .begin("venue/link", "", None)
            .expect("the lock");

        rig.app
            .link_answered(taji_alpaca::venue(), "", Instant::now());

        let reply = pending.recv_timeout(app_fixture::HANG).expect("the 200");
        let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(
            body["accounts"],
            json!([{ "id": "taji_sim", "state": "bound", "bound": true, "reason": null,
                "settling": true }]),
            "{body}"
        );
        rig.app.trading.land_at(&rx, state.path(), &tokio);
    }

    fn ids(link: &Value) -> Vec<String> {
        link["accounts"]
            .as_array()
            .expect("accounts")
            .iter()
            .map(|row| row["id"].as_str().expect("an id").to_string())
            .collect()
    }

    /// What `/ws/live` carries is what the reads answer: `link` composed under
    /// the generation read before it, equal to `GET /read/link`; `ui` on its
    /// two fields equal to `GET /read/ui`; the cursor and the point leave the cell.
    #[test]
    fn the_carried_link_and_ui_are_what_their_reads_answer() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let small = crate::wire::ws::Carried::default();
        small.lock().unwrap().generation = 3;
        rig.app.small = Some(small.clone());
        rig.seat_link(state.path());
        let read = |app: &mut App, path: &str| -> Value {
            let reply = app.answer_wire(&ask("GET", path, &Value::Null));
            assert_eq!(reply.status, 200, "{path}");
            serde_json::from_slice(&reply.body).expect("a JSON body")
        };
        // `changed` takes the memo first; carried over the seated one here,
        // so no read reaches this process's own state dir.
        rig.app.carry("link");
        let (generation, link) = small.lock().unwrap().link.clone().expect("link stored");
        assert_eq!(generation, 3, "the generation read before composing");
        assert_eq!(link, read(&mut rig.app, "/read/link"));
        // The composed node: `linked()` with the ceremony's two keys on.
        assert!(
            link.get("linking").is_some() && link.get("last").is_some(),
            "{link}"
        );

        rig.app.display_tz = jiff::tz::TimeZone::get("Europe/London").unwrap();
        rig.app.changed("ui/display_tz");
        let ui = small.lock().unwrap().ui.clone().expect("ui stored");
        assert_eq!(ui, read(&mut rig.app, "/read/ui"));
        assert_eq!(ui["display_tz"], "Europe/London");

        small.lock().unwrap().ui = None;
        for path in ["ui/cursor", "ui/point", "ui/takeaway", "ui/active"] {
            rig.app.changed(path);
        }
        let held = small.lock().unwrap();
        assert!(held.ui.is_none(), "presence stored the ui node");
        assert_eq!(held.link, Some((3, link)), "presence moved link");
    }

    /// The `seq` [`App::changed`], [`App::failed`] and [`App::link_frame`]
    /// return is the one their last `/ws/live` frame carries: a landed
    /// link's is the book's, after its own.
    #[test]
    fn changed_returns_the_seq_its_frame_carries() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let rig = app_fixture::app(desks);
        let addr = crate::wire::tests::wire(
            |_| crate::wire::Reply::json(200, &json!({})),
            rig.app.changes.clone(),
        );
        let mut socket = crate::wire::tests::stream(addr);
        // A `rate_limits` frame carries no `seq` and rides its own 1 Hz tick
        // whenever another test in the binary has seated a login's limits
        // (`arms.rs`' process-wide tables), as `wire::tests::event` skips it;
        // a `beat` carries none either;
        // `changed flows` follows a link frame from its own task, alone or merged into the next.
        let mut framed = || loop {
            match socket.read().expect("a frame") {
                tokio_tungstenite::tungstenite::Message::Binary(bytes) => {
                    let length =
                        u32::from_le_bytes(bytes[..4].try_into().expect("a length")) as usize;
                    let header: Value =
                        serde_json::from_slice(&bytes[4..4 + length]).expect("a JSON header");
                    if !matches!(header["type"].as_str(), Some("rate_limits" | "beat"))
                        && header["paths"] != json!([{"path": "flows"}])
                    {
                        break (header["seq"].as_u64().expect("a seq"), header);
                    }
                }
                // The kernel's ping, which the next read answers.
                tokio_tungstenite::tungstenite::Message::Ping(_) => {}
                other => panic!("a binary frame, not {other:?}"),
            }
        };
        let changed = rig.app.changed("ui/active");
        assert_eq!(framed().0, changed);
        let failed = rig.app.failed("ui/active", "refused");
        assert_eq!(framed().0, failed);
        let link = rig.app.link_frame("alpaca_paper", None);
        let ceremony = framed().0;
        // The ceremony's `plugins` and `catalog` share the book's frame, or
        // precede it where the socket drained between their sends.
        let book = loop {
            let (seq, header) = framed();
            let paths = header["paths"].as_array().expect("paths");
            if paths
                .iter()
                .any(|path| path["path"] == crate::wire::book::NODE)
            {
                break seq;
            }
            assert!(seq < link, "{header} framed ahead of the book");
        };
        // A merged frame carries its last path's seq, here a `flows` framed after the book.
        assert!(book >= link, "the book's frame after the ceremony's");
        assert!(
            changed < failed && failed < ceremony && ceremony < link,
            "{changed} {failed} {ceremony} {link}"
        );
    }

    /// The book is built on ask, so the loop frames `trading/book` after
    /// each frame on what it reads, through the Trading arm (an account's
    /// change, its mark's tick among them, an order's, a fill's, the held
    /// exits, a landed link) and the loop's own (`link`, `ui/stage`); never
    /// after a draft's, a refusal, the focus or the book's own. The orders and
    /// the held exits frame `busy`'s `held` first.
    #[test]
    fn a_frame_on_what_the_book_reads_frames_the_book_after_it() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let layout = format!("desk/{}/layout", desks.active_id().expect("a Desk"));
        let layout = layout.as_str();
        let desk_catalog = format!("desk/{}/catalog", desks.active_id().expect("a Desk"));
        let desk_catalog = desk_catalog.as_str();
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let mut heard = rig.app.changes.subscribe();
        fn paths(
            heard: &mut tokio::sync::broadcast::Receiver<crate::wire::ws::Stamped>,
        ) -> Vec<String> {
            std::iter::from_fn(|| heard.try_recv().ok())
                .map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => path,
                    taji_trading::ModelEvent::Failed { path, .. } => format!("failed {path}"),
                    taji_trading::ModelEvent::Link { .. } => "link".to_string(),
                })
                .collect()
        }
        for (path, busy) in [
            ("trading/taji_sim/account", false),
            ("trading/taji_sim/orders", true),
            (
                "trading/taji_sim/orders/0190a0f0-0000-7000-8000-000000000000",
                false,
            ),
            ("trading/taji_sim/fills", false),
            ("trading/exits", true),
        ] {
            rig.app
                .user_event(UserEvent::Trading(taji_trading::ModelEvent::Changed {
                    path: path.into(),
                }));
            let mut want = vec![path];
            want.extend(busy.then_some("busy"));
            want.push("trading/book");
            assert_eq!(paths(&mut heard), want);
        }
        rig.app
            .user_event(UserEvent::Trading(taji_trading::ModelEvent::Link {
                record: "alpaca".into(),
                err: None,
            }));
        // A plugin's readiness, a pane's and a catalog row's read the links and the data switches.
        assert_eq!(
            paths(&mut heard),
            [
                "link",
                "plugins",
                "catalog",
                layout,
                desk_catalog,
                "trading/book"
            ]
        );
        rig.app.user_event(UserEvent::DataSwitched);
        assert_eq!(
            paths(&mut heard),
            ["plugins", "catalog", layout, desk_catalog]
        );
        rig.app.user_event(UserEvent::ReadinessMoved);
        assert_eq!(
            paths(&mut heard),
            [
                "link",
                "plugins",
                "catalog",
                layout,
                desk_catalog,
                "trading/book"
            ],
            "a write's check moved a product's readiness"
        );
        for path in ["trading/taji_sim/draft", "trading/taji_sim/breaks"] {
            rig.app
                .user_event(UserEvent::Trading(taji_trading::ModelEvent::Changed {
                    path: path.into(),
                }));
            assert_eq!(paths(&mut heard), [path], "{path}");
        }
        rig.app
            .user_event(UserEvent::Trading(taji_trading::ModelEvent::Failed {
                path: "trading/taji_sim/orders".into(),
                err: "refused".into(),
            }));
        assert_eq!(paths(&mut heard), ["failed trading/taji_sim/orders"]);

        for (path, want) in [
            (
                "link",
                &[
                    "link",
                    "plugins",
                    "catalog",
                    layout,
                    desk_catalog,
                    "trading/book",
                ][..],
            ),
            ("ui/stage", &["ui/stage", "trading/book"]),
        ] {
            let seq = rig.app.changed(path);
            let frames: Vec<(u64, String)> = std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(seq, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some((seq, path)),
                    _ => None,
                })
                .collect();
            let said: Vec<&str> = frames.iter().map(|(_, path)| path.as_str()).collect();
            assert_eq!(said, want, "{path}");
            assert_eq!(seq, frames[want.len() - 1].0, "{path}: the book's seq");
        }
        for path in ["ui/active", "ui/display_tz", "trading/book"] {
            rig.app.changed(path);
            assert_eq!(paths(&mut heard), [path], "{path}");
        }
        rig.app.link_frame("alpaca", Some("denied"));
        assert_eq!(paths(&mut heard), ["link"], "a refused link frames no book");
    }

    /// An account's positions carry the stops Taji holds (`stops`, `stopped`),
    /// and the exits feed frames `trading/exits` alone, naming no account: the
    /// loop frames every bound row's `account` after it, then `busy`'s `held`
    /// and the book's.
    #[test]
    fn a_change_to_the_held_exits_frames_every_bound_account() {
        let _bound = crate::fake::bound_guard();
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, _rx) = crate::trading::TradingState::seated_at(state.path(), &tokio);
        rig.app.trading = trading;
        rig.seat_link(state.path());
        let accounts: Vec<String> = rig
            .app
            .trading
            .models()
            .iter()
            .map(|model| format!("trading/{}/account", model.account()))
            .collect();
        assert!(!accounts.is_empty(), "a seated row");
        let mut heard = rig.app.changes.subscribe();
        rig.app
            .user_event(UserEvent::Trading(taji_trading::ModelEvent::Changed {
                path: "trading/exits".into(),
            }));
        let said: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
            .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                taji_trading::ModelEvent::Changed { path } => Some(path),
                _ => None,
            })
            .collect();
        let mut want = vec!["trading/exits".to_string()];
        want.extend(accounts);
        want.extend(["busy".into(), "trading/book".into()]);
        assert_eq!(said, want);
    }

    /// A takeaway is stamped with the chat the wire resolved its request's tag to.
    #[test]
    fn a_takeaway_names_the_chat_that_posted_it() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let by = crate::agent::ChatRef {
            session: "s1".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
        };
        let mut posted = ask(
            "POST",
            "/verb/ui/takeaway",
            &json!({ "desk": id.to_string(), "headline": "h" }),
        );
        posted.by = Some(by.clone());
        let (reply, _, ()) = rig.app.answer_lazily(&posted, false, |_, _| ());
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["chat"], json!(by));
    }

    /// Two Desks and the rig over them, the first active.
    fn two_desks() -> (app_fixture::Rig, [DeskId; 2]) {
        let (mut desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let first = desks.active_id().expect("a Desk");
        let second = desks.add(taji_pane_layout::Desk::new(
            taji_pane_layout::PaneLayout::create(),
        ));
        (app_fixture::app(desks), [first, second])
    }

    fn post_takeaway(rig: &mut app_fixture::Rig, body: Value) -> Value {
        let reply = rig
            .app
            .answer_wire(&ask("POST", "/verb/ui/takeaway", &body))
            .settled();
        let text = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 200, "{body}: {text}");
        serde_json::from_str(&text).expect("json")
    }

    fn headline(rig: &mut app_fixture::Rig, desk: DeskId) -> Value {
        let (status, body) = got(rig, &format!("/read/desk/{desk}/takeaway"));
        assert_eq!(status, 200, "{body}");
        body["headline"].clone()
    }

    /// Each Desk keeps its own takeaway, framed at `desk/<id>/takeaway`;
    /// `ui/takeaway` is the newest.
    #[test]
    fn two_desks_keep_their_own_takeaways() {
        let (mut rig, [a, b]) = two_desks();
        let mut heard = rig.app.changes.subscribe();
        post_takeaway(
            &mut rig,
            json!({ "desk": a.to_string(), "headline": "on a" }),
        );
        post_takeaway(
            &mut rig,
            json!({ "desk": b.to_string(), "headline": "on b" }),
        );
        assert_eq!(headline(&mut rig, a), json!("on a"));
        assert_eq!(headline(&mut rig, b), json!("on b"));
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["headline"], "on b");
        let paths: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
            .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                taji_trading::ModelEvent::Changed { path } if path.contains("takeaway") => {
                    Some(path)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            paths,
            [
                "ui/takeaway".into(),
                format!("desk/{a}/takeaway"),
                "ui/takeaway".into(),
                format!("desk/{b}/takeaway"),
            ]
        );
    }

    /// A dismiss naming the `at_utc` it saw clears only that takeaway: a newer
    /// one on the Desk stays.
    #[test]
    fn a_dismiss_of_an_older_takeaway_leaves_the_newer() {
        let (mut rig, [a, _]) = two_desks();
        let seen = post_takeaway(
            &mut rig,
            json!({ "desk": a.to_string(), "headline": "new" }),
        );
        let at = seen["at_utc"].as_i64().expect("stamped");
        post_takeaway(&mut rig, json!({ "desk": a.to_string(), "at_utc": at - 1 }));
        assert_eq!(headline(&mut rig, a), json!("new"));
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["headline"], "new");
        post_takeaway(&mut rig, json!({ "desk": a.to_string(), "at_utc": at }));
        assert_eq!(headline(&mut rig, a), Value::Null);
        assert_eq!(
            got(&mut rig, "/read/ui/takeaway").1["headline"],
            Value::Null
        );
    }

    /// `ui/takeaway` is the newest held: dismissing the newest Desk's, or
    /// deleting that Desk, leaves the other Desk's as it.
    #[test]
    fn a_takeaway_dismissed_makes_the_other_desks_the_newest() {
        let (mut rig, [a, b]) = two_desks();
        post_takeaway(
            &mut rig,
            json!({ "desk": a.to_string(), "headline": "on a" }),
        );
        post_takeaway(
            &mut rig,
            json!({ "desk": b.to_string(), "headline": "on b" }),
        );
        let mut heard = rig.app.changes.subscribe();
        post_takeaway(&mut rig, json!({ "desk": b.to_string() }));
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["headline"], "on a");
        let paths: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
            .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                taji_trading::ModelEvent::Changed { path } => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(paths, ["ui/takeaway".into(), format!("desk/{b}/takeaway")]);

        post_takeaway(
            &mut rig,
            json!({ "desk": b.to_string(), "headline": "on b" }),
        );
        rig.app
            .wire_verb(crate::wire::AppVerb::Delete { desk: b })
            .expect("deleted");
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["headline"], "on a");
    }

    /// `{desk}` clears that Desk's alone; `{}` clears every one; a deleted
    /// Desk's goes with it; a Desk the list does not hold is 404.
    #[test]
    fn a_desk_dismiss_clears_only_that_desks_takeaway() {
        let (mut rig, [a, b]) = two_desks();
        post_takeaway(
            &mut rig,
            json!({ "desk": a.to_string(), "headline": "on a" }),
        );
        post_takeaway(
            &mut rig,
            json!({ "desk": b.to_string(), "headline": "on b" }),
        );
        post_takeaway(&mut rig, json!({ "desk": a.to_string() }));
        assert_eq!(headline(&mut rig, a), Value::Null);
        assert_eq!(headline(&mut rig, b), json!("on b"));
        assert_eq!(got(&mut rig, "/read/ui/takeaway").1["headline"], "on b");

        post_takeaway(
            &mut rig,
            json!({ "desk": a.to_string(), "headline": "again" }),
        );
        post_takeaway(&mut rig, json!({}));
        assert_eq!(headline(&mut rig, a), Value::Null);
        assert_eq!(headline(&mut rig, b), Value::Null);

        post_takeaway(
            &mut rig,
            json!({ "desk": b.to_string(), "headline": "on b" }),
        );
        rig.app
            .wire_verb(crate::wire::AppVerb::Delete { desk: b })
            .expect("deleted");
        assert_eq!(got(&mut rig, &format!("/read/desk/{b}/takeaway")).0, 404);
        assert!(!rig.app.takeaways.desks.contains_key(&b));
    }

    fn chat(session: &str) -> crate::agent::ChatRef {
        crate::agent::ChatRef {
            session: session.into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
        }
    }

    /// A takeaway posted by the chat a renew left names the chat the Desk
    /// moved to; one another chat posted keeps its poster.
    #[test]
    fn a_renew_moves_the_takeaways_of_the_chat_it_left() {
        let (mut rig, [a, b]) = two_desks();
        for (desk, by) in [(a, "s1"), (b, "s9")] {
            let mut posted = ask(
                "POST",
                "/verb/ui/takeaway",
                &json!({ "desk": desk.to_string(), "headline": "seen", "asks": ["Why?"] }),
            );
            posted.by = Some(chat(by));
            let (reply, _, ()) = rig.app.answer_lazily(&posted, false, |_, _| ());
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
        }
        let mut heard = rig.app.changes.subscribe();
        rig.app.user_event(UserEvent::Renewed {
            left: "s1".into(),
            chat: chat("s2"),
        });
        let read = |rig: &mut app_fixture::Rig, desk: DeskId| {
            got(rig, &format!("/read/desk/{desk}/takeaway")).1["chat"]["session"].clone()
        };
        assert_eq!(read(&mut rig, a), "s2");
        assert_eq!(read(&mut rig, b), "s9");
        assert_eq!(
            got(&mut rig, "/read/ui/takeaway").1["chat"]["session"],
            "s9"
        );
        let paths: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
            .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                taji_trading::ModelEvent::Changed { path } => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(paths, [format!("desk/{a}/takeaway")]);
    }

    /// The tools an agent read are stamped with the chat the wire resolved its
    /// request's tag to and the system clock's time.
    #[test]
    fn the_sources_name_the_chat_that_posted_them() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let by = crate::agent::ChatRef {
            session: "s1".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
        };
        let mut posted = ask(
            "POST",
            "/verb/ui/sources",
            &json!({ "desk": id.to_string(), "items": [{ "name": "Thinkorswim", "image": 1, "parts": ["Active Trader ladder"] }] }),
        );
        posted.by = Some(by.clone());
        let (reply, _, ()) = rig.app.answer_lazily(&posted, false, |_, _| ());
        assert_eq!(
            reply.status,
            200,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let read = got(&mut rig, "/read/ui/sources").1;
        assert_eq!(read["chat"], json!(by));
        assert!(read["at_utc"].as_i64().is_some_and(|at| at > 0), "{read}");
        assert_eq!(read["items"][0]["name"], "Thinkorswim");
    }

    /// Quitting while Taji holds an exit is asked, never done unasked: `ui/quit`
    /// answers 409 `holds_exits` naming what `busy` reads held, and quits only
    /// with `stop_exits`, which the agent's token cannot send.
    #[test]
    fn ui_quit_refuses_to_stop_held_exits_unasked() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let _inside = tokio.enter();
        let hub = taji_trading::hub::fake::hub_over(taji_trading::hub::fake::FakeStream::new());
        let (_dir, root, model) = tokio.block_on(crate::fake::sim_root_on("taji_sim", Some(hub)));
        let stop = taji_brokerage::supervisor::SupervisedLevel {
            tranche_id: "run".into(),
            leg: taji_brokerage::Leg::Stop,
            side: taji_brokerage::intent::Side::Sell,
            qty: rust_decimal::Decimal::ONE,
            level: rust_decimal::Decimal::new(95, 0),
            direction: taji_brokerage::supervisor::TriggerDirection::AtOrBelow,
            on: None,
        };
        let held = taji_trading::Bind::Fresh(taji_brokerage::intent::OrderSource::Human);
        (root.exits())
            .hold("taji_sim", "AMD", vec![stop], held)
            .expect("the feed opens");
        rig.app.trading.bridge = Some(crate::trading::bridge::TradingBridge {
            models: vec![model],
            accounts: Vec::new(),
            unbound: std::collections::BTreeMap::new(),
            root,
            tasks: Vec::new(),
        });
        let said = |reply: &crate::wire::Reply| -> Value {
            serde_json::from_slice(&reply.body).expect("a JSON body")
        };

        let reply = rig
            .app
            .answer_wire(&ask("POST", "/verb/ui/quit", &json!({})));
        assert_eq!(reply.status, 409, "{}", said(&reply));
        let refused = said(&reply);
        assert_eq!(refused["error"], "holds_exits", "{refused}");
        assert_eq!(
            refused["held"],
            json!(["AMD stop 95 on taji_sim"]),
            "{refused}"
        );
        assert!(!rig.app.quit_requested, "nothing quit");
        let busy = rig.app.answer_wire(&ask("GET", "/read/busy", &Value::Null));
        assert_eq!(said(&busy)["held"], refused["held"]);

        let mut agent = ask("POST", "/verb/ui/quit", &json!({ "stop_exits": true }));
        agent.scope = taji_plugin::Scope::Agent;
        let reply = rig.app.answer_wire(&agent);
        assert_eq!(
            (reply.status, &said(&reply)["error"]),
            (403, &json!("scope"))
        );
        assert!(!rig.app.quit_requested, "nothing quit");

        let reply = rig.app.answer_wire(&ask(
            "POST",
            "/verb/ui/quit",
            &json!({ "stop_exits": true }),
        ));
        assert_eq!(reply.status, 200, "{}", said(&reply));
        assert!(rig.app.quit_requested);
    }

    /// A verb's 200 names the `seq` of the last `/ws/live` frame it sent,
    /// past which the window sees the change: a drawing's `objects/<id>` then
    /// `desk/<id>/undo`, the undo frame's; a scale `set_view`, which records
    /// no step, its `view` frame's alone; a watchlist edit's one frame.
    #[test]
    fn a_verb_answers_the_seq_of_its_last_frame() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let mut heard = rig.app.changes.subscribe();
        let mut posted = |verb: &str, body: Value| {
            let reply =
                rig.app
                    .answer_wire(&ask("POST", &format!("/verb/desk/{id}/{verb}"), &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            assert_eq!(reply.status, 200, "{verb}: {answer}");
            let frames: Vec<(u64, String)> = std::iter::from_fn(|| heard.try_recv().ok())
                .map(|crate::wire::ws::Stamped(seq, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => (seq, path),
                    other => panic!("{verb}: {other:?}"),
                })
                .collect();
            (answer, frames)
        };

        let (answer, frames) = posted("chart/add_annotation", annotation(150.0));
        let node = answer["node"].as_str().expect("the drawing's node");
        assert!(
            node.starts_with(&format!("desk/{id}/chart/{pane}/objects/")),
            "{node}"
        );
        let paths: Vec<&str> = frames.iter().map(|(_, path)| path.as_str()).collect();
        assert_eq!(paths, [node, &format!("desk/{id}/undo")], "{answer}");
        assert_eq!(answer["seq"], frames[1].0, "the undo frame's");

        let (answer, frames) = posted(&format!("chart/{pane}/set_view"), json!({ "scale": "log" }));
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert_eq!(frames[0].1, format!("desk/{id}/chart/{pane}/view"));
        assert_eq!(answer["seq"], frames[0].0);

        posted("watchlist/add", json!({ "symbol": "equity:AAPL" }));
        let (answer, frames) = posted(
            "watchlist/flag",
            json!({ "symbol": "equity:AAPL", "flag": "red" }),
        );
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert_eq!(frames[0].1, format!("desk/{id}/watchlist"));
        assert_eq!(answer["seq"], frames[0].0);
    }

    /// `changed desk/<id>/undo` follows a chart or focus frame only when what
    /// Cmd+Z would act on moved: an indicator added on the focused pane and a
    /// focus move between panes whose undo tops differ frame it, a pan and a
    /// focus that stays put do not. An agent's `acted` row offers Undo only
    /// past that frame, so its pan offers none.
    #[test]
    fn only_a_move_in_the_undo_answer_frames_desk_undo() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let second = desks.mint_pane_id();
        let line = desks.mint_pane_id();
        let grid = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(second, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        grid.set_workspace_layout(crate::fake::columns(&[first, second], || line))
            .expect("both panes are live");
        for pane in [first, second] {
            let chart = grid.chart_pane_mut(pane).expect("a chart pane");
            chart
                .engine_mut(taji_chart::DirtyReasons::DATA)
                .set_data((0..300).map(super::lane_tests::bar).collect());
            chart.set_bootstrap_state(taji_chart::PaneBootstrapState::Ready);
        }
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let mut heard = rig.app.changes.subscribe();
        let undo = format!("desk/{id}/undo");
        let mut posted = |verb: &str, body: Value| {
            let reply =
                rig.app
                    .answer_wire(&ask("POST", &format!("/verb/desk/{id}/{verb}"), &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            assert_eq!(reply.status, 200, "{verb}: {answer}");
            let frames: Vec<(u64, String)> = std::iter::from_fn(|| heard.try_recv().ok())
                .map(|crate::wire::ws::Stamped(seq, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => (seq, path),
                    other => panic!("{verb}: {other:?}"),
                })
                .collect();
            let framed = frames.iter().find(|(_, path)| *path == undo).map(|f| f.0);
            (answer, framed)
        };
        let focus = |pane: u32| ("layout/focus_pane", json!({ "pane_id": pane }));
        let sma = json!({ "definition": "sma", "params": { "period": 20 } });

        let (verb, body) = focus(second);
        assert_eq!(posted(verb, body).1, None, "no pane holds a step yet");
        let (_, framed) = posted(&format!("chart/{second}/add_indicator"), sma.clone());
        assert!(framed.is_some(), "an indicator is a step");
        let (verb, body) = focus(first);
        assert!(posted(verb, body).1.is_some(), "the focus left the step");
        let (drawn, framed) = posted(&format!("chart/{first}/add_indicator"), sma);
        assert_eq!(drawn["seq"], json!(framed.expect("an indicator is a step")));
        let range = json!({ "from": 1_600_000_000 + 300 * 100, "to": 1_600_000_000 + 300 * 200 });
        let (panned, framed) = posted(&format!("chart/{first}/set_visible_range"), range);
        assert_eq!(framed, None, "a pan is no step: {panned}");
        let (verb, body) = focus(second);
        assert!(
            posted(verb, body).1.is_some(),
            "the other pane's step is on top"
        );
        let (verb, body) = focus(second);
        assert_eq!(posted(verb, body).1, None, "the focus stayed");

        let events = crate::wire::events::Events::new(rig.app.changes.clone());
        events.acted(
            &format!("desk/{id}/chart/{first}/add_indicator"),
            &drawn,
            None,
            None,
            None,
            None,
        );
        events.acted(
            &format!("desk/{id}/chart/{first}/set_visible_range"),
            &panned,
            None,
            None,
            None,
            None,
        );
        let read: Value = serde_json::from_slice(&events.read(None).body).expect("the events read");
        let undos: Vec<&Value> = (read["rows"].as_array().expect("rows").iter())
            .map(|row| &row["undo"])
            .collect();
        assert_eq!(
            undos,
            [
                &json!({ "desk": id.to_string(), "seq": drawn["seq"] }),
                &Value::Null
            ]
        );
    }

    /// Two charts and a watchlist side by side, the first chart the Desk's.
    fn two_charts_and_a_watchlist() -> (Desks, u32, u32, u32) {
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let second = desks.mint_pane_id();
        let watch = desks.mint_pane_id();
        let mut line = desks.mint_pane_id();
        let desk = desks.active_mut().expect("a Desk");
        let grid = desk.layout.as_grid_mut().expect("a grid");
        grid.insert_pane_with(second, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        grid.insert_pane_with(watch, |id| {
            Box::new(taji_pane_layout::KindPane {
                id,
                kind: taji_pane_layout::PaneKindRecord::Watchlist,
                props: serde_json::Value::Null,
            })
        });
        grid.set_workspace_layout(crate::fake::columns(&[first, second, watch], || {
            line += 1;
            line
        }))
        .expect("three live panes");
        desk.set_primary_chart_pane_id(first);
        (desks, first, second, watch)
    }

    /// The Desk's chart is the chart focused last: focusing a watchlist after
    /// the second chart leaves it the second.
    #[test]
    fn the_chart_focused_last_is_the_desks_chart() {
        let (desks, _, second, watch) = two_charts_and_a_watchlist();
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut chart_after = |pane: u32| {
            let body = json!({ "pane_id": pane });
            let path = format!("/verb/desk/{id}/layout/focus_pane");
            let reply = rig.app.answer_wire(&ask("POST", &path, &body));
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            let path = format!("/read/desk/{id}/layout");
            let layout = rig.app.answer_wire(&ask("GET", &path, &Value::Null));
            let layout: Value = serde_json::from_slice(&layout.body).expect("the layout");
            layout["chart_pane_id"].clone()
        };
        assert_eq!(chart_after(second), json!(second));
        assert_eq!(chart_after(watch), json!(second));
    }

    /// A layout read again touches no disk: with the Desk's directory and the
    /// state dir gone, each pane's title, badge and state are as they were.
    #[test]
    fn a_layout_read_again_touches_no_disk() {
        use crate::stock_panes::{CARD, TABLE};
        let (desks, chart) = crate::tree::tests::stack_with_pane("option:SPY270115C00600000");
        let id = desks.active_id().expect("a Desk");
        let root = tempfile::tempdir().expect("a desks root");
        let state = tempfile::tempdir().expect("a state dir");
        let dir = crate::desks_dir::create(root.path(), desks.active().expect("a Desk"))
            .expect("its directory");
        let (table, study) = (
            taji_types::ids::mint("table").to_string(),
            taji_types::ids::mint("study").to_string(),
        );
        let spec = json!({"universe": {"list": ["equity:SIMA"]}, "columns": ["last"]});
        let spec = serde_json::from_value(spec).expect("a table spec");
        crate::table::plant(&dir, &table, spec, None, 0).expect("planted");
        let events = json!({"rank": table, "top": 1, "each": "week"});
        crate::badge::tests::stored(&dir, &study, 100, "done", events, &["2 of 3"]);
        let vault = taji_secrets::VaultHandle::open(state.path())
            .and_then(|vault| vault.unlock(&taji_secrets::SecretBytes::from_slice(b"a password")))
            .expect("a vault");
        let source = taji_secrets::ProviderId::new(taji_databento::provider().wire());
        vault
            .store(
                &source.expect("an id"),
                &taji_secrets::SecretBytes::from_slice(b"db-FAKE-0000"),
            )
            .expect("sealed");
        let mut rig = app_fixture::app(desks);
        rig.app.plugins = std::sync::Arc::new(crate::wire::fixture::composed());
        rig.seat_link(state.path());
        rig.app.native.desk_restored(id, dir);
        let mut hit = |method: &str, path: String, body: Value| {
            let reply = rig.answer(&ask(method, &path, &body));
            let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            assert_eq!(reply.status, 200, "{body}");
            body
        };
        for (kind, props) in [
            (TABLE, json!({"source": {"table": table}})),
            (CARD, json!({"study": study})),
        ] {
            let body =
                json!({"anchor_pane_id": chart, "position": "right", "kind": kind, "props": props});
            hit("POST", format!("/verb/desk/{id}/layout/add_pane"), body);
        }
        let mut layout = || hit("GET", format!("/read/desk/{id}/layout"), Value::Null);
        let read = layout();
        let pane = |kind: &str| {
            (read["panes"].as_array().expect("panes").iter())
                .find(|pane| pane["kind"] == kind)
                .unwrap_or_else(|| panic!("no {kind}: {read}"))
        };
        let sentence = pane("chart")["sentence"].as_str().unwrap_or_default();
        assert!(sentence.contains("Databento"), "{sentence}");
        assert!(pane(TABLE)["title"].is_string(), "{read}");
        assert_eq!(pane(TABLE)["badge"]["study"], json!(study), "{read}");
        assert!(pane(CARD)["title"].is_string(), "{read}");
        assert_eq!(pane(CARD)["state"], "ready", "{read}");
        root.close().expect("the Desks gone");
        state.close().expect("the state dir gone");
        assert_eq!(layout(), read);
    }

    /// `layout/set_link` groups any pane: a watchlist's reads back as its
    /// `panes[].link` and `null` leaves with no view held; a chart's reads the
    /// same in `panes[].link` and `view.link`, whichever verb wrote it. Each
    /// write frames the layout; a pane off the layout is 404, a body off its
    /// words 400.
    #[test]
    fn set_link_groups_any_pane_on_the_layout() {
        let (desks, first, _, watch) = two_charts_and_a_watchlist();
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut heard = rig.app.changes.subscribe();
        let mut frames = || -> Vec<String> {
            std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some(path),
                    _ => None,
                })
                .collect()
        };
        let hit = |rig: &mut app_fixture::Rig, method: &str, path: &str, body: Value| {
            let reply = rig.app.answer_wire(&ask(method, path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            (reply.status, answer)
        };
        let layout_node = format!("desk/{id}/layout");
        let view_node = rig.app.wire_view(id, first);
        let set_link = format!("/verb/desk/{id}/layout/set_link");
        let links = |rig: &mut app_fixture::Rig| {
            let (_, read) = hit(rig, "GET", &format!("/read/{layout_node}"), Value::Null);
            let link = |pane: u32| {
                (read["panes"].as_array().expect("panes").iter())
                    .find(|p| p["paneId"] == pane)
                    .and_then(|p| p.get("link").cloned())
            };
            let (_, view) = hit(rig, "GET", &format!("/read/{view_node}"), Value::Null);
            (link(watch), link(first), view["link"].clone())
        };

        let (status, answer) = hit(
            &mut rig,
            "POST",
            &set_link,
            json!({ "pane_id": watch, "link": "rhomb" }),
        );
        assert_eq!(
            (status, &answer["node"]),
            (200, &json!(layout_node)),
            "{answer}"
        );
        assert_eq!(frames(), std::slice::from_ref(&layout_node));
        assert_eq!(links(&mut rig).0, Some(json!("rhomb")));

        let (status, _) = hit(&mut rig, "POST", &set_link, json!({ "pane_id": watch }));
        assert_eq!(status, 200);
        assert_eq!(links(&mut rig).0, None);
        let held = &rig.app.desks.active().expect("a Desk").pane_views;
        assert!(!held.contains_key(&watch), "{held:?}");
        frames();

        let body = json!({ "pane_id": first, "link": "leaf" });
        assert_eq!(hit(&mut rig, "POST", &set_link, body).0, 200);
        assert_eq!(frames(), [view_node.clone(), layout_node.clone()]);
        assert_eq!(links(&mut rig), (None, Some(json!("leaf")), json!("leaf")));

        let set_view = format!("/verb/desk/{id}/chart/{first}/set_view");
        let body = json!({ "link": "heart" });
        assert_eq!(hit(&mut rig, "POST", &set_view, body).0, 200);
        assert_eq!(frames(), [view_node.clone(), layout_node.clone()]);
        assert_eq!(
            links(&mut rig),
            (None, Some(json!("heart")), json!("heart"))
        );

        let body = json!({ "pane_id": 999, "link": "leaf" });
        assert_eq!(hit(&mut rig, "POST", &set_link, body).0, 404);
        for body in [
            json!({ "link": "leaf" }),
            json!({ "pane_id": watch, "link": "star" }),
        ] {
            assert_eq!(
                hit(&mut rig, "POST", &set_link, body.clone()).0,
                400,
                "{body}"
            );
        }
        let unknown = format!("/verb/desk/{}/layout/set_link", DeskId(uuid::Uuid::nil()));
        let body = json!({ "pane_id": watch });
        assert_eq!(hit(&mut rig, "POST", &unknown, body).0, 404);
    }

    /// The layout read names each chart's item and interval, so a switch of
    /// either, on the chart asked or on one linked to it, frames
    /// `desk/<id>/layout` once; a switch to what the chart shows frames none.
    #[test]
    fn a_charts_symbol_and_interval_frame_the_layout_that_names_them() {
        let (desks, first, second, _) = two_charts_and_a_watchlist();
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut heard = rig.app.changes.subscribe();
        let layout = format!("desk/{id}/layout");
        let mut hit = |rig: &mut app_fixture::Rig, method: &str, path: &str, body: Value| {
            while heard.try_recv().is_ok() {}
            let reply = rig.app.answer_wire(&ask(method, path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            assert_eq!(reply.status, 200, "{path}: {answer}");
            let framed = std::iter::from_fn(|| heard.try_recv().ok())
                .filter(|crate::wire::ws::Stamped(_, event)| {
                    matches!(event, taji_trading::ModelEvent::Changed { path } if *path == layout)
                })
                .count();
            (answer, framed)
        };
        for pane in [first, second] {
            let body = json!({ "pane_id": pane, "link": "leaf" });
            hit(&mut rig, "POST", &format!("/verb/{layout}/set_link"), body);
        }
        for (verb, body, framed, reads) in [
            (
                "set_symbol",
                json!({ "symbol": "equity:NVDA" }),
                1,
                ["equity:NVDA", "equity:NVDA"],
            ),
            (
                "set_symbol",
                json!({ "symbol": "equity:NVDA" }),
                0,
                ["equity:NVDA", "equity:NVDA"],
            ),
            (
                "set_timeframe",
                json!({ "timeframe": "1h" }),
                1,
                ["1h", "1h"],
            ),
        ] {
            let path = format!("/verb/desk/{id}/chart/{first}/{verb}");
            assert_eq!(
                hit(&mut rig, "POST", &path, body.clone()).1,
                framed,
                "{verb} {body}"
            );
            let (read, _) = hit(&mut rig, "GET", &format!("/read/{layout}"), Value::Null);
            let key = if verb == "set_symbol" {
                "symbol"
            } else {
                "timeframe"
            };
            let named = [first, second].map(|pane| {
                (read["panes"].as_array().expect("panes").iter())
                    .find(|p| p["paneId"] == pane)
                    .expect("the pane")[key]
                    .clone()
            });
            assert_eq!(named, reads.map(|word| json!(word)), "{verb}");
        }
    }

    /// A chart's `origin` in the layout read is its layers': adding a written
    /// plugin's layer, removing it, and an undo or redo of either each frame
    /// `desk/<id>/layout`, and the next read serves the origin then held.
    #[test]
    fn a_charts_layers_moving_frame_the_layout_its_origin_reads() {
        use crate::plugin::tests::{levels, of, written_at_two};
        let manifest = format!(
            "{}\n[[ui.layers]]\nid = \"framed-mine.lines\"\nlabel = \"Lines\"\nproduct = \"framed-mine.levels\"\nrenderer = \"taji.levels\"\n",
            levels("framed-mine")
        );
        taji_host::register_products(&taji_plugin::Manifest::parse(&manifest))
            .expect("its product");
        let (wake, _) = crate::data::wake_lanes();
        let registry = crate::plugin::Registry::new(&wake, None);
        (registry.seat(of(&manifest), None, None, written_at_two())).expect("seated");
        let (desks, chart) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.app.indicator_host = registry.indicators();
        rig.app.plugins = std::sync::Arc::new(registry);
        let mut heard = rig.app.changes.subscribe();
        let layout = format!("desk/{id}/layout");
        let mut posted = |rig: &mut app_fixture::Rig, verb: &str, body: Value| {
            let path = format!("/verb/desk/{id}/{verb}");
            let reply = rig.app.answer_wire(&ask("POST", &path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            assert_eq!(reply.status, 200, "{verb}: {answer}");
            let frames: Vec<taji_trading::ModelEvent> =
                std::iter::from_fn(|| heard.try_recv().ok())
                    .map(|crate::wire::ws::Stamped(_, event)| event)
                    .collect();
            let framed = (frames.iter()).any(
                |event| matches!(event, taji_trading::ModelEvent::Changed { path } if *path == layout),
            );
            (answer, framed)
        };
        let origin = |rig: &mut app_fixture::Rig| {
            let read = rig.app.answer_wire(&ask(
                "GET",
                &format!("/read/desk/{id}/layout"),
                &Value::Null,
            ));
            let read: Value = serde_json::from_slice(&read.body).expect("the layout");
            (read["panes"].as_array().expect("panes").iter())
                .find(|pane| pane["paneId"] == chart)
                .expect("the chart")["origin"]["name"]
                .clone()
        };
        assert_eq!(origin(&mut rig), Value::Null, "no layer yet");

        let body = json!({ "definition": "framed-mine.lines", "params": {} });
        let (bound, framed) = posted(&mut rig, &format!("chart/{chart}/add_indicator"), body);
        assert!(framed, "an added layer frames the layout: {bound}");
        assert_eq!(origin(&mut rig), json!("framed-mine@2"));
        let binding = (bound["node"].as_str().expect("its node").rsplit('/').next())
            .expect("its id")
            .to_string();

        let body = json!({ "id": binding });
        let (_, framed) = posted(&mut rig, &format!("chart/{chart}/remove_indicator"), body);
        assert!(framed, "a removed layer frames the layout");
        assert_eq!(origin(&mut rig), Value::Null);

        let (_, framed) = posted(&mut rig, "chart/undo", json!({}));
        assert!(framed, "an undo bringing the layer back frames the layout");
        assert_eq!(origin(&mut rig), json!("framed-mine@2"));
        let (_, framed) = posted(&mut rig, "chart/redo", json!({}));
        assert!(framed, "a redo removing it again frames the layout");
        assert_eq!(origin(&mut rig), Value::Null);
    }

    /// `chart/set_provider` keeps the pin with the pane's view and clears it
    /// on `null`; a provider not linked is 422 `not_linked`, nothing kept.
    #[test]
    fn set_provider_pins_and_clears_the_panes_provider() {
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let node = rig.app.wire_view(id, pane);
        let mut posted = |provider: Value| {
            let body = json!({ "pane_id": pane, "provider": provider });
            let path = format!("/verb/desk/{id}/chart/set_provider");
            let reply = rig.app.answer_wire(&ask("POST", &path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            let path = format!("/read/desk/{id}/chart/{pane}/view");
            let view = rig.app.answer_wire(&ask("GET", &path, &Value::Null));
            let view: Value = serde_json::from_slice(&view.body).expect("a JSON view");
            (reply.status, answer, view["pin"].clone())
        };
        let (status, answer, pin) = posted(json!("edgar"));
        assert_eq!((status, pin), (200, json!("edgar")), "{answer}");
        assert_eq!(answer["node"], node);
        let (status, answer, pin) = posted(json!("synthetic"));
        assert_eq!(
            (status, &answer["error"], pin),
            (422, &json!("not_linked"), json!("edgar")),
            "{answer}"
        );
        let (status, _, pin) = posted(Value::Null);
        assert_eq!((status, pin), (200, Value::Null));
    }

    /// `set_provider` naming a refused plugin's source answers as a bars read
    /// pinned to it, 501 `not_served` in the refusal's words, nothing kept; an
    /// unlinked first-party provider is still 422 `not_linked`. On a pane that
    /// is no chart the same refusal names no product.
    #[test]
    fn set_provider_to_a_refused_plugins_source_answers_as_a_read_pinned_to_it() {
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("index:SPX");
        let id = desks.active_id().expect("a Desk");
        let kind = taji_pane_layout::PaneKindRecord::Watchlist;
        let (answer_id, _) = desks
            .answer_add(id, kind, Value::Null, None, None, now_utc_secs())
            .expect("an answer");
        let mut rig = app_fixture::app(desks);
        let shut = "no sandbox: the canary gave no answer in 60 s";
        let (registry, _) = crate::plugin::tests::refused_feed(shut, rig.state.path());
        let config =
            crate::trading::config::for_accounts(&[], rig.state.path().to_path_buf(), None);
        let hub =
            taji_trading::hub::Hub::boot(&config, rig.app.tokio_handle.clone(), registry.vendors());
        rig.app.trading.hold(hub);
        let query = "symbols=index:SPX&timeframe=D&from=0&to=1800000000&provider=refused-feed";
        let read = crate::wire::data::bars(query, rig.app.trading.plane().as_ref(), 1_800_000_000)
            .expect_err("a refusal");
        let mut said: Value = serde_json::from_slice(&read.body).expect("a JSON body");
        // The read's whole refusal is its first symbol's, beside `missing`.
        said.as_object_mut().expect("a body").remove("missing");
        let read = (read.status, said);
        assert_eq!(read.0, 501, "{}", read.1);
        let mut posted = |provider: &str| {
            let body = json!({ "pane_id": pane, "provider": provider });
            let path = format!("/verb/desk/{id}/chart/set_provider");
            let reply = rig.app.answer_wire(&ask("POST", &path, &body));
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            let path = format!("/read/desk/{id}/chart/{pane}/view");
            let view = rig.app.answer_wire(&ask("GET", &path, &Value::Null));
            let view: Value = serde_json::from_slice(&view.body).expect("a JSON view");
            ((reply.status, answer), view["pin"].clone())
        };
        let unnamed = json!({ "error": "not_served", "reason": read.1["reason"] });
        assert_eq!(posted("refused-feed"), (read, Value::Null));
        let ((status, answer), pin) = posted("synthetic");
        assert_eq!(
            (status, &answer["error"], pin),
            (422, &json!("not_linked"), Value::Null),
            "{answer}"
        );
        let body = json!({ "pane_id": answer_id, "provider": "refused-feed" });
        let said = verb(&mut rig, id, "chart/set_provider", &body);
        assert_eq!(said, (501, unnamed));
        assert_eq!(pins(&mut rig, id), each(&[], "refused-feed"));
    }

    /// A Desk of two charts, a watchlist and an answer, and their ids: the
    /// first chart's, the watchlist's and the answer's.
    fn with_an_answer() -> (Desks, DeskId, [u32; 3]) {
        let (mut desks, chart, _, watch) = two_charts_and_a_watchlist();
        let id = desks.active_id().expect("a Desk");
        let kind = taji_pane_layout::PaneKindRecord::Watchlist;
        let (answer, _) = desks
            .answer_add(id, kind, Value::Null, None, None, now_utc_secs())
            .expect("an answer");
        (desks, id, [chart, watch, answer])
    }

    /// Every pane and answer `desk/<id>/layout` serves a `provider` on, with it.
    fn pins(rig: &mut app_fixture::Rig, desk: DeskId) -> std::collections::BTreeMap<u32, Value> {
        let (status, layout) = got(rig, &format!("/read/desk/{desk}/layout"));
        assert_eq!(status, 200, "{layout}");
        let mut pins = std::collections::BTreeMap::new();
        for (rows, id) in [("panes", "paneId"), ("answers", "pane_id")] {
            for row in layout[rows].as_array().expect("its rows") {
                if let Some(pin) = row.get("provider") {
                    let id = row[id].as_u64().expect("an id");
                    pins.insert(u32::try_from(id).expect("a pane id"), pin.clone());
                }
            }
        }
        pins
    }

    /// `POST /verb/desk/<desk>/<verb>`: the status and the body.
    fn verb(rig: &mut app_fixture::Rig, desk: DeskId, verb: &str, body: &Value) -> (u16, Value) {
        let path = format!("/verb/desk/{desk}/{verb}");
        let reply = rig.app.answer_wire(&ask("POST", &path, body));
        let answer = serde_json::from_slice(&reply.body).expect("a JSON body");
        (reply.status, answer)
    }

    /// `provider` on each of `panes`, as [`pins`] reads it.
    fn each(panes: &[u32], provider: &str) -> std::collections::BTreeMap<u32, Value> {
        (panes.iter())
            .map(|pane| (*pane, json!(provider)))
            .collect()
    }

    /// `rig`'s Desks written under the root returned and restored by another
    /// kernel.
    fn relaunched(
        mut rig: app_fixture::Rig,
        desk: DeskId,
    ) -> (app_fixture::Rig, tempfile::TempDir) {
        let root = tempfile::tempdir().expect("a desks root");
        rig.app.desks_root = Some(root.path().to_path_buf());
        let due = rig.app.last_persist + crate::persist_capture::PERSIST_INTERVAL;
        assert!(rig.app.persist_step(due));
        let mut next = app_fixture::app(Desks::empty());
        let kept = crate::desks_dir::load(root.path());
        next.app.restore_desks(kept, Some(desk), 800.0, 600.0);
        (next, root)
    }

    /// `set_provider` takes a pane of any kind and an answer, by the path or by
    /// `pane_id`: the layout is the one node changed, it serves the pin, no
    /// bars load, and a relaunch keeps it. A provider not linked is 422, a pane
    /// the Desk lacks 404, nothing kept of either; `null` leaves no view held.
    #[test]
    fn set_provider_pins_a_pane_of_any_kind_over_a_relaunch() {
        let (desks, id, [chart, watch, answer]) = with_an_answer();
        let mut rig = app_fixture::app(desks);
        let layout = format!("desk/{id}/layout");
        let mut heard = rig.app.changes.subscribe();
        let by_path = format!("chart/{watch}/set_provider");
        for (path, body) in [
            (by_path.as_str(), json!({ "provider": "edgar" })),
            (
                "chart/set_provider",
                json!({ "pane_id": answer, "provider": "edgar" }),
            ),
        ] {
            while heard.try_recv().is_ok() {}
            while rig.commands.try_recv().is_ok() {}
            let (status, said) = verb(&mut rig, id, path, &body);
            assert_eq!((status, &said["node"]), (200, &json!(layout)), "{said}");
            let framed: Vec<String> = std::iter::from_fn(|| heard.try_recv().ok())
                .filter_map(|crate::wire::ws::Stamped(_, event)| match event {
                    taji_trading::ModelEvent::Changed { path } => Some(path),
                    _ => None,
                })
                .collect();
            assert_eq!(framed, std::slice::from_ref(&layout), "{path}");
            assert!(rig.commands.try_recv().is_err(), "{path} loads nothing");
        }
        let (status, said) = verb(
            &mut rig,
            id,
            "chart/set_provider",
            &json!({ "provider": "edgar" }),
        );
        assert_eq!(status, 200, "{said}");
        assert_eq!(
            said["node"],
            rig.app.wire_view(id, chart),
            "no pane named is the Desk's chart"
        );

        let (status, said) = verb(&mut rig, id, &by_path, &json!({ "provider": "synthetic" }));
        assert_eq!(
            (status, &said["error"]),
            (422, &json!("not_linked")),
            "{said}"
        );
        let (status, said) = verb(
            &mut rig,
            id,
            "chart/999/set_provider",
            &json!({ "provider": "edgar" }),
        );
        assert_eq!((status, &said["error"]), (404, &json!("pane")), "{said}");

        let pinned = each(&[chart, watch, answer], "edgar");
        assert_eq!(pins(&mut rig, id), pinned);
        let (mut rig, _root) = relaunched(rig, id);
        assert_eq!(pins(&mut rig, id), pinned);

        for pane in [watch, answer] {
            let body = json!({ "pane_id": pane, "provider": null });
            assert_eq!(verb(&mut rig, id, "chart/set_provider", &body).0, 200);
        }
        let held = &rig.app.desks.active().expect("the Desk").pane_views;
        assert!(
            !held.contains_key(&watch) && !held.contains_key(&answer),
            "{held:?}"
        );
        assert_eq!(pins(&mut rig, id), each(&[chart], "edgar"));
    }

    /// An unlinked provider named on a pane that is no chart keeps nothing.
    #[test]
    fn set_provider_keeps_nothing_of_a_refusal_on_a_pane_that_is_no_chart() {
        let (desks, id, [_, watch, answer]) = with_an_answer();
        let mut rig = app_fixture::app(desks);
        for pane in [watch, answer] {
            let body = json!({ "pane_id": pane, "provider": "synthetic" });
            let (status, said) = verb(&mut rig, id, "chart/set_provider", &body);
            assert_eq!(
                (status, &said["error"]),
                (422, &json!("not_linked")),
                "{said}"
            );
            let held = &rig.app.desks.active().expect("the Desk").pane_views;
            assert!(!held.contains_key(&pane), "{held:?}");
        }
        assert_eq!(pins(&mut rig, id), each(&[], "synthetic"));
    }

    /// A pin on a provider not linked here, as an unlink leaves one, is served
    /// and outlives a refused verb, a link group left, another layout picked, a
    /// change of kind and a relaunch.
    #[test]
    fn a_pin_outlives_its_providers_link() {
        let (mut desks, id, [_, watch, answer]) = with_an_answer();
        let gone = taji_brokerage::ProviderId::register("synthetic").expect("a provider id");
        for pane in [watch, answer] {
            let desk = desks.active_mut().expect("a Desk");
            desk.pane_views.entry(pane).or_default().provider = Some(gone);
        }
        let mut rig = app_fixture::app(desks);
        let both = each(&[watch, answer], "synthetic");
        assert_eq!(pins(&mut rig, id), both);

        let body = json!({ "pane_id": watch, "provider": "synthetic" });
        let (status, said) = verb(&mut rig, id, "chart/set_provider", &body);
        assert_eq!(status, 422, "it is not linked here: {said}");
        for link in [json!("leaf"), Value::Null] {
            let body = json!({ "pane_id": watch, "link": link });
            assert_eq!(verb(&mut rig, id, "layout/set_link", &body).0, 200);
            assert_eq!(pins(&mut rig, id), both, "link {link}");
        }

        let first = (rig.app.desks.active())
            .and_then(taji_pane_layout::Desk::active_layout)
            .expect("its layout");
        let (status, said) = verb(&mut rig, id, "layouts/add", &json!({}));
        assert_eq!(status, 200, "{said}");
        assert_eq!(
            pins(&mut rig, id),
            each(&[answer], "synthetic"),
            "an answer is in no layout"
        );
        let (status, said) = verb(&mut rig, id, "layouts/pick", &json!({ "id": first }));
        assert_eq!(status, 200, "{said}");
        assert_eq!(pins(&mut rig, id), both, "back on the first layout");

        while rig.commands.try_recv().is_ok() {}
        for kind in ["chart", "watchlist"] {
            let body = json!({ "pane_id": watch, "kind": kind });
            let (status, said) = verb(&mut rig, id, "layout/set_kind", &body);
            assert_eq!(status, 200, "{said}");
            assert_eq!(pins(&mut rig, id), both, "as a {kind}");
        }
        let mut asked = None;
        while let Ok(command) = rig.commands.try_recv() {
            if let data::DataCommand::Subscribe { key, .. } = command {
                asked = Some(key.provider);
            }
        }
        assert_eq!(asked, Some(Some(gone)), "the new chart loads on it");

        let (mut rig, _root) = relaunched(rig, id);
        assert_eq!(pins(&mut rig, id), both);
    }

    /// A pin ends with its pane or its answer: no view of either is left.
    #[test]
    fn a_pin_ends_with_its_pane() {
        let (desks, id, [_, watch, answer]) = with_an_answer();
        let mut rig = app_fixture::app(desks);
        for pane in [watch, answer] {
            let body = json!({ "pane_id": pane, "provider": "edgar" });
            assert_eq!(verb(&mut rig, id, "chart/set_provider", &body).0, 200);
            let body = json!({ "pane_id": pane });
            let (status, said) = verb(&mut rig, id, "layout/close_pane", &body);
            assert_eq!(status, 200, "{said}");
            let held = &rig.app.desks.active().expect("the Desk").pane_views;
            assert!(!held.contains_key(&pane), "{held:?}");
        }
    }

    static REOPENS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "reopens-src",
        ..taji_plugin::vendor::Facts::NONE
    };
    static STAYS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "stays-src",
        ..taji_plugin::vendor::Facts::NONE
    };

    /// A source that reopens where `reopened` counts each reopen, else one that does not.
    struct Reopens {
        facts: &'static taji_plugin::vendor::Facts,
        reopened: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    }

    #[taji_plugin::async_trait]
    impl taji_plugin::vendor::Source for Reopens {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.facts
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            Some(taji_plugin::vendor::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::Vendor("unused".into()))
        }

        fn reopens(&self) -> bool {
            self.reopened.is_some()
        }

        fn reopen(&self) {
            if let Some(reopened) = &self.reopened {
                reopened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// `link/data/reopen` starts the named provider's source again, 200 `DataReopened`; a word no provider holds is 400
    /// `bad_ask`, and a source that does not reopen 409 `not_reopenable`, neither reopened.
    #[test]
    fn reopen_reopens_the_named_providers_source() {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let reopened = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sources: Vec<std::sync::Arc<dyn taji_plugin::vendor::Source>> = vec![
            std::sync::Arc::new(Reopens {
                facts: &REOPENS,
                reopened: Some(reopened.clone()),
            }),
            std::sync::Arc::new(Reopens {
                facts: &STAYS,
                reopened: None,
            }),
        ];
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            sources,
            rig.app.tokio_handle.clone(),
            taji_trading::hub::store::Store::temp(),
        );
        for id in ["reopens-src", "stays-src"] {
            let p = taji_brokerage::ProviderId::from_wire(id).expect("registered");
            taji_trading::hub::fake::reseat(&hub, p);
        }
        rig.app.trading.hold(hub);
        let mut posted = |provider: &str| {
            let body = json!({ "provider": provider });
            let reply = rig
                .app
                .answer_wire(&ask("POST", "/verb/link/data/reopen", &body))
                .settled();
            let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            (reply.status, answer)
        };
        assert_eq!(
            posted("reopens-src"),
            (200, json!({ "reopened": "reopens-src" }))
        );
        assert_eq!(reopened.load(std::sync::atomic::Ordering::SeqCst), 1);
        let (status, answer) = posted("no-such-src");
        assert_eq!(
            (status, &answer["error"]),
            (400, &json!("bad_ask")),
            "{answer}"
        );
        let (status, answer) = posted("stays-src");
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("not_reopenable")),
            "{answer}"
        );
        assert_eq!(reopened.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    static SIGN_WINDOW: [taji_plugin::vendor::SourceOption; 1] =
        [taji_plugin::vendor::SourceOption {
            key: "window",
            label: "The window",
            caption: "Bars from the window.",
            products: &[],
        }];
    static SIGNS_OUT: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "signs-out-src",
        options: &SIGN_WINDOW,
        ..taji_plugin::vendor::Facts::NONE
    };
    static KEEPS_NONE: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "keeps-none-src",
        options: &SIGN_WINDOW,
        ..taji_plugin::vendor::Facts::NONE
    };
    static ASKED_WRONG: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "asked-wrong-src",
        options: &SIGN_WINDOW,
        ..taji_plugin::vendor::Facts::NONE
    };

    /// A seated source whose option `window` keeps a sign-in while `kept`; `heard` records each
    /// switch of the option and each sign-out, in order.
    struct SignsOut {
        facts: &'static taji_plugin::vendor::Facts,
        kept: std::sync::atomic::AtomicBool,
        heard: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[taji_plugin::async_trait]
    impl taji_plugin::vendor::Source for SignsOut {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.facts
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            Some(taji_plugin::vendor::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::Vendor("unused".into()))
        }

        fn option(&self, _: &taji_plugin::Cx, key: &str, on: bool) {
            let word = if on { "on" } else { "off" };
            self.heard.lock().unwrap().push(format!("{key} {word}"));
        }

        fn option_signed_in(&self, key: &str) -> bool {
            key == "window" && self.kept.load(std::sync::atomic::Ordering::SeqCst)
        }

        async fn option_sign_out(&self, key: &str) -> Result<(), taji_plugin::vendor::VendorError> {
            self.heard.lock().unwrap().push(format!("{key} signed out"));
            self.kept.store(false, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    /// A rig holding a hub over a `SignsOut` of `facts`, seated, its option `window` switched on
    /// in the settings and the hub; what the source hears from then.
    fn signing_out(
        facts: &'static taji_plugin::vendor::Facts,
        kept: bool,
    ) -> (
        app_fixture::Rig,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let rig = app_fixture::app(desks);
        let heard = std::sync::Arc::default();
        let source = SignsOut {
            facts,
            kept: kept.into(),
            heard: std::sync::Arc::clone(&heard),
        };
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![std::sync::Arc::new(source)],
            rig.app.tokio_handle.clone(),
            taji_trading::hub::store::Store::temp(),
        );
        let p = taji_brokerage::ProviderId::from_wire(facts.id).expect("registered");
        taji_trading::hub::fake::reseat(&hub, p);
        rig.app.trading.hold(hub.clone());
        let settings = rig.app.settings.expect("the rig's settings");
        assert!(settings.put(&format!("data.{}.window", facts.id), json!(true)));
        hub.options_on(settings.options_on());
        heard.lock().unwrap().clear();
        (rig, heard)
    }

    fn sign_out(rig: &mut app_fixture::Rig, body: &Value) -> (u16, Value) {
        let reply = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/data/sign_out", body))
            .settled();
        let answer: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        (reply.status, answer)
    }

    fn window_on(rig: &app_fixture::Rig, facts: &'static taji_plugin::vendor::Facts) -> bool {
        let p = taji_brokerage::ProviderId::from_wire(facts.id).expect("registered");
        (rig.app.settings.expect("the rig's settings").options_on()).contains(&(p, "window"))
    }

    /// `link/data/sign_out` switches the option off, so its source stops it, and only then has the
    /// source forget the sign-in: 200 `DataSignedOut`.
    #[test]
    fn sign_out_turns_the_option_off_then_signs_out() {
        let (mut rig, heard) = signing_out(&SIGNS_OUT, true);
        assert_eq!(
            sign_out(
                &mut rig,
                &json!({"provider": "signs-out-src", "option": "window"})
            ),
            (
                200,
                json!({"provider": "signs-out-src", "option": "window"})
            )
        );
        assert_eq!(*heard.lock().unwrap(), ["window off", "window signed out"]);
        assert!(!window_on(&rig, &SIGNS_OUT), "the switch is off");
    }

    /// An option whose source keeps no sign-in is 409 `not_signed_in`, its switch left on.
    #[test]
    fn sign_out_with_nothing_kept_is_409_not_signed_in() {
        let (mut rig, heard) = signing_out(&KEEPS_NONE, false);
        let (status, answer) = sign_out(
            &mut rig,
            &json!({"provider": "keeps-none-src", "option": "window"}),
        );
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("not_signed_in")),
            "{answer}"
        );
        assert!(heard.lock().unwrap().is_empty());
        assert!(window_on(&rig, &KEEPS_NONE), "the switch stays on");
    }

    /// An option the provider does not declare, or a word no provider holds, is 400 `bad_ask`,
    /// nothing changed.
    #[test]
    fn sign_out_names_no_option_is_bad_ask() {
        let (mut rig, heard) = signing_out(&ASKED_WRONG, true);
        for body in [
            json!({"provider": "asked-wrong-src", "option": "nope"}),
            json!({"provider": "no-such-src", "option": "window"}),
        ] {
            let (status, answer) = sign_out(&mut rig, &body);
            assert_eq!(
                (status, &answer["error"]),
                (400, &json!("bad_ask")),
                "{body}: {answer}"
            );
        }
        assert!(heard.lock().unwrap().is_empty());
        assert!(window_on(&rig, &ASKED_WRONG), "the switch stays on");
    }

    /// A settings switch off the loop and the loop's own changes share the
    /// one counter: no two carry one `seq`, and a receiver hears every one in
    /// stamp order.
    #[test]
    fn an_off_loop_sender_is_stamped_in_total_order_with_the_loop() {
        const SWITCHES: usize = 500;
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let rig = app_fixture::app(desks);
        let mut heard = rig.app.changes.subscribe();
        let dir = tempfile::tempdir().expect("a settings dir");
        // The loop stamps before the switches start and after they end, so they
        // land between its first and last however the threads are scheduled.
        let mut ours = vec![rig.app.changed("ui/active")];
        let off = std::thread::spawn({
            let (changes, dir) = (rig.app.changes.clone(), dir.path().to_path_buf());
            move || {
                let settings = crate::wire::settings::Settings::load(&dir);
                let small = crate::wire::ws::Carried::default();
                for at in 0..SWITCHES {
                    let set = ask(
                        "POST",
                        "/verb/ui/settings/set",
                        &json!({ "key": "data.yahoo", "value": at % 2 == 0 }),
                    );
                    let reply = crate::wire::settings::intercept(&set, &settings, &changes, &small);
                    assert_eq!(reply.map(|reply| reply.status), Some(200));
                }
            }
        });
        // Under the ring's depth in all, so the receiver never lags.
        while !off.is_finished() && ours.len() < 2000 {
            ours.push(rig.app.changed("ui/active"));
        }
        off.join().expect("the switches");
        ours.push(rig.app.changed("ui/active"));
        let stamped: Vec<crate::wire::ws::Stamped> =
            std::iter::from_fn(|| heard.try_recv().ok()).collect();
        assert_eq!(
            stamped.len(),
            ours.len() + 2 * SWITCHES,
            "every change heard"
        );
        let seqs: Vec<u64> = stamped.iter().map(|stamped| stamped.0).collect();
        assert!(
            seqs.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "one counter, heard in its order"
        );
        let loop_seqs: Vec<u64> = (stamped.iter())
            .filter(|stamped| {
                matches!(&stamped.1, taji_trading::ModelEvent::Changed { path } if path == "ui/active")
            })
            .map(|stamped| stamped.0)
            .collect();
        assert_eq!(
            loop_seqs, ours,
            "the loop's own seqs, as `changed` returned them"
        );
        let (first, last) = (ours[0], ours[ours.len() - 1]);
        assert!(
            (stamped.iter()).any(|stamped| {
                stamped.0 > first
                    && stamped.0 < last
                    && matches!(&stamped.1, taji_trading::ModelEvent::Changed { path } if path == "link")
            }),
            "the off-loop switches landed between the loop's changes"
        );
    }

    /// A memo dirtied without a compose (a `link` frame made off the loop,
    /// as a strategy's change is) clears the carried link, so a `link`
    /// entry pending in the same envelope goes path-only and the window
    /// rereads it.
    #[test]
    fn a_dirtied_memo_clears_the_carried_link() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let small = crate::wire::ws::Carried::default();
        rig.app.small = Some(small.clone());
        rig.seat_link(state.path());
        rig.app.carry("link");
        assert!(small.lock().unwrap().link.is_some(), "link stored");
        rig.app
            .user_event(UserEvent::Trading(taji_trading::ModelEvent::Changed {
                path: "link".into(),
            }));
        assert!(
            small.lock().unwrap().link.is_none(),
            "a stale link stayed carried"
        );
    }

    /// A row written behind the memo's back is not read until a frame on
    /// `link` takes it; what booted is read live on every read.
    #[test]
    fn the_overlay_is_live_and_the_skeleton_is_not() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let link = rig.app.linked();
        assert_eq!(ids(&link), ["taji_sim"]);
        assert_eq!(link["accounts"][0]["reason"], Value::Null, "{link}");

        taji_trading::accounts::mint(
            state.path(),
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA0000000000",
            "",
            "alpaca",
        )
        .expect("a second row");
        assert_eq!(ids(&rig.app.linked()), ["taji_sim"], "the skeleton holds");

        rig.app.trading.unbind("taji_sim", "no credential");
        let link = rig.app.linked();
        assert_eq!(link["accounts"][0]["reason"], "no credential", "{link}");
        assert_eq!(link["accounts"][0]["state"], "unbound", "{link}");

        rig.app.changed("link");
        assert!(
            rig.app.link_memo.borrow().is_none(),
            "a link frame takes it"
        );
        rig.seat_link(state.path());
        assert_eq!(
            ids(&rig.app.linked()),
            ["taji_sim", "alpaca_paper_0000"],
            "the next fill reads the row"
        );
    }

    /// `verb` reads the root's `trading` and `link` only once `app_verb` has
    /// returned without acting: the fields fill off the App's `RefCell`
    /// with no verb's `borrow_mut` open.
    #[test]
    fn a_trading_verb_after_app_verb_fills_the_root_without_a_borrow_panic() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let (reply, _, (filled, builds)) = rig.app.answer_lazily(
            &ask(
                "POST",
                "/verb/trading/taji_sim/orders/1/cancel",
                &Value::Null,
            ),
            false,
            |root, builds| (root.filled(), builds),
        );
        let body = String::from_utf8_lossy(&reply.body).into_owned();
        assert_eq!(reply.status, 409, "{body}");
        assert!(body.contains("not_bound"), "{body}");
        assert_eq!(
            filled,
            ["link", "trading"].into_iter().collect(),
            "{filled:?}"
        );
        assert_eq!(builds, 0, "a trading verb builds no tree");

        // A getter under a verb's open `borrow_mut` is the assertion's, not a
        // bare `RefCell` panic.
        let app = std::cell::RefCell::new(&mut rig.app);
        let root = LazyRoot::new(&app, false);
        let held = app.borrow_mut();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::wire::RootSource::ui(&root);
        }))
        .expect_err("a getter under a borrow_mut");
        drop(held);
        let words = panicked
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panicked.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_default();
        assert!(words.contains("inside a verb's borrow_mut"), "{words}");
    }

    /// The done-check: `read/ui` builds no tree and no `link`, a chart verb
    /// neither the tree nor anything above the Desk, a chart read the tree
    /// alone, `GET /` each of them once.
    #[test]
    fn a_read_ui_builds_no_tree_and_no_link_and_a_chart_verb_no_root() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let mut asked = |method: &str, path: &str, body: &Value| {
            let (reply, _, seen) =
                rig.app
                    .answer_lazily(&ask(method, path, body), false, |root, builds| {
                        (root.filled(), builds)
                    });
            assert!(
                reply.status < 300,
                "{path}: {}",
                String::from_utf8_lossy(&reply.body)
            );
            seen
        };
        let none = std::collections::BTreeSet::new();

        let (filled, builds) = asked("GET", "/read/ui", &Value::Null);
        assert_eq!(
            (filled, builds),
            (["ui"].into_iter().collect(), 0),
            "read/ui"
        );

        let (filled, builds) = asked(
            "POST",
            &format!("/verb/desk/{id}/chart/add_annotation"),
            &annotation(150.0),
        );
        assert_eq!((filled, builds), (none.clone(), 0), "a chart verb");

        let (filled, builds) = asked(
            "POST",
            &format!("/verb/desk/{id}/chart/set_timeframe"),
            &json!({ "timeframe": "D" }),
        );
        assert_eq!((filled, builds), (none.clone(), 0), "a nav verb");

        let (filled, builds) = asked("GET", &format!("/read/desk/{id}/chart/view"), &Value::Null);
        assert_eq!((filled, builds), (none.clone(), 1), "a chart read");

        let (filled, builds) = asked("GET", "/", &Value::Null);
        assert_eq!(builds, 1, "GET / builds the tree once");
        for field in ["listings", "link", "data", "trading", "agent", "plugins"] {
            assert!(filled.contains(field), "GET / built no {field}: {filled:?}");
        }
    }

    /// Two chart panes beside a book: a chart verb routes through the live
    /// Desk's `index_of` to the pane it names, answers that pane's node, and a
    /// path naming no chart lists the charts, each building no tree.
    #[test]
    fn a_chart_verb_routes_by_the_desks_index_across_two_panes() {
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let (second, book) = crate::tree::tests::beside_a_chart_and_a_book(&mut desks, first);
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut asked = |path: String| {
            let (reply, _, builds) = rig.app.answer_lazily(
                &ask("POST", &path, &annotation(150.0)),
                false,
                |_, builds| builds,
            );
            assert_eq!(builds, 0, "{path} built a tree");
            (
                reply.status,
                String::from_utf8_lossy(&reply.body).into_owned(),
            )
        };

        let (status, body) = asked(format!("/verb/desk/{id}/chart/{second}/add_annotation"));
        assert_eq!(status, 200, "{body}");
        assert!(
            body.contains(&format!("desk/{id}/chart/{second}/objects/")),
            "{body}"
        );

        let (status, body) = asked(format!("/verb/desk/{id}/chart/add_annotation"));
        assert_eq!(status, 404, "{body}");
        assert!(
            body.contains(&format!(
                "this Desk has 2 panes; name one: chart/{first}, chart/{second}"
            )),
            "{body}"
        );

        let (status, body) = asked(format!("/verb/desk/{id}/chart/{book}/add_annotation"));
        assert_eq!(status, 404, "a book pane is no chart: {body}");
    }

    /// A drawing or pane made over the wire is its token's: the agent's are the
    /// agent's, every other token's the user's, and the agent's `remove_pane`
    /// leaves a pane the window split.
    #[test]
    fn a_wire_made_drawing_or_pane_is_its_callers() {
        use taji_plugin::Scope;
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let mut asked = |scope: Scope, method: &str, path: String, body: Value| {
            let mut request = ask(method, &path, &body);
            request.scope = scope;
            let reply = rig.app.answer_wire(&request);
            let answer: Value = serde_json::from_slice(&reply.body).expect("json");
            (reply.status, answer)
        };
        let mut owners = Vec::new();
        for scope in [Scope::Local, Scope::Page, Scope::Agent] {
            let path = format!("/verb/desk/{id}/chart/{pane}/add_annotation");
            let (status, drawn) = asked(scope, "POST", path, annotation(150.0));
            assert_eq!(status, 200, "{drawn}");
            let node = drawn["node"].as_str().expect("the object's node");
            let (status, object) = asked(scope, "GET", format!("/read/{node}"), Value::Null);
            assert_eq!(status, 200, "{object}");
            owners.push(object["source"]["owner"].clone());
        }
        assert_eq!(owners, [json!("user"), json!("user"), json!("agent")]);

        let path = format!("/verb/desk/{id}/layout/add_pane");
        let (status, split) = asked(Scope::Page, "POST", path.clone(), json!({}));
        assert_eq!(status, 200, "{split}");
        let (status, added) = asked(Scope::Agent, "POST", path, json!({}));
        assert_eq!(status, 200, "{added}");
        let (status, refused) = asked(
            Scope::Agent,
            "POST",
            format!("/verb/desk/{id}/layout/remove_pane"),
            json!({ "pane_id": split["pane_ids"][0] }),
        );
        assert_eq!(status, 409, "{refused}");
        assert!(
            refused["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("created by the user")),
            "{refused}"
        );
    }

    /// A plugin's pane word over the layout verbs: one an enabled plugin
    /// declares is added and rekinded to, an undeclared one is 409
    /// `declined`, and the pane is kept through capture and restore with its
    /// plugin gone.
    #[test]
    fn a_plugins_pane_kind_is_planned_by_the_registry_and_outlives_it() {
        let (mut desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let (_, book) = crate::tree::tests::beside_a_chart_and_a_book(&mut desks, first);
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let dir = tempfile::tempdir().expect("a package root");
        let manifest = crate::plugin::tests::windowed("solo", "");
        let code = crate::plugin::tests::package(
            dir.path(),
            "solo",
            &manifest,
            &["ui/index.js", "ui/levels.svg"],
        );
        let registry = crate::plugin::Registry::new(&rig.app.wake, None);
        registry
            .seat(
                crate::plugin::tests::of(&manifest),
                None,
                Some(&code),
                Default::default(),
            )
            .expect("seated");
        rig.app.plugins = std::sync::Arc::new(registry);
        let mut post = |verb: &str, body: Value| {
            let reply = rig.answer(&ask(
                "POST",
                &format!("/verb/desk/{id}/layout/{verb}"),
                &body,
            ));
            let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            (reply.status, body)
        };

        let (status, body) = post(
            "add_pane",
            json!({"anchor_pane_id": first, "position": "below", "kind": "solo.levels"}),
        );
        assert_eq!(status, 200, "{body}");
        let levels = body["pane_ids"][0].as_u64().expect("the new pane") as u32;
        let (status, body) = post("set_kind", json!({"pane_id": book, "kind": "solo.levels"}));
        assert_eq!(status, 200, "{body}");
        for (verb, ask) in [
            (
                "add_pane",
                json!({"anchor_pane_id": first, "position": "right", "kind": "solo.say"}),
            ),
            ("set_kind", json!({"pane_id": book, "kind": "solo.say"})),
        ] {
            let (status, body) = post(verb, ask);
            assert_eq!(
                (status, body["error"].clone()),
                (409, json!("declined")),
                "{body}"
            );
            assert!(
                body["reason"]
                    .as_str()
                    .is_some_and(|r| r.contains("solo.say is not a pane kind of an enabled plugin")),
                "{body}"
            );
        }

        rig.app.plugins = std::sync::Arc::new(crate::plugin::Registry::default());
        let plugin = taji_pane_layout::PaneKindRecord::Plugin("solo.levels".into());
        let (meta, record) = taji_pane_layout::persist::capture(rig.app.desks.active().unwrap());
        let record = taji_pane_layout::persist::decode(
            taji_pane_layout::LAYOUT_SCHEMA_VERSION,
            &taji_pane_layout::persist::encode(&record),
        )
        .expect("decodes");
        let (panes, _) = restored_panes(meta.id, &record.panes, 800.0, 600.0, &default_tz());
        let restored = taji_pane_layout::Desk::from_record(meta, &record, panes, &mut |_| None)
            .expect("restores");
        let grid = restored.layout.as_grid().expect("a grid");
        assert_eq!(grid.pane_kind(levels), Some(plugin.clone()));
        assert_eq!(grid.pane_kind(book), Some(plugin));
    }

    /// A stored pane whose props its kind refuses loads with null props, as a
    /// pane not yet configured; props that fit load as stored.
    #[test]
    fn a_stored_panes_props_its_kind_refuses_load_null() {
        let record = |pane_id: u32, props: Value| taji_pane_layout::PaneRecord {
            props,
            ..taji_pane_layout::PaneRecord::of_kind(
                pane_id,
                taji_pane_layout::PaneKindRecord::Plugin(crate::stock_panes::CARD.into()),
            )
        };
        let fits = json!({"study": "study-1"});
        let records = [record(1, json!({"nope": 1})), record(2, fits.clone())];
        let (panes, _) = restored_panes(DeskId::new(), &records, 800.0, 600.0, &default_tz());
        let props = |id: u32| {
            (panes[&id]
                .as_any()
                .downcast_ref::<taji_pane_layout::KindPane>())
            .map(|pane| pane.props.clone())
        };
        assert_eq!(props(1), Some(Value::Null));
        assert_eq!(props(2), Some(fits));
    }

    /// A stored answer's props its kind refuses load null at boot, as a grid
    /// pane's do; props that fit load as stored.
    #[test]
    fn a_stored_answers_props_its_kind_refuses_load_null() {
        let (mut desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let fits = json!({"study": "study-1"});
        let answer = |pane_id: u32, props: Value| taji_pane_layout::Answer {
            pane_id,
            kind: taji_pane_layout::PaneKindRecord::Plugin(crate::stock_panes::CARD.into()),
            props,
            chat: None,
            at_utc: 0,
            last_focus_utc: 0,
            focus_seq: u64::from(pane_id),
            lease: None,
        };
        desks.get_mut(id).expect("the Desk").answers =
            vec![answer(90, json!({"nope": 1})), answer(91, fits.clone())];
        let mut kept = app_fixture::app(desks);
        let root = tempfile::tempdir().expect("a desks root");
        kept.app.desks_root = Some(root.path().to_path_buf());
        assert!(
            kept.app
                .persist_step(kept.app.last_persist + crate::persist_capture::PERSIST_INTERVAL)
        );
        let mut rig = app_fixture::app(Desks::empty());
        rig.app
            .restore_desks(crate::desks_dir::load(root.path()), Some(id), 800.0, 600.0);
        let answers = &rig.app.desks.get_mut(id).expect("the Desk").answers;
        let props = |pane: u32| answers.iter().find(|a| a.pane_id == pane).map(|a| &a.props);
        assert_eq!(props(90), Some(&Value::Null));
        assert_eq!(props(91), Some(&fits));
    }

    /// A compiled-in plugin's manifest rows are its kinds, over the wire:
    /// `add_pane` takes one while it is enabled and the layout lists it; an
    /// undeclared word, or the plugin disabled, is 409 `declined`.
    #[test]
    fn a_compiled_in_plugins_pane_kind_is_placed() {
        let (desks, first) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let built = crate::plugin::tests::of(
            "id = \"built\"\nname = \"Built\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\
             [[ui.panes]]\nkind = \"built.page\"\nlabel = \"Page\"\n",
        );
        rig.plug(vec![built.clone()]);
        let mut hit = |method: &str, path: String, body: Value| {
            let reply = rig.answer(&ask(method, &path, &body));
            let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
            (reply.status, body)
        };
        let add = |hit: &mut dyn FnMut(&str, String, Value) -> (u16, Value), kind: &str| {
            hit(
                "POST",
                format!("/verb/desk/{id}/layout/add_pane"),
                json!({"anchor_pane_id": first, "position": "right", "kind": kind}),
            )
        };

        let (status, body) = add(&mut hit, "built.page");
        assert_eq!(status, 200, "{body}");
        let page = body["pane_ids"][0].as_u64().expect("the new pane");
        let (status, layout) = hit("GET", format!("/read/desk/{id}/layout"), Value::Null);
        assert_eq!(status, 200, "{layout}");
        assert!(
            (layout["panes"].as_array().expect("panes").iter())
                .any(|p| p["paneId"] == page && p["kind"] == "built.page"),
            "{layout}"
        );

        let declined = |(status, body): (u16, Value), word: &str| {
            assert_eq!(
                (status, &body["error"]),
                (409, &json!("declined")),
                "{body}"
            );
            let reason = format!("{word} is not a pane kind of an enabled plugin");
            assert!(
                body["reason"].as_str().is_some_and(|r| r.contains(&reason)),
                "{body}"
            );
        };
        declined(add(&mut hit, "built.other"), "built.other");
        built.off(true);
        declined(add(&mut hit, "built.page"), "built.page");
    }

    /// Every app-level read answers byte for byte through the lazy root as
    /// through the root built whole off the same builders.
    #[test]
    fn the_lazy_root_answers_as_the_root_built_whole() {
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let mut paths: Vec<String> = [
            "/",
            "desks",
            "ui",
            "ui/cursor",
            "ui/point",
            "ui/takeaway",
            "ui/sources",
            "link",
            "link/vault",
            "link/accounts",
            "link/linking",
            "data",
            "data/hub",
            "data/liveness",
            "agent",
            "update",
            "busy",
            "plugins",
            "catalog",
            "trading/taji_sim/account",
        ]
        .iter()
        .map(|node| match *node {
            "/" => "/".to_string(),
            node => format!("/read/{node}"),
        })
        .collect();
        paths.extend([
            format!("/read/desk/{id}"),
            format!("/read/desk/{id}/chart/{pane}/view"),
            "/describe/link".to_string(),
            "/describe/desks".to_string(),
            "/describe/ui".to_string(),
        ]);
        for path in paths {
            let request = ask("GET", &path, &Value::Null);
            let whole = {
                let app = &rig.app;
                let root = app.wire_root();
                let tree = app.tree();
                crate::wire::answer(
                    &root,
                    &tree.as_ref(),
                    &|id| app.tree_of(id),
                    &request,
                    &mut crate::wire::WireCtx {
                        spawn: &|_| panic!("a read spawns nothing"),
                        chart: &mut |_| panic!("a read is no chart verb"),
                        layout: &mut |_, _| panic!("a read is no layout verb"),
                        app: &mut |_| panic!("a read is no app verb"),
                        plugins: &app.plugins.clone(),
                        installed: &app.installed.clone(),
                    },
                )
            };
            let lazy = rig.app.answer_wire(&request);
            assert_eq!(
                (lazy.status, String::from_utf8_lossy(&lazy.body)),
                (whole.status, String::from_utf8_lossy(&whole.body)),
                "{path}"
            );
        }
    }

    /// This thread's read syscalls so far (`/proc/thread-self/io`), `None`
    /// without task IO accounting.
    #[cfg(target_os = "linux")]
    fn reads() -> Option<u64> {
        std::fs::read_to_string("/proc/thread-self/io")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("syscr: "))?
            .parse()
            .ok()
    }

    /// After the first request, `read/ui` reads no file at all and a chart
    /// verb reads only what `tree_of`'s device budget does (a parse): the
    /// count is the kernel's own, every read syscall this thread made.
    #[cfg(target_os = "linux")]
    #[test]
    fn read_ui_reads_no_file_and_a_chart_verb_only_the_budget_after_the_first_request() {
        let Some(first) = reads() else {
            return;
        };
        let probe = reads().expect("the count") - first;
        let during = |work: &mut dyn FnMut()| {
            let at = reads().expect("the count");
            work();
            reads().expect("the count") - at - probe
        };
        let state = tempfile::tempdir().expect("a state dir");
        taji_trading::accounts::ensure_sim(state.path()).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let id = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.seat_link(state.path());
        let verb = ask(
            "POST",
            &format!("/verb/desk/{id}/chart/add_annotation"),
            &annotation(150.0),
        );
        rig.app.answer_wire(&ask("GET", "/", &Value::Null));
        rig.app.answer_wire(&verb);

        let ui = during(&mut || {
            rig.app.answer_wire(&ask("GET", "/read/ui", &Value::Null));
        });
        assert_eq!(ui, 0, "read/ui read a file");
        let budget = during(&mut || {
            let _ = crate::data::budget::device_at(&taji_persist::state_dir());
        });
        let charted = during(&mut || {
            rig.app.answer_wire(&verb);
        });
        assert_eq!(charted, budget, "a chart verb read past the device budget");
    }
}

#[cfg(test)]
mod turn_timing_tests {
    use super::*;

    /// A subscription a test seats on a pane: only its id routes.
    struct Seated(u64);

    impl taji_chart::PipelineSubscription for Seated {
        fn request_id(&self) -> u64 {
            self.0
        }
    }

    /// Loads land in one `turn()` over its budget: it warns once, naming
    /// what it drained; the quiet turn after it does not. The budget is this
    /// thread's, zero, so the warn never waits on the clock, and the drain
    /// count is the marker: the log capture is the whole process's. A drain
    /// stops at `TURN_BUDGET`, so a slow run lands fewer than the three sent.
    #[test]
    fn a_turn_over_the_budget_warns_once_with_its_drain_count() {
        let logged = crate::logged();
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(7)));
        let mut rig = app_fixture::app(desks);
        let bar = |i: i64| taji_types::OHLCV {
            time: 1_600_000_000 + i * 300,
            open: px::from_f64(100.0).unwrap(),
            high: px::from_f64(101.0).unwrap(),
            low: px::from_f64(99.0).unwrap(),
            close: px::from_f64(100.5).unwrap(),
            volume: px::from_f64(1.0).unwrap(),
            ..taji_types::OHLCV::default()
        };
        for _ in 0..3 {
            rig.feed
                .send(DataMessage::AtomicLoad {
                    bars: (0..1_000).map(bar).collect(),
                    source: data::BarSource::Store,
                    request_id: 7,
                    key: data::SubscriptionKey::new(
                        crate::it("equity:AAPL"),
                        Timeframe::FiveMinute,
                    ),
                })
                .expect("the feed");
        }
        let over = |lines: &[String]| {
            lines
                .iter()
                .filter(|line| {
                    line.starts_with("turn ")
                        && line.contains("[AtomicLoadx")
                        && line.ends_with("over the 16 ms budget")
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let before = over(&logged.lock().unwrap());

        // Any drain is over a zero budget, so the warn never waits on the
        // clock; the quiet turn after it runs under a budget no turn reaches.
        telemetry::set_frame(Some(Duration::ZERO));
        rig.app.turn();
        let after = over(&logged.lock().unwrap());
        let new: Vec<_> = after[before.len()..].to_vec();
        assert_eq!(new.len(), 1, "{new:?}");
        assert!(
            (1..=3).any(|n| new[0].contains(&format!("drained={n} [AtomicLoadx{n}]"))),
            "{new:?}"
        );

        telemetry::set_frame(Some(Duration::from_secs(60)));
        rig.app.turn();
        assert_eq!(over(&logged.lock().unwrap()).len(), after.len());
        telemetry::set_frame(None);
    }

    /// An event that holds the loop past a frame stays quiet at the default
    /// log, which keeps warnings on: its line is `crate::timing`'s debug run's.
    #[test]
    fn an_event_over_the_budget_is_quiet_without_the_timing_target() {
        let logged = crate::logged();
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(8)));
        let mut rig = app_fixture::app(desks);
        let bar = |i: i64| taji_types::OHLCV {
            time: 1_600_000_000 + i * 300,
            open: px::from_f64(100.0).unwrap(),
            high: px::from_f64(101.0).unwrap(),
            low: px::from_f64(99.0).unwrap(),
            close: px::from_f64(100.5).unwrap(),
            volume: px::from_f64(1.0).unwrap(),
            ..taji_types::OHLCV::default()
        };
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: (0..400_000).map(bar).collect(),
                source: data::BarSource::Store,
                request_id: 8,
                key: data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute),
            })
            .expect("the feed");
        // The load's turn is not what this test warns about: keep it quiet
        // under a budget it cannot reach, so the capture other tests read
        // carries no turn line from here.
        telemetry::set_frame(Some(Duration::from_secs(60)));
        rig.app.turn();
        assert!(!telemetry::timing_on(), "the test log is warnings only");
        let (reply, answered) = std::sync::mpsc::sync_channel(1);
        let request = crate::wire::Request {
            method: "GET".into(),
            path: "/".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        // A zero budget: the read is over it however fast this box is.
        telemetry::set_frame(Some(Duration::ZERO));
        rig.app.user_event(UserEvent::Wire { request, reply });
        telemetry::set_frame(None);
        assert!(answered.try_recv().is_ok(), "the read was answered");
        let held = logged
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains("held the loop"))
            .cloned()
            .collect::<Vec<_>>();
        assert!(held.is_empty(), "{held:?}");
    }

    /// With the log off a wire answer counts nothing the tree copied; timed,
    /// it does, and splits the tree's time by stage.
    #[test]
    fn an_untimed_answer_counts_no_tree_cost() {
        let (desks, _pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let request = crate::wire::Request {
            method: "GET".into(),
            path: "/".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let (_, untimed) = rig.app.answer_wire_timed(&request, false);
        assert!(untimed.cost.is_none(), "{:?}", untimed.cost);
        assert!(untimed.stages.is_none(), "{:?}", untimed.stages);
        let (_, timed) = rig.app.answer_wire_timed(&request, true);
        assert_eq!(timed.cost.map(|c| c.charts), Some(1));
        // The stages split the tree's time: none more than it, from_desk some.
        let stages = timed.stages.expect("timed, the tree's stages");
        let summed: f64 = stages.0.iter().sum();
        assert!(summed <= timed.tree_ms, "{stages:?} over {}", timed.tree_ms);
        assert!(stages.ms(telemetry::Stage::FromDesk) > 0.0, "{stages:?}");
    }

    /// Timed, `GET /` splits what it answered after the tree into fields, the
    /// Desk's node and the serializing, together no more than the answer;
    /// untimed, or any other route, it carries no split.
    #[test]
    fn a_timed_get_root_splits_its_answer() {
        let (desks, _pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let mut request = crate::wire::Request {
            method: "GET".into(),
            path: "/".into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let (_, untimed) = rig.app.answer_wire_timed(&request, false);
        assert!(untimed.body.is_none(), "{:?}", untimed.body);
        let (_, timed) = rig.app.answer_wire_timed(&request, true);
        let body = timed.body.expect("timed, GET /'s split");
        assert!(body.desk_ms > 0.0 && body.serialize_ms > 0.0, "{body:?}");
        let summed = body.fields_ms + body.desk_ms + body.serialize_ms;
        assert!(
            summed <= timed.answer_ms + 0.01,
            "{body:?} over {}",
            timed.answer_ms
        );
        request.path = "/read/ui".into();
        let (_, read) = rig.app.answer_wire_timed(&request, true);
        assert!(read.body.is_none(), "{:?}", read.body);
    }
}

#[cfg(test)]
mod wire_range_tests {
    use super::*;

    /// A subscription a test seats on a pane: only its id routes.
    struct Seated(u64);

    impl taji_chart::PipelineSubscription for Seated {
        fn request_id(&self) -> u64 {
            self.0
        }
    }

    /// A reach short of a wire range's start neither clears the kernel's
    /// own scroll ask nor spends one of the range's chunks; a reach to the
    /// start applies the range.
    #[test]
    fn a_reach_spends_no_range_chunk() {
        const T: i64 = 1_600_000_000;
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(7)));
        let mut rig = app_fixture::app(desks);
        let key = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let bars = |from: i64, n: i64| -> Vec<taji_types::OHLCV> {
            (0..n)
                .map(|i| taji_types::OHLCV {
                    time: from + i * 300,
                    open: px::from_f64(100.0).unwrap(),
                    high: px::from_f64(101.0).unwrap(),
                    low: px::from_f64(99.0).unwrap(),
                    close: px::from_f64(100.5).unwrap(),
                    volume: px::from_f64(1.0).unwrap(),
                    ..taji_types::OHLCV::default()
                })
                .collect()
        };
        let reach = |bars: Vec<taji_types::OHLCV>| DataMessage::DeepHistory {
            bars,
            exhausted: false,
            refused: None,
            scroll: false,
            more: false,
            source: data::BarSource::Store,
            request_id: 7,
            key: key.clone(),
        };
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars: bars(T, 100),
                source: data::BarSource::Store,
                request_id: 7,
                key: key.clone(),
            })
            .expect("the feed");
        rig.app.turn();
        let desk = rig.app.desks.active_id().expect("a desk");
        let (start, end) = (T - 300 * 300, T + 50 * 300);
        assert!(matches!(
            rig.app.load_wire_range(desk, pane, start, end),
            Some(Ok(crate::wire::Charted::Loading))
        ));
        assert!(rig.app.scrolling());

        rig.feed
            .send(reach(bars(T - 100 * 300, 100)))
            .expect("the feed");
        rig.app.turn();
        assert_eq!(rig.app.pending_wire_range.map(|range| range.4), Some(1));
        assert!(rig.app.scrolling(), "the scroll ask is still out");

        rig.feed.send(reach(bars(start, 200))).expect("the feed");
        rig.app.turn();
        assert!(rig.app.pending_wire_range.is_none(), "the range applied");
        let first = chart_engine_ref(
            rig.app
                .desks
                .active()
                .and_then(|desk| desk.layout.as_grid()),
            Some(pane),
        )
        .and_then(|engine| engine.bars().first().map(|bar| bar.time));
        assert_eq!(first, Some(start));
        assert!(rig.app.scrolling());
    }

    /// One pane's end of history leaves the others on the trigger, the primary
    /// included: a pane's end counts for its series alone.
    #[test]
    fn one_panes_end_of_history_leaves_the_other_on_the_trigger() {
        const T: i64 = 1_600_000_000;
        let (mut desks, primary) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let other = desks.mint_pane_id();
        let grid = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(other, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        for (pane, seat) in [(primary, 7), (other, 8)] {
            grid.chart_pane_mut(pane)
                .expect("the pane")
                .set_pipeline_subscription(Box::new(Seated(seat)));
        }
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(primary);
        let mut rig = app_fixture::app(desks);
        let aapl = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let msft = data::SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::FiveMinute);
        for (request_id, key) in [(7, &aapl), (8, &msft)] {
            let bars = (0..3_000)
                .map(|i| taji_types::OHLCV {
                    time: T + i * 300,
                    open: px::from_f64(100.0).unwrap(),
                    high: px::from_f64(101.0).unwrap(),
                    low: px::from_f64(99.0).unwrap(),
                    close: px::from_f64(100.5).unwrap(),
                    volume: px::from_f64(1.0).unwrap(),
                    ..taji_types::OHLCV::default()
                })
                .collect();
            rig.feed
                .send(DataMessage::AtomicLoad {
                    bars,
                    source: data::BarSource::Store,
                    request_id,
                    key: key.clone(),
                })
                .expect("the feed");
        }
        // A turn's drain stops at TURN_BUDGET once a message has run whole, so
        // the second load may land a turn later; each turn applies at least one.
        let received = |app: &App, pane| {
            (app.desks.active())
                .and_then(|desk| desk.layout.as_grid())
                .and_then(|grid| grid.chart_pane(pane))
                .is_some_and(|pane| pane.atomic_load_received())
        };
        for _ in 0..2 {
            if [primary, other]
                .iter()
                .all(|&pane| received(&rig.app, pane))
            {
                break;
            }
            rig.app.turn();
        }
        for pane in [primary, other] {
            chart_engine_mut(
                rig.app
                    .desks
                    .active_mut()
                    .and_then(|desk| desk.layout.as_grid_mut()),
                Some(pane),
                taji_chart::DirtyReasons::VIEWPORT,
            )
            .expect("the engine")
            .set_visible_time_window(T, T + 100 * 300)
            .expect("in the extent");
            rig.app.panned.insert(pane);
        }
        let ended = |rig: &mut app_fixture::Rig, key: &data::SubscriptionKey, request_id| {
            rig.feed
                .send(DataMessage::DeepHistory {
                    bars: Vec::new(),
                    exhausted: true,
                    refused: None,
                    scroll: true,
                    more: false,
                    source: data::BarSource::Store,
                    request_id,
                    key: key.clone(),
                })
                .expect("the feed");
            rig.app.turn();
            rig.app.older_ask().map(|(key, ..)| key)
        };
        assert_eq!(ended(&mut rig, &msft, 8), Some(aapl.clone()), "the primary");
        assert_eq!(ended(&mut rig, &aapl, 7), None, "both ended");
        rig.app.deep_history_exhausted.remove(&msft);
        assert_eq!(rig.app.older_ask().map(|(key, ..)| key), Some(msft.clone()));
        rig.app.deep_history_exhausted.insert(msft.clone());
        rig.app.deep_history_exhausted.remove(&aapl);
        assert_eq!(
            rig.app.older_ask().map(|(key, ..)| key),
            Some(aapl),
            "after the other's end"
        );
    }

    /// A chart left alone reads nothing past what it holds; a pan asks for
    /// older history once its left edge comes within a viewport of the oldest
    /// bar, not before, and a zoom there asks nothing.
    #[test]
    fn only_a_pan_within_a_viewport_of_the_oldest_bar_asks_for_older_history() {
        const T: i64 = 1_600_000_000;
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(7)));
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(pane);
        let mut rig = app_fixture::app(desks);
        let key = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        let at = |i: i64| T + i * 300;
        let bars = (0..3_000)
            .map(|i| taji_types::OHLCV {
                time: at(i),
                open: px::from_f64(100.0).unwrap(),
                high: px::from_f64(101.0).unwrap(),
                low: px::from_f64(99.0).unwrap(),
                close: px::from_f64(100.5).unwrap(),
                volume: px::from_f64(1.0).unwrap(),
                ..taji_types::OHLCV::default()
            })
            .collect();
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars,
                source: data::BarSource::Store,
                request_id: 7,
                key,
            })
            .expect("the feed");
        rig.app.turn();
        assert!(!rig.app.scrolling(), "a chart left alone asks nothing");
        let moved = |rig: &mut app_fixture::Rig, from: i64, pan: bool| {
            rig.app.deep_history_in_flight = None;
            let desk = rig.app.desks.active_id().expect("a desk");
            let range = taji_chart_objects::SetVisibleRangeCmd {
                pane_id: pane,
                from: at(from),
                to: at(from + 100),
                pan,
            };
            assert!(matches!(
                rig.app
                    .wire_chart(desk, taji_plugin::Scope::Agent, range.into()),
                Ok(crate::wire::Charted::Applied(..))
            ));
            rig.app.turn();
            rig.app.scrolling()
        };
        assert!(
            !moved(&mut rig, 400, true),
            "more than a viewport held behind it"
        );
        assert!(
            !moved(&mut rig, 100, false),
            "a zoom within a viewport of the oldest"
        );
        assert!(
            moved(&mut rig, 100, true),
            "a pan within a viewport of the oldest"
        );
    }

    /// A 5-minute pane bound to relative volume, a 12-session floor, its
    /// subscription seated as 7: the rig, the pane, its Desk and its series.
    fn floored() -> (app_fixture::Rig, PaneId, DeskId, data::SubscriptionKey) {
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(7)));
        let mut rig = app_fixture::app(desks);
        let desk = rig.app.desks.active_id().expect("a desk");
        let bind =
            taji_chart_objects::AgentCommand::AddIndicator(taji_chart_objects::AddIndicatorCmd {
                pane_id: pane,
                definition: "relative_volume".into(),
                params: serde_json::json!({}),
            });
        assert!(matches!(
            rig.app.wire_chart(desk, taji_plugin::Scope::Agent, bind),
            Ok(crate::wire::Charted::Applied(..))
        ));
        let key = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        (rig, pane, desk, key)
    }

    /// `days` days of 5-minute bars ending `ago` days before a shifted-day
    /// boundary ([`crate::history_floor::distinct_et_sessions`]): `days`
    /// sessions.
    fn days_of_bars(ago: i64, days: i64) -> Vec<taji_types::OHLCV> {
        const DAY: i64 = 86_400;
        let from = 20_000 * DAY + 5 * 3_600 - (ago + days) * DAY;
        (0..days * DAY / 300)
            .map(|i| taji_types::OHLCV {
                time: from + i * 300,
                open: px::from_f64(100.0).unwrap(),
                high: px::from_f64(101.0).unwrap(),
                low: px::from_f64(99.0).unwrap(),
                close: px::from_f64(100.5).unwrap(),
                volume: px::from_f64(1.0).unwrap(),
                ..taji_types::OHLCV::default()
            })
            .collect()
    }

    fn loading(rig: &app_fixture::Rig, desk: DeskId) -> serde_json::Value {
        let tree = rig.app.tree().expect("a tree");
        tree.read(&format!("desk/{desk}/chart/view"))
            .expect("the view")["loading"]
            .clone()
    }

    /// The end of the floor's ask: `bars` older, the history `exhausted` or
    /// `refused`.
    fn floor_answered(
        rig: &mut app_fixture::Rig,
        key: &data::SubscriptionKey,
        bars: Vec<taji_types::OHLCV>,
        exhausted: bool,
        refused: Option<String>,
    ) {
        rig.feed
            .send(DataMessage::DeepHistory {
                bars,
                exhausted,
                refused,
                scroll: true,
                more: false,
                source: data::BarSource::Store,
                request_id: 7,
                key: key.clone(),
            })
            .expect("the feed");
        rig.app.turn();
    }

    /// A first load short of the floor reads loading from the moment it lands,
    /// before the turn sends the floor's ask, and until the ask's bars meet it.
    #[test]
    fn a_first_load_short_of_the_floor_is_loading_until_the_floor_is_met() {
        let (mut rig, _, desk, key) = floored();
        assert_eq!(loading(&rig, desk), true, "before its first load");
        rig.app.apply_message(DataMessage::AtomicLoad {
            bars: days_of_bars(2, 10),
            source: data::BarSource::Store,
            request_id: 7,
            key: key.clone(),
        });
        assert_eq!(
            loading(&rig, desk),
            true,
            "ten sessions of twelve, not yet asked"
        );
        rig.app.turn();
        assert_eq!(rig.app.deep_history_in_flight, Some(7), "the floor asks");
        assert_eq!(loading(&rig, desk), true, "the floor's ask in flight");
        floor_answered(&mut rig, &key, days_of_bars(0, 2), false, None);
        assert_eq!(
            rig.app.deep_history_in_flight, None,
            "met, nothing more asked"
        );
        assert_eq!(loading(&rig, desk), false, "twelve sessions of twelve");
    }

    /// A floor its history cannot meet stops loading once that history ends
    /// or is refused.
    #[test]
    fn a_floor_short_of_an_ended_or_refused_history_is_not_loading() {
        for (exhausted, refused) in [(true, None), (false, Some("rate limited".to_string()))] {
            let (mut rig, _, desk, key) = floored();
            rig.feed
                .send(DataMessage::AtomicLoad {
                    bars: days_of_bars(2, 10),
                    source: data::BarSource::Store,
                    request_id: 7,
                    key: key.clone(),
                })
                .expect("the feed");
            rig.app.turn();
            assert_eq!(loading(&rig, desk), true);
            floor_answered(&mut rig, &key, Vec::new(), exhausted, refused.clone());
            assert_eq!(rig.app.deep_history_in_flight, None, "{refused:?}");
            assert_eq!(loading(&rig, desk), false, "{refused:?}");
        }
    }

    /// A refused first load ends loading and the view says why, until the
    /// pane loads afresh.
    #[test]
    fn a_refused_first_load_is_not_loading_and_says_why() {
        let (mut rig, pane, desk, key) = floored();
        let view = |rig: &app_fixture::Rig| {
            let tree = rig.app.tree().expect("a tree");
            let view = tree
                .read(&format!("desk/{desk}/chart/view"))
                .expect("the view");
            (view["loading"].clone(), view["error"].clone())
        };
        let error = taji_brokerage::ReadError::NotServed {
            product: taji_brokerage::DataProduct::Bars,
            class: Some(taji_brokerage::InstrumentClass::Equity),
            skipped: Vec::new(),
            tried: Vec::new(),
            reason: "no linked provider serves equity".into(),
        };
        rig.feed
            .send(DataMessage::Error {
                error,
                request_id: 7,
                key,
            })
            .expect("the feed");
        rig.app.turn();
        assert_eq!(
            view(&rig),
            (false.into(), "no linked provider serves equity".into())
        );
        rig.app.reload_pane(desk, pane);
        assert_eq!(view(&rig), (true.into(), serde_json::Value::Null));
    }

    /// A frozen window holds no subscription, so a load of its own that fails
    /// ends loading and the view says why, until the pane takes a window afresh.
    #[test]
    fn a_failed_frozen_load_is_not_loading_and_says_why() {
        let (mut rig, pane, desk, _) = floored();
        let window = taji_types::HistoricalWindow {
            start_utc: 1_744_205_400,
            end_utc: 1_744_228_800,
        };
        let binding = taji_chart::ChartBinding::frozen(
            crate::it("equity:AAPL"),
            Timeframe::FiveMinute,
            window,
            None,
        );
        {
            let grid = (rig.app.desks.active_mut())
                .and_then(|desk| desk.layout.as_grid_mut())
                .expect("a grid");
            let chart = grid.chart_pane_mut(pane).expect("the pane");
            chart.set_binding(binding.clone());
            chart.clear_pipeline_subscription();
        }
        let view = |rig: &app_fixture::Rig| {
            let tree = rig.app.tree().expect("a tree");
            let view = tree
                .read(&format!("desk/{desk}/chart/view"))
                .expect("the view");
            (view["loading"].clone(), view["error"].clone())
        };
        assert_eq!(view(&rig), (true.into(), serde_json::Value::Null), "asked");
        rig.app
            .handle_frozen_window_loaded(data::FrozenWindowLoadedPayload {
                desk_id: desk,
                pane_id: pane,
                binding,
                bars: Vec::new(),
                error: Some("no AAPL 5m series is held".into()),
            });
        assert_eq!(
            view(&rig),
            (false.into(), "no AAPL 5m series is held".into())
        );
        rig.app.apply_frozen_window(
            pane,
            crate::it("equity:AAPL"),
            Timeframe::FiveMinute,
            window,
            None,
        );
        assert_eq!(view(&rig), (true.into(), serde_json::Value::Null), "again");
    }

    /// A pane no one has touched loads at the width the window measured it:
    /// a 900 px plot at 6 px a bar paints 150 bars and [`data::Paint::shown`]'s
    /// warm-up past them, its reach and scroll-back three such viewports.
    #[test]
    fn a_pane_measured_and_never_touched_loads_at_its_width() {
        let (desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let desk = rig.app.desks.active_id().expect("a desk");
        assert_eq!(
            rig.app.pane_paint(None, pane).visible,
            0,
            "no window has said"
        );
        rig.app
            .wire_verb(crate::wire::AppVerb::SetWidth {
                desk,
                pane: Some(pane),
                width: 900.0,
                spacing: 6.0,
            })
            .expect("set_width");
        assert_eq!(rig.app.pane_paint(None, pane).visible, 150);
        assert_eq!(rig.app.pane_paint(Some(desk), pane).visible, 150);
    }

    /// A future's pane takes `regular` and refuses `24h`, keeping its pick.
    #[test]
    fn a_futures_pane_refuses_24h_and_keeps_regular() {
        use taji_brokerage::EquitySession::{H24, Regular};
        let (desks, pane) = crate::tree::tests::stack_with_pane("future:ESZ26");
        let mut rig = app_fixture::app(desks);
        let desk = rig.app.desks.active_id().expect("a desk");
        let pick = |session| crate::wire::AppVerb::SetView {
            desk,
            pane: Some(pane),
            scale: None,
            style: None,
            box_size: None,
            compare: None,
            profile: None,
            legs: None,
            panes: None,
            invert: None,
            ratio: None,
            axis: None,
            settings: None,
            link: None,
            adjust_dividends: None,
            session: Some(session),
        };
        rig.app.wire_verb(pick(Regular)).expect("regular");
        assert!(rig.app.wire_verb(pick(H24)).is_err(), "24h refused");
        let view = &rig.app.desks.active().expect("the desk").pane_views[&pane];
        assert_eq!(view.session, Some(Regular));
    }

    fn pick_verb(
        desk: DeskId,
        pane: PaneId,
        session: taji_brokerage::EquitySession,
    ) -> crate::wire::AppVerb {
        crate::wire::AppVerb::SetView {
            desk,
            pane: Some(pane),
            scale: None,
            style: None,
            box_size: None,
            compare: None,
            profile: None,
            legs: None,
            panes: None,
            invert: None,
            ratio: None,
            axis: None,
            settings: None,
            link: None,
            adjust_dividends: None,
            session: Some(session),
        }
    }

    /// Two AAPL 5m charts loaded on the class's default, over this test's own
    /// settings.
    fn two_charts() -> (app_fixture::Rig, DeskId, PaneId, PaneId) {
        let (mut desks, one) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let two = desks.mint_pane_id();
        let line = desks.mint_pane_id();
        let grid = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(two, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:AAPL"), Timeframe::FiveMinute),
            ))
        });
        let split =
            taji_pane_layout::tree::preset(taji_pane_layout::Preset::TwoCol, &[one, two], || line);
        grid.set_workspace_layout(split).expect("two columns");
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(one);
        let desk = desks.active_id().expect("a desk");
        let mut rig = app_fixture::app(desks);
        rig.app.resubscribe(None);
        (rig, desk, one, two)
    }

    fn seat_of(rig: &app_fixture::Rig, pane: PaneId) -> Option<u64> {
        (rig.app.desks.active())
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|grid| grid.chart_pane(pane))
            .and_then(|pane| pane.pipeline_request_id())
    }

    /// A chart opens on its class's default and holds it; picking another
    /// session loads that chart again and keeps the pick for the next chart.
    #[test]
    fn a_pick_loads_its_chart_again_and_is_the_next_charts_session() {
        use taji_brokerage::{
            EquitySession::{H24, Regular},
            InstrumentClass,
        };
        let (mut rig, desk, one, _) = two_charts();
        let settings = rig.app.settings.expect("this test's settings");
        let view = |rig: &app_fixture::Rig, pane| {
            rig.app.desks.active().unwrap().pane_views[&pane].session
        };
        assert_eq!(view(&rig, one), Some(Regular), "stamped on its first load");
        let before = seat_of(&rig, one);
        rig.app.wire_verb(pick_verb(desk, one, H24)).expect("24h");
        assert_eq!(view(&rig, one), Some(H24));
        assert_ne!(seat_of(&rig, one), before, "the pick loads the chart again");
        assert_eq!(settings.chosen_session(InstrumentClass::Equity), Some(H24));
    }

    /// One chart's pick moves no other chart: its view, its key and its
    /// subscription stay; a chart made after it opens on the pick.
    #[test]
    fn a_pick_on_one_chart_leaves_the_others_and_a_new_chart_opens_on_it() {
        use taji_brokerage::EquitySession::{H24, Regular};
        let (mut rig, desk, one, two) = two_charts();
        let five = Timeframe::FiveMinute;
        let aapl = crate::it("equity:AAPL");
        let (kept, seated) = (seat_of(&rig, two), seat_of(&rig, one));
        rig.app.wire_verb(pick_verb(desk, one, H24)).expect("24h");
        let desks = &rig.app.desks;
        assert_eq!(
            desks.active().unwrap().pane_views[&two].session,
            Some(Regular)
        );
        assert_eq!(pane_key_in(desks, None, two, &aapl, five).session, Regular);
        assert_eq!(pane_key_in(desks, None, one, &aapl, five).session, H24);
        assert_eq!(
            seat_of(&rig, two),
            kept,
            "the other chart is not loaded again"
        );
        assert_ne!(seat_of(&rig, one), seated);

        let third = rig.app.desks.mint_pane_id();
        rig.app
            .desks
            .active_mut()
            .and_then(|row| row.layout.as_grid_mut())
            .expect("a grid")
            .insert_pane_with(third, |id| {
                Box::new(taji_chart::ChartPane::new(
                    id,
                    ChartEngine::new(800.0, 600.0),
                    taji_chart::ChartBinding::new(aapl.clone(), five),
                ))
            });
        rig.app.stamp_session(desk, third);
        let desks = &rig.app.desks;
        assert_eq!(
            desks.active().unwrap().pane_views[&third].session,
            Some(H24)
        );
        assert_eq!(pane_key_in(desks, None, third, &aapl, five).session, H24);
        assert_eq!(pane_key_in(desks, None, two, &aapl, five).session, Regular);
    }

    /// An alert with no session pick reads the primary chart's session only
    /// when that chart is on the alert's symbol: another symbol's chart is not
    /// its chart.
    #[test]
    fn an_alert_reads_the_primary_charts_session_only_on_its_symbol() {
        use taji_brokerage::EquitySession::{Extended, Regular};
        use taji_pane_layout::desk::{BarSession, Condition, Trigger, When};
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("future:ESZ26");
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(pane);
        let desk = desks.active_id().expect("a desk");
        let mut rig = app_fixture::app(desks);
        rig.app
            .desks
            .get_mut(desk)
            .expect("the desk")
            .pane_views
            .entry(pane)
            .or_default()
            .session = Some(Extended);
        let on = |symbol: &str| Trigger::Level {
            symbol: crate::it(symbol),
            condition: Condition::Price {
                when: When::Above,
                price: 1.0,
                upper: None,
            },
            interval: None,
            and: Vec::new(),
            session: BarSession::Regular,
        };
        assert_eq!(
            rig.app.chart_session(desk, &on("equity:AAPL")),
            BarSession::Regular,
            "a stock's alert is not the future chart's"
        );
        assert_eq!(
            rig.app.chart_session(desk, &on("future:ESZ26")),
            BarSession::Extended
        );
        rig.app
            .desks
            .get_mut(desk)
            .expect("the desk")
            .pane_views
            .entry(pane)
            .or_default()
            .session = Some(Regular);
        assert_eq!(
            rig.app.chart_session(desk, &on("future:ESZ26")),
            BarSession::Regular
        );
    }

    /// A chart made on a key another chart already holds joins that load: the
    /// holder keeps its subscription (a reload would drop its scroll-back and
    /// end its scroll in flight), however the chart is made.
    #[test]
    fn a_new_chart_on_a_held_key_reloads_no_chart() {
        use crate::agent_dispatch::{PanePlan, SlotSpec};
        use taji_brokerage::EquitySession::H24;
        let (mut rig, desk, one, two) = two_charts();
        rig.app.wire_verb(pick_verb(desk, one, H24)).expect("24h");
        let held = (seat_of(&rig, one), seat_of(&rig, two));
        let aapl = crate::it("equity:AAPL");
        let five = Timeframe::FiveMinute;
        let fresh_loads = |rig: &mut app_fixture::Rig| {
            let mut fresh = 0;
            while let Ok(command) = rig.commands.try_recv() {
                if matches!(command, data::DataCommand::Subscribe { fresh: true, .. }) {
                    fresh += 1;
                }
            }
            fresh
        };
        fresh_loads(&mut rig);

        let added = rig
            .app
            .dispatch_agent_pane(
                desk,
                Some(taji_types::TurnId::new()),
                None,
                PanePlan::AddPane {
                    anchor_pane_id: Some(one),
                    position: taji_chart_objects::AgentPanePosition::Right,
                    kind: taji_pane_layout::PaneKindRecord::Chart,
                    symbol: Some(aapl.clone()),
                    timeframe: Some(five),
                    window: None,
                    window_label: None,
                    props: serde_json::Value::Null,
                },
            )
            .expect("an added pane");
        assert_eq!(fresh_loads(&mut rig), 0, "an added chart loads none afresh");
        assert_eq!(
            (seat_of(&rig, one), seat_of(&rig, two)),
            held,
            "an added chart reloads none"
        );

        let slot = |slot| SlotSpec {
            slot,
            symbol: None,
            timeframe: None,
            window: None,
            window_label: None,
            kind: None,
        };
        let grown = rig
            .app
            .dispatch_agent_pane(
                desk,
                Some(taji_types::TurnId::new()),
                None,
                PanePlan::SetLayout {
                    preset: taji_chart_objects::AgentLayoutPreset::QuadGrid,
                    slots: (0..4).map(slot).collect(),
                    active_slot: None,
                },
            )
            .expect("a preset");
        assert_eq!(grown.len(), 4);
        assert_eq!(fresh_loads(&mut rig), 0, "a preset loads none afresh");
        assert_eq!(
            (seat_of(&rig, one), seat_of(&rig, two)),
            held,
            "a preset of new charts reloads none"
        );
        let desks = &rig.app.desks;
        for id in grown
            .iter()
            .chain(&added)
            .filter(|id| ![one, two].contains(id))
        {
            let session = desks.active().unwrap().pane_views[id].session;
            assert_eq!(session, Some(H24), "a new chart opens on the last pick");
            let key = pane_key_in(desks, None, *id, &aapl, five);
            assert_eq!(key.session, H24, "pane {id}");
        }
    }

    /// `n` five-minute bars of `key` from `T` loaded on the pane holding
    /// `request_id`, its view panned to within a viewport of the oldest.
    fn loaded_and_panned(
        rig: &mut app_fixture::Rig,
        pane: PaneId,
        request_id: u64,
        key: &data::SubscriptionKey,
    ) {
        const T: i64 = 1_600_000_000;
        let bars = (0..3_000)
            .map(|i| taji_types::OHLCV {
                time: T + i * 300,
                open: px::from_f64(100.0).unwrap(),
                high: px::from_f64(101.0).unwrap(),
                low: px::from_f64(99.0).unwrap(),
                close: px::from_f64(100.5).unwrap(),
                volume: px::from_f64(1.0).unwrap(),
                ..taji_types::OHLCV::default()
            })
            .collect();
        rig.feed
            .send(DataMessage::AtomicLoad {
                bars,
                source: data::BarSource::Store,
                request_id,
                key: key.clone(),
            })
            .expect("the feed");
        rig.app.turn();
        chart_engine_mut(
            rig.app
                .desks
                .active_mut()
                .and_then(|desk| desk.layout.as_grid_mut()),
            Some(pane),
            taji_chart::DirtyReasons::VIEWPORT,
        )
        .expect("the engine")
        .set_visible_time_window(T + 100 * 300, T + 200 * 300)
        .expect("in the extent");
        rig.app.panned.insert(pane);
        rig.app.turn();
    }

    /// A scroll ask out when its pane loads afresh (a relink, a vault opened,
    /// data switched off and on): the old load's answer goes nowhere, and the
    /// new load's next pan near the edge asks again.
    #[test]
    fn a_pane_loaded_afresh_mid_scroll_asks_again_on_its_next_pan() {
        let (mut desks, pane) = crate::tree::tests::stack_with_pane("equity:AAPL");
        desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .and_then(|grid| grid.chart_pane_mut(pane))
            .expect("the pane")
            .set_pipeline_subscription(Box::new(Seated(7)));
        let mut rig = app_fixture::app(desks);
        let key = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        loaded_and_panned(&mut rig, pane, 7, &key);
        assert_eq!(rig.app.deep_history_in_flight, Some(7));
        rig.app.resubscribe(None);
        let seat = rig
            .app
            .desks
            .active()
            .and_then(|desk| desk.layout.as_grid())
            .and_then(|grid| grid.chart_pane(pane))
            .and_then(|pane| pane.pipeline_request_id())
            .expect("a new load");
        assert!(!rig.app.scrolling(), "the old load's ask is gone with it");
        loaded_and_panned(&mut rig, pane, seat, &key);
        assert_eq!(rig.app.deep_history_in_flight, Some(seat));
    }

    /// A pane closed with its scroll ask out leaves none behind: another
    /// pane's pan near its edge asks.
    #[test]
    fn a_pane_closed_mid_scroll_leaves_no_ask_behind() {
        let (mut desks, primary) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let other = desks.mint_pane_id();
        let line = desks.mint_pane_id();
        let grid = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(other, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        let two = taji_pane_layout::tree::preset(
            taji_pane_layout::Preset::TwoCol,
            &[primary, other],
            || line,
        );
        grid.set_workspace_layout(two).expect("two columns");
        for (pane, seat) in [(primary, 7), (other, 8)] {
            grid.chart_pane_mut(pane)
                .expect("the pane")
                .set_pipeline_subscription(Box::new(Seated(seat)));
        }
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(primary);
        let mut rig = app_fixture::app(desks);
        let msft = data::SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::FiveMinute);
        loaded_and_panned(&mut rig, other, 8, &msft);
        assert_eq!(rig.app.deep_history_in_flight, Some(8));
        assert!(rig.app.close_pane_by_id(other));
        assert!(!rig.app.scrolling(), "no ask left behind");
        let aapl = data::SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        loaded_and_panned(&mut rig, primary, 7, &aapl);
        assert_eq!(rig.app.deep_history_in_flight, Some(7));
    }

    /// A closed pane leaves nothing in `panned`.
    #[test]
    fn a_closed_pane_leaves_nothing_in_panned() {
        let (mut desks, primary) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let other = desks.mint_pane_id();
        let line = desks.mint_pane_id();
        let grid = desks
            .active_mut()
            .and_then(|desk| desk.layout.as_grid_mut())
            .expect("a grid");
        grid.insert_pane_with(other, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:MSFT"), Timeframe::FiveMinute),
            ))
        });
        let two = taji_pane_layout::tree::preset(
            taji_pane_layout::Preset::TwoCol,
            &[primary, other],
            || line,
        );
        grid.set_workspace_layout(two).expect("two columns");
        desks
            .active_mut()
            .expect("a desk")
            .set_primary_chart_pane_id(primary);
        let mut rig = app_fixture::app(desks);
        rig.app.panned.insert(other);
        assert!(rig.app.close_pane_by_id(other));
        assert!(!rig.app.panned.contains(&other));
    }
}

#[cfg(test)]
mod vault_derive_tests {
    use super::*;
    use serde_json::{Value, json};

    const PASSWORD: &str = "m13-derive-9f3a";

    fn ask(method: &str, path: &str, body: &str) -> crate::wire::Request {
        crate::wire::Request {
            method: method.into(),
            path: path.into(),
            body: body.as_bytes().to_vec(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        }
    }

    /// A vault sealed under [`PASSWORD`] in its own state dir, locked, that
    /// this thread's vault verbs read; the rig's loop runs on this thread.
    struct Sealed {
        dir: tempfile::TempDir,
        _session: std::sync::MutexGuard<'static, ()>,
    }

    impl Sealed {
        fn new() -> Self {
            let session = vault::SESSION_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            vault::lock_session();
            let dir = tempfile::tempdir().expect("a state dir");
            vault::seal_at(dir.path(), None, Some(PASSWORD), None).expect("sealed");
            vault::lock_session();
            vault::set_test_dir(Some(dir.path()));
            Self {
                dir,
                _session: session,
            }
        }

        /// Unsealed: a fresh state dir with nothing in it but the sim row.
        fn fresh() -> Self {
            let session = vault::SESSION_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            vault::lock_session();
            let dir = tempfile::tempdir().expect("a state dir");
            taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
            vault::set_test_dir(Some(dir.path()));
            Self {
                dir,
                _session: session,
            }
        }
    }

    impl Drop for Sealed {
        fn drop(&mut self) {
            vault::lock_session();
            vault::set_test_dir(None);
        }
    }

    fn rig() -> app_fixture::Rig {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        app_fixture::app(desks)
    }

    /// Posts each of `asks` in order, none waiting on the one before, and
    /// settles every answer on its own thread: `(status, body, settled at)`.
    fn post_all(
        wake: &data::Wake,
        asks: Vec<crate::wire::Request>,
    ) -> std::thread::JoinHandle<Vec<(u16, Value, Instant)>> {
        let wake = wake.clone();
        std::thread::spawn(move || {
            let answers: Vec<_> = asks
                .into_iter()
                .map(|request| {
                    let (reply, answer) = mpsc::sync_channel(1);
                    wake.send_event(UserEvent::Wire { request, reply })
                        .expect("the loop");
                    std::thread::spawn(move || {
                        let reply = answer
                            .recv_timeout(Duration::from_secs(120))
                            .expect("answered")
                            .settled();
                        let at = Instant::now();
                        let body = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
                        (reply.status, body, at)
                    })
                })
                .collect();
            answers
                .into_iter()
                .map(|settling| settling.join().expect("settled"))
                .collect()
        })
    }

    /// The loop's passes until `asker` is done; what it saw.
    pub(super) fn drive<T>(rig: &mut app_fixture::Rig, asker: std::thread::JoinHandle<T>) -> T {
        taji_types::testing::until("the asker done", || {
            asker.is_finished() || rig.app.pass(&rig.events).is_some()
        });
        assert!(asker.is_finished(), "a pass ended the app");
        asker.join().expect("the asker")
    }

    /// A read
    /// posted while an unlock derives is answered before the unlock's 200.
    #[test]
    fn a_read_posted_while_an_unlock_derives_is_answered_first() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let asker = post_all(
            &rig.app.wake,
            vec![
                ask(
                    "POST",
                    "/verb/link/vault/unlock",
                    &json!({ "password": PASSWORD }).to_string(),
                ),
                ask("GET", "/read/ui", ""),
            ],
        );
        let answers = drive(&mut rig, asker);
        let (unlocked, read) = (&answers[0], &answers[1]);
        assert_eq!(
            (unlocked.0, &unlocked.1),
            (200, &json!({ "state": "unlocked" }))
        );
        assert_eq!(read.0, 200);
        assert!(read.2 < unlocked.2, "the read waited behind the derive");
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Unlocked);
    }

    struct DataKeySource(&'static taji_plugin::vendor::Facts, bool);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for DataKeySource {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.0
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        fn hosts(&self) -> Vec<String> {
            vec!["127.0.0.1".to_string()]
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("test".into()))
        }

        async fn check(
            &self,
            _: &taji_brokerage::egress::Login,
        ) -> Option<(
            taji_plugin::vendor::KeyVerdict,
            Option<taji_plugin::vendor::Plan>,
        )> {
            let verdict = if self.1 {
                taji_plugin::vendor::KeyVerdict::Accepted
            } else {
                taji_plugin::vendor::KeyVerdict::Refused("the vendor refused this key".to_string())
            };
            Some((verdict, None))
        }
    }

    struct DataKeyPlugin {
        manifest: &'static str,
        facts: &'static taji_plugin::vendor::Facts,
        accept: bool,
    }

    impl taji_plugin::Plugin for DataKeyPlugin {
        fn manifest(&self) -> taji_plugin::Manifest {
            taji_plugin::Manifest::parse(self.manifest)
        }

        fn build(&self, b: &mut taji_plugin::Build) {
            let facts = self.facts;
            let accept = self.accept;
            b.source(move || DataKeySource(facts, accept));
        }
    }

    #[test]
    fn a_refused_data_key_writes_last_with_reason() {
        static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "test-datakey-refused",
            seat: taji_plugin::vendor::Seat::Key { anew: false },
            ..taji_plugin::vendor::Facts::NONE
        };
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        let mut registry = crate::plugin::Registry::default();
        registry.add(
            std::sync::Arc::new(DataKeyPlugin {
                manifest: "id = \"test-datakey-refused\"\nname = \"Refused\"\nversion = \"0.1.0\"\n[[sources]]\nid = \"test-datakey-refused\"\n",
                facts: &FACTS,
                accept: false,
            }),
            &rig.app.wake,
            None,
        );
        rig.app.plugins = std::sync::Arc::new(registry);
        let body = json!({ "provider": "test-datakey-refused", "key": "bad" });
        let reply = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/data/link", &body.to_string()))
            .settled();
        assert_eq!(reply.status, 409);
        let last = rig.app.linking.node().1;
        assert_eq!(
            (
                &last["verb"],
                &last["record"],
                &last["ok"],
                &last["err"],
                &last["reason"],
                &last["accounts"],
            ),
            (
                &json!("data/link"),
                &json!("test-datakey-refused"),
                &json!(false),
                &json!("rejected"),
                &json!("the vendor refused this key"),
                &json!([]),
            )
        );
    }

    #[test]
    fn an_accepted_data_key_writes_last_with_err_null() {
        static FACTS: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
            id: "test-datakey-accepted",
            seat: taji_plugin::vendor::Seat::Key { anew: false },
            ..taji_plugin::vendor::Facts::NONE
        };
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        let mut registry = crate::plugin::Registry::default();
        registry.add(
            std::sync::Arc::new(DataKeyPlugin {
                manifest: "id = \"test-datakey-accepted\"\nname = \"Accepted\"\nversion = \"0.1.0\"\n[[sources]]\nid = \"test-datakey-accepted\"\n",
                facts: &FACTS,
                accept: true,
            }),
            &rig.app.wake,
            None,
        );
        rig.app.plugins = std::sync::Arc::new(registry);
        let body = json!({ "provider": "test-datakey-accepted", "key": "good" });
        let reply = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/data/link", &body.to_string()))
            .settled();
        assert_eq!(reply.status, 200);
        let last = rig.app.linking.node().1;
        assert_eq!(
            (
                &last["verb"],
                &last["record"],
                &last["ok"],
                &last["err"],
                &last["reason"],
                &last["accounts"],
            ),
            (
                &json!("data/link"),
                &json!("test-datakey-accepted"),
                &json!(true),
                &Value::Null,
                &Value::Null,
                &json!([]),
            )
        );
    }

    /// The wrong password is still the unlock's word, after its derive.
    #[test]
    fn a_wrong_password_is_answered_after_its_derive() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let asker = post_all(
            &rig.app.wake,
            vec![ask(
                "POST",
                "/verb/link/vault/unlock",
                r#"{"password":"not-it"}"#,
            )],
        );
        let answers = drive(&mut rig, asker);
        assert_eq!(answers[0].0, 409);
        assert_eq!(answers[0].1["error"], json!(Code::WrongPassword));
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Locked);
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// A vault whose file is gone or damaged refuses every way in with what to
    /// do and makes no vault: the file put back opens under its own password.
    #[test]
    fn a_lost_vault_file_is_refused_with_what_to_do() {
        let sealed = Sealed::new();
        let file = sealed.dir.path().join("secrets/vault.taji");
        let whole = std::fs::read(&file).expect("the vault file");
        let mut rig = rig();
        let mut post = |path: &str, body: Value| {
            let asker = post_all(&rig.app.wake, vec![ask("POST", path, &body.to_string())]);
            let (status, body, _) = drive(&mut rig, asker).remove(0);
            (status, body)
        };
        for (bytes, how) in [
            (None, "missing"),
            (Some(&b"torn"[..]), "damaged"),
            (Some(&whole[..whole.len() / 2]), "damaged"),
        ] {
            match bytes {
                Some(bytes) => std::fs::write(&file, bytes).unwrap(),
                None => std::fs::remove_file(&file).unwrap(),
            }
            for (path, body) in [
                ("/verb/link/vault/unlock", json!({ "password": "any" })),
                ("/verb/link/vault/unlock_device", json!({})),
            ] {
                let refused = json!({
                    "error": "vault",
                    "reason": format!("the vault file secrets/vault.taji is {how}: restore it \
                        from a backup, or use Forget everything and link again"),
                });
                assert_eq!(post(path, body), (409, refused), "{path} {how}");
                assert_eq!(std::fs::read(&file).ok().as_deref(), bytes, "{path} {how}");
                assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Locked);
            }
        }
        std::fs::write(&file, &whole).unwrap();
        assert_eq!(
            post("/verb/link/vault/unlock", json!({ "password": PASSWORD })),
            (200, json!({ "state": "unlocked" }))
        );
    }

    /// A derive that panics answers its caller `vault` and frees the slot:
    /// the next unlock derives and opens.
    #[test]
    fn a_derive_that_panics_answers_vault_and_frees_the_slot() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let reply = rig.app.vault_derive_by(
            LinkVerb::Unlock {
                password: PASSWORD.into(),
            },
            |_, _| panic!("the derive unwinds"),
        );
        let asker = std::thread::spawn(move || {
            let reply = reply.settled();
            let body: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
            (reply.status, body)
        });
        taji_types::testing::until("the caller answered", || {
            asker.is_finished() || rig.app.pass(&rig.events).is_some()
        });
        assert!(asker.is_finished(), "a pass ended the app");
        let (status, body) = asker.join().expect("the asker");
        assert_eq!((status, &body["error"]), (409, &json!("vault")), "{body}");
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
        let asker = post_all(
            &rig.app.wake,
            vec![ask(
                "POST",
                "/verb/link/vault/unlock",
                &json!({ "password": PASSWORD }).to_string(),
            )],
        );
        let answers = drive(&mut rig, asker);
        assert_eq!(
            (answers[0].0, &answers[0].1),
            (200, &json!({ "state": "unlocked" }))
        );
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Unlocked);
    }

    /// One derive at a time: a second credential verb while one derives is
    /// 409 `vault_busy` naming it, answered before the derive's own 200.
    #[test]
    fn a_second_vault_verb_during_a_derive_is_refused_vault_busy() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let unlock = json!({ "password": PASSWORD }).to_string();
        let asker = post_all(
            &rig.app.wake,
            vec![
                ask("POST", "/verb/link/vault/unlock", &unlock),
                ask("POST", "/verb/link/vault/unlock", &unlock),
                ask("POST", "/verb/link/vault/forget", ""),
            ],
        );
        let answers = drive(&mut rig, asker);
        assert_eq!(answers[0].0, 200, "{}", answers[0].1);
        for refused in &answers[1..] {
            assert_eq!(refused.0, 409);
            assert_eq!(
                refused.1,
                json!({ "error": "vault_busy", "reason": "a vault verb is deriving its key",
                    "verb": "vault/unlock" })
            );
            assert!(refused.2 < answers[0].2, "refused at once, not behind it");
        }
        assert!(
            sealed.dir.path().join("secrets/vault.taji").exists(),
            "forget never ran"
        );
    }

    /// A lock during an unlock's derive wins: answered at once, and the
    /// unlock lands nothing, its caller 409 `locked`.
    #[test]
    fn a_lock_during_an_unlock_wins() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let asker = post_all(
            &rig.app.wake,
            vec![
                ask(
                    "POST",
                    "/verb/link/vault/unlock",
                    &json!({ "password": PASSWORD }).to_string(),
                ),
                ask("POST", "/verb/link/vault/lock", ""),
            ],
        );
        let answers = drive(&mut rig, asker);
        let (unlocked, locked) = (&answers[0], &answers[1]);
        assert_eq!((locked.0, &locked.1), (200, &json!({ "state": "locked" })));
        assert!(locked.2 < unlocked.2);
        assert_eq!((unlocked.0, &unlocked.1["error"]), (409, &json!("locked")));
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Locked);
        assert!(vault::session().is_none());
    }

    /// The open session is not proof: a rekey or an enrol without the backup
    /// password, or with a wrong one, answers an unlock's wrong-password word
    /// and writes nothing; with it, the rekey lands.
    #[test]
    fn a_rekey_or_an_enrol_needs_the_backup_password() {
        const NEW: &str = "m13-rekeyed-41c7";
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        // One at a time: a second derive in flight is `vault_busy`.
        let mut post = |path: &str, body: Value| {
            let asker = post_all(&rig.app.wake, vec![ask("POST", path, &body.to_string())]);
            let (status, body, _) = drive(&mut rig, asker).remove(0);
            (status, body)
        };
        let wrong = (409, json!(Code::WrongPassword));
        for (path, body) in [
            ("/verb/link/vault/rekey", json!({ "password": NEW })),
            (
                "/verb/link/vault/rekey",
                json!({ "current": NEW, "password": NEW }),
            ),
            ("/verb/link/vault/enroll_device", json!({})),
            ("/verb/link/vault/enroll_device", json!({ "password": NEW })),
        ] {
            let (status, answered) = post(path, body);
            assert_eq!(
                (status, answered["error"].clone()),
                wrong,
                "{path}: {answered}"
            );
        }
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Unlocked);

        let rekeyed = post(
            "/verb/link/vault/rekey",
            json!({ "current": PASSWORD, "password": NEW }),
        );
        assert_eq!(rekeyed, (200, json!({ "state": "unlocked" })));
        vault::lock_session();
        vault::unlock_at(sealed.dir.path(), NEW).expect("the new password opens it");
    }

    /// `prove` answers whether the backup password opens the vault, writing
    /// nothing and leaving the lock clock; locked or unsealed answers that,
    /// whatever the password.
    #[test]
    fn a_proof_answers_the_password_and_writes_nothing() {
        let refused = |word: &str| (409, json!(word));
        {
            let _fresh = Sealed::fresh();
            let mut rig = rig();
            for password in [PASSWORD, "not-the-password"] {
                let body = json!({ "password": password }).to_string();
                let asker = post_all(
                    &rig.app.wake,
                    vec![ask("POST", "/verb/link/vault/prove", &body)],
                );
                let (status, body, _) = drive(&mut rig, asker).remove(0);
                assert_eq!((status, body["error"].clone()), refused("unsealed"));
            }
        }
        let sealed = Sealed::new();
        let mut rig = rig();
        let mut post = |body: Value| {
            let asker = post_all(
                &rig.app.wake,
                vec![ask("POST", "/verb/link/vault/prove", &body.to_string())],
            );
            let (status, body, _) = drive(&mut rig, asker).remove(0);
            (status, body)
        };
        for password in [PASSWORD, "not-the-password"] {
            let (status, body) = post(json!({ "password": password }));
            assert_eq!((status, body["error"].clone()), refused("locked"));
        }
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let file = std::fs::read(sealed.dir.path().join("secrets/vault.taji")).expect("the file");
        let clock = vault::locks_at();
        for body in [json!({ "password": "not-the-password" }), json!({})] {
            let (status, body) = post(body);
            assert_eq!(
                (status, body["error"].clone()),
                refused(Code::WrongPassword.as_str())
            );
        }
        assert_eq!(
            post(json!({ "password": PASSWORD })),
            (200, json!({ "state": "unlocked" }))
        );
        assert!(
            std::fs::read(sealed.dir.path().join("secrets/vault.taji")).expect("the file") == file
        );
        assert_eq!(vault::locks_at(), clock);
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Unlocked);
    }

    /// A lock posted while a proof runs takes the vault at once, and the
    /// proof answers 409 `locked`, even a right one.
    #[test]
    fn a_lock_during_a_proof_answers_it_locked() {
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        let reply = rig.app.vault_derive_by(
            LinkVerb::Prove {
                password: Some(PASSWORD.into()),
            },
            |_, _| vault::Derived::Proven(Ok(())),
        );
        let locked = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/vault/lock", ""));
        assert_eq!(locked.settled().status, 200);
        let (status, body) = settle(&mut rig, reply);
        assert_eq!((status, &body["error"]), (409, &json!("locked")), "{body}");
        assert!(vault::session().is_none());
    }

    /// A device unlock's derive with no device: the vault opened by its
    /// password, as the device's secret would open it.
    fn opened_as_the_device_would(
        derive: crate::entitlements::vault::Derive,
        dir: &std::path::Path,
    ) -> vault::Derived {
        assert!(matches!(
            derive,
            crate::entitlements::vault::Derive::UnlockDevice { .. }
        ));
        let opened = taji_secrets::VaultHandle::open(dir)
            .and_then(|handle| {
                handle.unlock(&taji_secrets::SecretBytes::from_slice(PASSWORD.as_bytes()))
            })
            .expect("the vault opens");
        vault::Derived::Unlocked(Ok(std::sync::Arc::new(opened)))
    }

    /// Settles `reply` on its own thread while the loop passes.
    fn settle(rig: &mut app_fixture::Rig, reply: crate::wire::Reply) -> (u16, Value) {
        let asker = std::thread::spawn(move || {
            let reply = reply.settled();
            let body: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
            (reply.status, body)
        });
        drive(rig, asker)
    }

    /// A device unlock lands on the unlock's own arm: seated, the boot it
    /// starts (the sim row `connecting`), the frame, then its 200.
    #[test]
    fn a_device_unlock_lands_as_an_unlock_does() {
        let sealed = Sealed::new();
        taji_trading::accounts::ensure_sim(sealed.dir.path()).expect("the sim row");
        let mut rig = rig();
        rig.app.trading = crate::trading::TradingState::flying(Vec::new());
        let reply = rig
            .app
            .vault_derive_by(LinkVerb::UnlockDevice, opened_as_the_device_would);
        let answered = settle(&mut rig, reply);
        assert_eq!(answered, (200, json!({ "state": "unlocked" })));
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Unlocked);
        assert!(vault::locks_at().is_some(), "the TTL starts");
        assert_eq!(
            rig.app.trading.states().get("taji_sim").copied(),
            Some(crate::entitlements::link::AccountState::Connecting),
            "the opened vault boots the rows"
        );
        assert!(rig.app.vaulting.in_flight().is_none(), "the slot is free");
    }

    /// `TAJI_DEV_UNLOCK` at boot: a locked vault whose device secret is kept
    /// opens as a device unlock does, the boot it starts included, the device
    /// never asked.
    /// Never against the person's own state, however `TAJI_STATE_DIR` names it.
    #[test]
    fn dev_unlock_is_never_on_against_the_persons_own_state() {
        let own = std::path::Path::new("/nowhere/Taji");
        let one = Some(std::ffi::OsStr::new("1"));
        assert!(!dev_unlock(one, own, own));
        assert!(!dev_unlock(
            one,
            std::path::Path::new("/nowhere/Taji/"),
            own
        ));
        assert!(dev_unlock(one, std::path::Path::new("/nowhere/test"), own));
        assert!(!dev_unlock(
            None,
            std::path::Path::new("/nowhere/test"),
            own
        ));
    }

    #[test]
    fn a_dev_unlock_at_boot_opens_a_kept_vault() {
        use crate::entitlements::device;
        let sealed = Sealed::fresh();
        let dir = sealed.dir.path();
        let slot = vault::DeviceSlot {
            credential_id: b"dev".to_vec(),
            salt: [7; 32],
            secret: zeroize::Zeroizing::new([5; 32]),
        };
        vault::seal_at(dir, None, Some(PASSWORD), Some(slot)).expect("sealed");
        vault::lock_session();
        std::fs::write(dir.join("secrets/dev-unlock"), [5; 32]).expect("kept");
        device::set_fake(Some(std::sync::Arc::new(device::Fake {
            proved: Ok(()),
            derived: Err(device::DeviceError::Unavailable),
            proves: 0.into(),
        })));
        let mut rig = rig();
        rig.app.trading = crate::trading::TradingState::flying(Vec::new());
        rig.app.dev_unlock = true;
        rig.app.dev_unlock_at_boot();
        taji_types::testing::until("the unlock landed", || {
            let _ = rig.app.pass(&rig.events);
            rig.app.vaulting.in_flight().is_none()
        });
        device::set_fake(None);
        assert_eq!(vault::state_at(dir), VaultState::Unlocked);
        assert_eq!(
            rig.app.trading.states().get("taji_sim").copied(),
            Some(crate::entitlements::link::AccountState::Connecting),
            "the opened vault boots the rows"
        );
    }

    /// A mint under `TAJI_DEV_UNLOCK` needs no device from then on: the next
    /// boot opens the vault with every device call failing.
    #[test]
    fn a_dev_mint_opens_at_the_next_boot_with_no_device() {
        use crate::entitlements::device;
        let sealed = Sealed::fresh();
        let dir = sealed.dir.path();
        let fake = std::sync::Arc::new(device::Fake {
            proved: Err(device::DeviceError::Unavailable),
            derived: Err(device::DeviceError::Unavailable),
            proves: 0.into(),
        });
        device::set_fake(Some(std::sync::Arc::clone(&fake)));
        let mut minting = rig();
        minting.app.dev_unlock = true;
        let reply = minting.app.vault_derive(LinkVerb::Mint {
            password: Some(PASSWORD.into()),
            device: false,
        });
        assert_eq!(settle(&mut minting, reply).0, 200);
        vault::lock_session();

        let mut booted = rig();
        booted.app.dev_unlock = true;
        booted.app.dev_unlock_at_boot();
        taji_types::testing::until("the unlock landed", || {
            let _ = booted.app.pass(&booted.events);
            booted.app.vaulting.in_flight().is_none()
        });
        device::set_fake(None);
        assert_eq!(vault::state_at(dir), VaultState::Unlocked);
        assert_eq!(fake.proves.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// A mint without `TAJI_DEV_UNLOCK` keeps nothing: a boot under it opens
    /// nothing, the vault left to the device or the password.
    #[test]
    fn a_mint_without_dev_keeps_nothing() {
        let sealed = Sealed::fresh();
        let dir = sealed.dir.path();
        let mut minting = rig();
        let reply = minting.app.vault_derive(LinkVerb::Mint {
            password: Some(PASSWORD.into()),
            device: false,
        });
        assert_eq!(settle(&mut minting, reply).0, 200);
        vault::lock_session();
        assert!(!vault::dev_unlock_kept(dir));

        let mut booted = rig();
        booted.app.dev_unlock = true;
        booted.app.dev_unlock_at_boot();
        assert!(booted.app.vaulting.in_flight().is_none(), "no unlock began");
        assert_eq!(vault::state_at(dir), VaultState::Locked);
    }

    /// A lock posted while the device asks wins: answered at once, and the
    /// touch that lands after it opens nothing, its caller 409 `locked`.
    #[test]
    fn a_lock_during_a_device_unlock_wins() {
        let sealed = Sealed::new();
        let mut rig = rig();
        let reply = rig
            .app
            .vault_derive_by(LinkVerb::UnlockDevice, opened_as_the_device_would);
        let locked = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/vault/lock", ""));
        let locked = std::thread::spawn(move || (locked.settled().status, Instant::now()));
        let (status, body) = settle(&mut rig, reply);
        let landed = Instant::now();
        let (lock_status, lock_at) = locked.join().expect("the lock");
        assert_eq!(lock_status, 200);
        assert!(lock_at < landed, "the lock waited for the touch");
        assert_eq!((status, &body["error"]), (409, &json!("locked")), "{body}");
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Locked);
        assert!(vault::session().is_none());
    }

    /// A lock posted while the device enrols runs at once, and the enrol
    /// answers 409 `locked` even when its write landed before the lock.
    #[test]
    fn a_lock_during_an_enrol_answers_it_locked() {
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        let reply = rig.app.vault_derive_by(
            LinkVerb::EnrollDevice {
                password: Some(PASSWORD.into()),
            },
            |_, _| vault::Derived::Enrolled(Ok(())),
        );
        let locked = rig
            .app
            .answer_wire(&ask("POST", "/verb/link/vault/lock", ""));
        assert_eq!(locked.settled().status, 200);
        let (status, body) = settle(&mut rig, reply);
        assert_eq!((status, &body["error"]), (409, &json!("locked")), "{body}");
        assert!(vault::session().is_none());
    }

    /// A lock during a mint's derive waits for it, as it did behind the
    /// inline mint: the mint answers its password, then the lock locks what
    /// it sealed (run first, it would be 409 `not_sealed`).
    #[test]
    fn a_lock_during_a_mint_locks_what_it_sealed() {
        let fresh = Sealed::fresh();
        let mut rig = rig();
        let asker = post_all(
            &rig.app.wake,
            vec![
                ask(
                    "POST",
                    "/verb/link/vault/mint",
                    &json!({ "password": PASSWORD }).to_string(),
                ),
                ask("POST", "/verb/link/vault/lock", ""),
            ],
        );
        let answers = drive(&mut rig, asker);
        let (minted, locked) = (&answers[0], &answers[1]);
        assert_eq!(
            (minted.0, &minted.1),
            (200, &json!({ "password": PASSWORD }))
        );
        assert_eq!((locked.0, &locked.1), (200, &json!({ "state": "locked" })));
        assert_eq!(vault::state_at(fresh.dir.path()), VaultState::Locked);
        assert!(vault::session().is_none());
    }

    /// A lock during a rekey's derive waits for it: the rekey's write lands
    /// whole and answers `unlocked`, then the lock locks. Never `vault`, nor
    /// a rekey answering `locked`.
    #[test]
    fn a_lock_during_a_rekey_locks_after_it() {
        const NEW: &str = "m13-rekeyed-41c7";
        let sealed = Sealed::new();
        vault::unlock_at(sealed.dir.path(), PASSWORD).expect("unlocked");
        let mut rig = rig();
        let asker = post_all(
            &rig.app.wake,
            vec![
                ask(
                    "POST",
                    "/verb/link/vault/rekey",
                    &json!({ "current": PASSWORD, "password": NEW }).to_string(),
                ),
                ask("POST", "/verb/link/vault/lock", ""),
            ],
        );
        let answers = drive(&mut rig, asker);
        let (rekeyed, locked) = (&answers[0], &answers[1]);
        assert_eq!(
            (rekeyed.0, &rekeyed.1),
            (200, &json!({ "state": "unlocked" }))
        );
        assert_eq!((locked.0, &locked.1), (200, &json!({ "state": "locked" })));
        assert_eq!(vault::state_at(sealed.dir.path()), VaultState::Locked);
        assert!(vault::session().is_none());
        vault::unlock_at(sealed.dir.path(), NEW).expect("the new password opens it");
    }

    /// The mint's 200 still lands before the boot it starts: the sim row the
    /// opened vault boots reads `connecting` when the password comes back.
    #[test]
    fn the_mint_answers_before_the_boot_it_starts() {
        let fresh = Sealed::fresh();
        let mut rig = rig();
        rig.app.trading = crate::trading::TradingState::flying(Vec::new());
        let asker = post_all(
            &rig.app.wake,
            vec![ask(
                "POST",
                "/verb/link/vault/mint",
                &json!({ "password": PASSWORD }).to_string(),
            )],
        );
        let answers = drive(&mut rig, asker);
        assert_eq!(
            (answers[0].0, &answers[0].1),
            (200, &json!({ "password": PASSWORD }))
        );
        assert_eq!(vault::state_at(fresh.dir.path()), VaultState::Unlocked);
        assert_eq!(
            rig.app.trading.states().get("taji_sim").copied(),
            Some(crate::entitlements::link::AccountState::Connecting),
            "the boot the mint asked has not landed"
        );
    }
}

#[cfg(test)]
mod continuous_tests {
    use super::*;

    fn nq(year: u16, month: u8) -> taji_brokerage::Instrument {
        taji_brokerage::Instrument::Future {
            root: "NQ".into(),
            year,
            month,
        }
    }

    /// A rig over one `@NQ` chart, its first subscription drained: the pane,
    /// its request id and its key.
    fn at_nq() -> (app_fixture::Rig, PaneId, u64, data::SubscriptionKey) {
        let (desks, pane) = crate::tree::tests::stack_with_pane("continuous:@NQ");
        let mut rig = app_fixture::app(desks);
        rig.app.resubscribe(Some(pane));
        let (key, request_id) = subscribed(&mut rig).pop().expect("a subscription");
        (rig, pane, request_id, key)
    }

    /// Every subscription asked since last drained.
    fn subscribed(rig: &mut app_fixture::Rig) -> Vec<(data::SubscriptionKey, u64)> {
        let mut keys = Vec::new();
        while let Ok(command) = rig.commands.try_recv() {
            if let data::DataCommand::Subscribe {
                key, request_id, ..
            } = command
            {
                keys.push((key, request_id));
            }
        }
        keys
    }

    /// `pane`'s read as landed: `stated`, fresh for a day.
    fn held(
        rig: &mut app_fixture::Rig,
        pane: PaneId,
        stated: Result<taji_brokerage::Instrument, &str>,
    ) {
        let item = crate::it("continuous:@NQ");
        let read =
            (rig.app.trades_as.entry(pane)).or_insert_with(|| TradesAsRead::new(item.clone()));
        read.held = Some(
            stated
                .map(|instrument| taji_trading::hub::TradesAs {
                    item,
                    instrument,
                    provider: Some(taji_massive::provider()),
                    fresh_until: chrono::DateTime::<chrono::Utc>::from(
                        taji_types::clock::system_now(),
                    )
                    .timestamp()
                        + 86_400,
                })
                .map_err(str::to_string),
        );
    }

    /// No provider serving `@NQ`'s bars: what `key`'s series answers.
    fn refused(rig: &mut app_fixture::Rig, request_id: u64, key: data::SubscriptionKey) {
        let error = taji_brokerage::ReadError::NotServed {
            tried: Vec::new(),
            product: taji_brokerage::DataProduct::Bars,
            class: Some(taji_brokerage::InstrumentClass::Future),
            skipped: vec![taji_brokerage::Skipped {
                provider: taji_massive::provider(),
                reason: "massive has no ticker for continuous:@NQ".into(),
                continuous: true,
            }],
            reason: "massive: massive has no ticker for continuous:@NQ".into(),
        };
        rig.feed
            .send(DataMessage::Error {
                error,
                request_id,
                key,
            })
            .expect("the feed");
        rig.app.turn();
        rig.app.poll_trades_as();
    }

    fn charted(rig: &app_fixture::Rig, pane: PaneId) -> Option<taji_brokerage::Instrument> {
        rig.app.trades_as.get(&pane)?.charted.clone()
    }

    /// A continuous no provider serves bars of charts the contract it trades
    /// as under the contract's own key, and the view names it; a roll's new
    /// contract rebinds the pane to its series.
    #[test]
    fn a_continuous_no_provider_serves_charts_its_contract_and_rolls() {
        let (mut rig, pane, request_id, key) = at_nq();
        held(&mut rig, pane, Ok(nq(2026, 12)));
        refused(&mut rig, request_id, key);
        assert_eq!(charted(&rig, pane), Some(nq(2026, 12)));
        let keys = subscribed(&mut rig);
        assert_eq!(
            keys.iter()
                .map(|(key, _)| key.symbol.to_string())
                .collect::<Vec<_>>(),
            ["future:NQZ26"]
        );
        let desk = rig.app.desks.active_id().expect("a desk");
        let tree = rig.app.tree().expect("a tree");
        let view = tree
            .read(&format!("desk/{desk}/chart/view"))
            .expect("the view");
        assert_eq!(
            view["instrument"]["charted"],
            serde_json::json!(nq(2026, 12))
        );

        held(&mut rig, pane, Ok(nq(2027, 3)));
        rig.app.poll_trades_as();
        assert_eq!(charted(&rig, pane), Some(nq(2027, 3)));
        let keys = subscribed(&mut rig);
        assert_eq!(
            keys.iter()
                .map(|(key, _)| key.symbol.to_string())
                .collect::<Vec<_>>(),
            ["future:NQH27"]
        );
    }

    /// A continuous no provider serves and none states a contract of stays
    /// its one refusal: no contract guessed, none charted.
    #[test]
    fn a_continuous_with_no_stated_contract_stays_refused() {
        let (mut rig, pane, request_id, key) = at_nq();
        held(&mut rig, pane, Err("massive lists no contract of NQ"));
        refused(&mut rig, request_id, key);
        assert_eq!(charted(&rig, pane), None);
        assert!(subscribed(&mut rig).is_empty());
    }

    /// A refusal for another cause (a plan, a timeframe, nothing linked) is
    /// the continuous's own: no contract is charted for it.
    #[test]
    fn a_continuous_refused_for_another_cause_charts_no_contract() {
        let (mut rig, pane, request_id, key) = at_nq();
        held(&mut rig, pane, Ok(nq(2026, 12)));
        let error = taji_brokerage::ReadError::NotServed {
            tried: Vec::new(),
            product: taji_brokerage::DataProduct::Bars,
            class: Some(taji_brokerage::InstrumentClass::Future),
            skipped: Vec::new(),
            reason: "no linked provider serves future".into(),
        };
        rig.feed
            .send(DataMessage::Error {
                error,
                request_id,
                key,
            })
            .expect("the feed");
        rig.app.turn();
        rig.app.poll_trades_as();
        assert_eq!(charted(&rig, pane), None);
        assert!(subscribed(&mut rig).is_empty());
    }

    /// A new pin, or none, judges the continuous afresh: the contract the
    /// old pin charted is dropped and the pane subscribes the continuous.
    #[test]
    fn a_pin_change_unbinds_the_charted_contract() {
        let (mut rig, pane, _, _) = at_nq();
        let desk = rig.app.desks.active_id().expect("a desk");
        let pin = |rig: &mut app_fixture::Rig, provider| {
            (rig.app)
                .wire_verb(crate::wire::AppVerb::SetProvider {
                    desk,
                    pane: Some(pane),
                    provider,
                })
                .expect("pinned");
            subscribed(rig).pop().expect("a subscription")
        };
        // Keyless, so linked on every device: the kernel keeps only a linked pin.
        let (key, request_id) = pin(&mut rig, Some(taji_edgar::provider()));
        held(&mut rig, pane, Ok(nq(2026, 12)));
        refused(&mut rig, request_id, key);
        assert_eq!(charted(&rig, pane), Some(nq(2026, 12)));
        subscribed(&mut rig);
        let (key, _) = pin(&mut rig, None);
        assert_eq!(charted(&rig, pane), None);
        assert_eq!(key.symbol.to_string(), "continuous:@NQ");
    }
}

#[cfg(test)]
mod commit_bench {
    use super::*;

    /// The ceremony commit on the loop, by stage: a first link of a paper
    /// pair over the seated sim row, then three rotations of it. A bench, not
    /// a gate, and the arm reads the process's state dir, so it runs only on
    /// an empty one and with no route out (the boots it starts dial nothing):
    /// `unshare -rn env TAJI_STATE_DIR=<an empty dir> <the lib test binary>
    /// --ignored --exact kernel::commit_bench::the_ceremony_commit_by_stage --nocapture`.
    #[test]
    #[ignore = "bench: TAJI_STATE_DIR=<an empty dir>, under unshare -rn"]
    fn the_ceremony_commit_by_stage() {
        let state = taji_persist::state_dir();
        assert!(
            std::env::var_os("TAJI_STATE_DIR").is_some()
                && taji_trading::accounts::read_all(&state).is_empty(),
            "TAJI_STATE_DIR=<an empty dir>"
        );
        let _session = vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        vault::seal_at(&state, None, Some("m13-bench-9f3a"), None).expect("sealed");
        taji_trading::accounts::ensure_sim(&state).expect("the sim row");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let mut rig = app_fixture::app(desks);
        let tokio = rig.app.tokio_handle.clone();
        let (trading, rx) = crate::trading::TradingState::seated_at(&state, &tokio);
        rig.app.trading = trading;
        telemetry::set_timing(Some(true));
        crate::logged();
        // The reboot's own line is info; the bench runs alone.
        log::set_max_level(log::LevelFilter::Info);
        for round in 0..4 {
            let pending = rig
                .app
                .linking
                .begin("venue/link", "alpaca", None)
                .expect("the lock");
            let (tx, token) = mpsc::channel();
            rig.app.link_slots.spawn(&tokio, move |minted| {
                let _ = tx.send(minted);
                async {}
            });
            let token = token.recv().expect("a token");
            let outcome = CeremonyOutcome::Linked(crate::entitlements::Linked {
                venue: taji_alpaca::venue(),
                env: taji_trading::Env::Paper,
                as_of: "2026-11-01".into(),
                seal: Some(crate::entitlements::Seal::Pair(std::sync::Arc::new(
                    Credentials::new(
                        "PK00000000000000000".into(),
                        "bench-secret-not-a-key".into(),
                    ),
                ))),
                accounts: vec![("PA00000001".into(), false, String::new())],
                tier: Some(crate::entitlements::PlanTier::Basic),
                refresh_by_utc: None,
                checked: None,
            });
            let _ = telemetry::take_timing_lines();
            let seen = crate::logged().lock().unwrap().len();
            let started = Instant::now();
            rig.app
                .handle_event(UserEvent::LinkCeremonyResult { outcome, token });
            let held = started.elapsed().as_secs_f64() * 1000.0;
            let reply = pending.recv_timeout(app_fixture::HANG).expect("answered");
            assert_eq!(reply.status, 200);
            let reboots: Vec<String> = crate::logged().lock().unwrap()[seen..]
                .iter()
                .filter(|line| line.contains("reboot held the loop"))
                .cloned()
                .collect();
            eprintln!(
                "round {round}: the arm held the loop {held:.2} ms: {} [{}]",
                telemetry::take_timing_lines().join("; "),
                reboots.join("; ")
            );
            rig.app.trading.land_at(&rx, &state, &tokio);
        }
        telemetry::set_timing(None);
        vault::lock_session();
    }

    #[test]
    fn the_log_names_an_account_by_its_last_four() {
        use std::io::Write as _;

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("taji.log");
        taji_brokerage::number::know("LOG1234567");
        let mut log = CappedLog::open(path.clone(), 1024, false).unwrap();
        writeln!(log, "http transport: /accounts/LOG1234567/orders").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "http transport: /accounts/****4567/orders\n"
        );
    }

    #[test]
    fn capped_log_rotates_within_a_run_and_on_open() {
        use std::io::Write as _;

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("taji.log");
        let rotated = tmp.path().join("taji.log.1");

        // Within a run: writing past cap rotates current to .1 and caps active file.
        let mut log = CappedLog::open(path.clone(), 16, false).unwrap();
        log.write_all(b"aaaaaaaaaa").unwrap(); // 10 bytes
        assert!(!rotated.exists());
        log.write_all(b"bbbbbbbbbb").unwrap(); // 10 + 10 > 16 -> rotates
        assert_eq!(std::fs::read_to_string(&rotated).unwrap(), "aaaaaaaaaa");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "bbbbbbbbbb");
        log.write_all(b"cccccccccc").unwrap(); // rotates again, replacing .1
        assert_eq!(std::fs::read_to_string(&rotated).unwrap(), "bbbbbbbbbb");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "cccccccccc");
        drop(log);

        // rotate_on_open = true (taji.log at boot) moves prior run's log to .1.
        let mut boot_log = CappedLog::open(path.clone(), 16, true).unwrap();
        assert_eq!(std::fs::read_to_string(&rotated).unwrap(), "cccccccccc");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        boot_log.write_all(b"new run").unwrap();
        drop(boot_log);

        // rotate_on_open = false (ui.log / window.log) rotates an already-oversized file on open.
        let ui = tmp.path().join("ui.log");
        let ui_rot = tmp.path().join("ui.log.1");
        std::fs::write(&ui, "0123456789abcdef").unwrap(); // 16 bytes == cap
        let mut ui_log = CappedLog::open(ui.clone(), 16, false).unwrap();
        ui_log.write_all(b"fresh").unwrap();
        assert_eq!(
            std::fs::read_to_string(&ui_rot).unwrap(),
            "0123456789abcdef"
        );
        assert_eq!(std::fs::read_to_string(&ui).unwrap(), "fresh");
    }
}

#[cfg(test)]
mod indicator_write_tests {
    use super::app_fixture::{self, HANG, ask};
    use super::vault_derive_tests::drive;
    use super::*;
    use serde_json::{Value, json};

    const RSI: &str = include_str!("../../taji-script/examples/rsi.rs");

    /// A rig whose one Desk has a directory under the returned root.
    fn rig() -> (app_fixture::Rig, DeskId, tempfile::TempDir) {
        let root = tempfile::tempdir().expect("a desks root");
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let desk = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        rig.app.desks_root = Some(root.path().into());
        (rig, desk, root)
    }

    /// One chart binding `mine`, the recipe's custom of `source`.
    fn recipe(source: &str) -> crate::wire::Founded {
        crate::wire::Founded::Recipe(Box::new(
            serde_json::from_value(json!({
                "layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                    {"kind": "chart", "indicators": [{"definition": "mine"}]}]}}}],
                "customs": [{"name": "mine", "source": source}],
            }))
            .expect("a recipe"),
        ))
    }

    fn noted(rig: &mut app_fixture::Rig, desk: DeskId) {
        let note = rig
            .answer(&ask(
                "POST",
                &format!("/verb/desk/{desk}/notes/add"),
                &json!({ "text": "while it compiles" }),
            ))
            .settled();
        assert_eq!(note.status, 200);
    }

    /// A verb posted while an `indicators/write` compiles is answered before
    /// the compile ends; the write then stores its version and answers, its
    /// compile the one a bind of it takes.
    #[test]
    fn heavy_a_verb_is_answered_while_a_write_compiles() {
        let source = format!("{RSI}// written while a verb is answered\n");
        let (mut rig, desk, _root) = rig();
        let (open, gate) = mpsc::channel::<()>();
        let write = rig.app.indicator_write_by(
            desk,
            "gated".into(),
            source.clone(),
            String::new(),
            move |source| {
                gate.recv_timeout(HANG).expect("the gate opens");
                crate::customs::passed(source)
            },
        );
        noted(&mut rig, desk);
        open.send(()).expect("the compile waits on the gate");
        let written = drive(&mut rig, std::thread::spawn(move || write.settled()));
        let body: Value = serde_json::from_slice(&written.body).expect("a JSON body");
        assert_eq!(
            (written.status, &body["definition"]),
            (200, &json!("gated@1"))
        );
        let held = rig.app.indicator_host.customs.latest(Some(desk), "gated");
        assert_eq!(held.map(|v| v.n), Some(1));
        assert!(
            taji_script::Lane::shared().holds(&source),
            "a bind compiles it again"
        );
    }

    /// A passing `indicators/check` stores nothing, so its compile leaves the lane.
    #[test]
    fn heavy_a_passing_check_leaves_nothing_on_the_lane() {
        let source = format!("{RSI}// checked, never stored\n");
        let (mut rig, desk, _root) = rig();
        let checked = rig
            .answer(&ask(
                "POST",
                &format!("/verb/desk/{desk}/indicators/check"),
                &json!({ "source": source }),
            ))
            .settled();
        let body: Value = serde_json::from_slice(&checked.body).expect("a JSON body");
        assert_eq!(
            (checked.status, &body["errors"]),
            (200, &json!([])),
            "{body}"
        );
        assert!(!taji_script::Lane::shared().holds(&source));
    }

    /// A verb posted while a `desks/new` recipe's check runs is answered
    /// before the check ends; the Desk is then built, its custom's compile the
    /// one its binding took.
    #[test]
    fn heavy_a_verb_is_answered_while_a_recipe_desks_check_runs() {
        let source = format!("{RSI}// a recipe's custom while a verb is answered\n");
        let (mut rig, desk, _root) = rig();
        let (open, gate) = mpsc::channel::<()>();
        let founded = rig.app.new_desk_by(
            "Gated".into(),
            None,
            recipe(&source),
            false,
            move |recipe, ground| {
                gate.recv_timeout(HANG).expect("the gate opens");
                crate::recipe::check(recipe, ground)
            },
        );
        noted(&mut rig, desk);
        open.send(()).expect("the check waits on the gate");
        let founded = drive(&mut rig, std::thread::spawn(move || founded.settled()));
        let body: Value = serde_json::from_slice(&founded.body).expect("a JSON body");
        assert_eq!(founded.status, 200, "{body}");
        let id: DeskId = serde_json::from_value(body["desk"].clone()).expect("a Desk id");
        let customs = &rig.app.indicator_host.customs;
        assert!(customs.latest(Some(id), "mine").is_some());
        assert!(
            taji_script::Lane::shared().holds(&source),
            "its binding compiled it again"
        );
    }

    /// A dry `desks/new` builds nothing, so its custom's compile leaves the lane.
    #[test]
    fn heavy_a_dry_recipe_desk_leaves_nothing_on_the_lane() {
        let source = format!("{RSI}// a dry recipe's custom\n");
        let (mut rig, _, _root) = rig();
        let founded = rig.app.new_desk_by(
            "Dry".into(),
            None,
            recipe(&source),
            true,
            crate::recipe::check,
        );
        let founded = drive(&mut rig, std::thread::spawn(move || founded.settled()));
        let body: Value = serde_json::from_slice(&founded.body).expect("a JSON body");
        assert_eq!(
            (founded.status, &body["desk"]),
            (200, &Value::Null),
            "{body}"
        );
        assert!(!taji_script::Lane::shared().holds(&source));
    }
}

#[cfg(test)]
mod heavy_canary_gate_tests {
    use std::time::{Duration, Instant};

    /// A quit shutting the runtime down while a source's first worker waits on
    /// the canary there ends within the canary's run, never at the runtime's
    /// bounded wait: the gate drives no future on the runtime being shut down.
    #[test]
    fn a_runtime_shut_down_mid_canary_is_not_held_by_it() {
        let state = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = state.path().to_path_buf();
        let (entering, entered) = std::sync::mpsc::channel();
        runtime.spawn(async move {
            let _ = super::canary_gate(&dir, true, move || entering.send(()).unwrap());
        });
        entered.recv().unwrap();
        let quit = Instant::now();
        runtime.shutdown_timeout(Duration::from_secs(10));
        assert!(
            quit.elapsed() < Duration::from_secs(5),
            "the shutdown waited {:?} on the canary",
            quit.elapsed()
        );
    }
}

/// A draft (`written::provisional`) lives as long as an answer shows it.
#[cfg(all(test, unix))]
mod heavy_draft_tests {
    use super::app_fixture::{self, ask};
    use super::*;
    use crate::install::tests::Rig as Plugins;
    use crate::written::provisional::heavy_tests::drafted;
    use serde_json::{Value, json};

    /// A rig on one Desk with `mine` drafted, its registry and installed set the rig's.
    fn rig() -> (app_fixture::Rig, DeskId, Plugins) {
        let (desks, _) = crate::tree::tests::stack_with_pane("equity:AAPL");
        let desk = desks.active_id().expect("a Desk");
        let mut rig = app_fixture::app(desks);
        let plugins = Plugins::new();
        rig.app.plugins = plugins.registry.clone();
        rig.app.installed = plugins.installed.clone();
        draft(&plugins);
        (rig, desk, plugins)
    }

    fn draft(plugins: &Plugins) {
        let made = plugins.installed.provisional("mine", drafted("<p>one</p>"));
        assert!(plugins.rt.block_on(made).is_ok(), "it bundles");
    }

    fn floats(plugins: &Plugins) -> bool {
        crate::written::provisional::floats(&plugins.registry)
    }

    /// `kind` opened as an answer on `desk`: its pane id.
    fn open(rig: &mut app_fixture::Rig, desk: DeskId, kind: &str, props: &Value) -> u64 {
        let path = format!("/verb/desk/{desk}/layout/add_pane");
        let body = json!({ "kind": kind, "provisional": true, "props": props });
        let reply = rig.answer(&ask("POST", &path, &body)).settled();
        let body: Value = serde_json::from_slice(&reply.body).expect("a JSON body");
        assert_eq!(reply.status, 200, "{body}");
        body["pane_ids"][0].as_u64().expect("its id")
    }

    fn close(rig: &mut app_fixture::Rig, desk: DeskId, pane: u64) {
        let path = format!("/verb/desk/{desk}/layout/close_pane");
        let reply = (rig.answer(&ask("POST", &path, &json!({ "pane_id": pane })))).settled();
        assert_eq!(reply.status, 200);
    }

    #[test]
    fn a_redraft_is_shown_in_the_answer_already_open() {
        let (mut rig, desk, plugins) = rig();
        let first = open(&mut rig, desk, "mine.pane", &Value::Null);
        let other = open(&mut rig, desk, "notes", &Value::Null);
        assert_ne!(first, other);
        draft(&plugins);
        assert_eq!(open(&mut rig, desk, "mine.pane", &Value::Null), first);
        let held = rig.app.desks.get_mut(desk).expect("the Desk");
        assert_eq!(held.answers.len(), 2);
        assert_eq!(held.shown().map(u64::from), Some(first));
    }

    #[test]
    fn a_draft_is_dismissed_with_the_last_answer_showing_it() {
        let (mut rig, desk, plugins) = rig();
        let first = open(&mut rig, desk, "mine.pane", &Value::Null);
        let elsewhere = rig
            .app
            .desks
            .add_below_active(taji_pane_layout::PaneLayout::create());
        let elsewhere = elsewhere.expect("a second Desk");
        open(&mut rig, elsewhere, "mine.pane", &Value::Null);
        close(&mut rig, desk, first);
        assert!(floats(&plugins), "the other Desk shows it");
        rig.app.delete_desk(elsewhere).expect("deleted");
        assert!(!floats(&plugins), "with its Desk");
        assert!(!plugins.state().join("plugins/mine").exists());

        draft(&plugins);
        open(&mut rig, desk, "mine.pane", &Value::Null);
        for _ in 0..taji_pane_layout::answers::HELD {
            assert!(floats(&plugins));
            open(&mut rig, desk, "notes", &Value::Null);
        }
        assert!(!floats(&plugins), "past the eighth");

        draft(&plugins);
        open(&mut rig, desk, "mine.pane", &Value::Null);
        for answer in &mut rig.app.desks.get_mut(desk).expect("the Desk").answers {
            answer.last_focus_utc = 0;
        }
        rig.app.sweep_answers();
        assert!(!floats(&plugins), "swept");
    }

    /// Only Keep docks a draft: its code goes with its last answer, and a docked pane would lose it.
    #[test]
    fn a_draft_is_docked_by_keep_alone() {
        let (mut rig, desk, plugins) = rig();
        let first = open(&mut rig, desk, "mine.pane", &Value::Null);
        let docked = (rig.app.desks.get_mut(desk))
            .and_then(|row| row.layout.as_grid())
            .and_then(|grid| grid.panes_iter().map(|(id, _)| id).next())
            .expect("a pane");
        for (verb, body) in [
            ("add_pane", json!({ "kind": "mine.pane" })),
            ("popup", json!({ "kind": "mine.pane" })),
            (
                "set_kind",
                json!({ "pane_id": docked, "kind": "mine.pane" }),
            ),
        ] {
            let path = format!("/verb/desk/{desk}/layout/{verb}");
            let reply = rig.answer(&ask("POST", &path, &body)).settled();
            let said = String::from_utf8_lossy(&reply.body).into_owned();
            assert_eq!(reply.status, 409, "{verb}: {said}");
            assert!(said.contains("mine is a draft: Keep"), "{verb}: {said}");
        }
        assert!(floats(&plugins));
        close(&mut rig, desk, first);
        assert!(!floats(&plugins));
    }

    /// Dismissed by its route, its answers end with it on every Desk.
    #[test]
    fn a_dismissed_draft_takes_its_answers() {
        let (mut rig, desk, plugins) = rig();
        open(&mut rig, desk, "mine.pane", &Value::Null);
        let notes = open(&mut rig, desk, "notes", &Value::Null);
        let reply = (rig.answer(&ask("POST", "/verb/plugins/mine/dismiss", &json!({})))).settled();
        assert_eq!(reply.status, 200);
        assert!(!floats(&plugins));
        let answers = &rig.app.desks.get_mut(desk).expect("the Desk").answers;
        let ids: Vec<u64> = answers.iter().map(|a| a.pane_id.into()).collect();
        assert_eq!(ids, [notes]);
    }

    /// Its last answer closed while its Keep is checked: a Keep refused leaves it for the next sweep.
    #[test]
    fn a_draft_ended_during_its_keep_is_dismissed_after_it() {
        let (mut rig, desk, plugins) = rig();
        let first = open(&mut rig, desk, "mine.pane", &Value::Null);
        let keeping = plugins.installed.try_busy("mine").expect("free");
        close(&mut rig, desk, first);
        rig.app.sweep_answers();
        assert!(floats(&plugins), "its Keep runs");
        drop(keeping);
        rig.app.sweep_answers();
        assert!(!floats(&plugins));
    }

    /// The next boot removed the draft, so the answer that showed it is not restored; a written plugin's is.
    #[test]
    fn a_drafts_answer_is_not_restored() {
        let (mut kept, desk, plugins) = rig();
        open(&mut kept, desk, "mine.pane", &Value::Null);
        let notes = open(&mut kept, desk, "notes", &Value::Null);
        let root = tempfile::tempdir().expect("a desks root");
        kept.app.desks_root = Some(root.path().to_path_buf());
        let due = kept.app.last_persist + crate::persist_capture::PERSIST_INTERVAL;
        assert!(kept.app.persist_step(due));
        plugins.installed.dismiss("mine").expect("a boot's sweep");
        let loaded = || crate::desks_dir::load(root.path());

        let mut next = app_fixture::app(Desks::empty());
        next.app.restore_desks(loaded(), Some(desk), 800.0, 600.0);
        let answers = &next.app.desks.get_mut(desk).expect("the Desk").answers;
        let ids: Vec<u64> = answers.iter().map(|a| a.pane_id.into()).collect();
        assert_eq!(ids, [notes]);

        draft(&plugins);
        let mut next = app_fixture::app(Desks::empty());
        next.app.plugins = plugins.registry.clone();
        next.app.restore_desks(loaded(), Some(desk), 800.0, 600.0);
        let answers = &next.app.desks.get_mut(desk).expect("the Desk").answers;
        assert_eq!(answers.len(), 2, "a plugin this run has keeps its answer");
    }
}
