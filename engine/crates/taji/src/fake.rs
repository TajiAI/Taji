//! The kernel's test rigs, for this crate's tests and its dependents' (`test-support`).

use std::sync::Mutex;

use taji_trading::TradingModel;

pub use crate::kernel::app_fixture::{Rig, app, ask, got, serve_through};
pub use crate::trading::rig::Trading;
pub use crate::wire::ws::LiveFrames;

/// Every warning logged in this process once a test has called this: `log`
/// has no scoped sink, so the one capture is installed process-wide.
pub fn logged() -> &'static std::sync::Mutex<Vec<String>> {
    struct Capture;
    static LINES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            if let Ok(mut lines) = LINES.lock() {
                lines.push(record.args().to_string());
            }
        }
        fn flush(&self) {}
    }
    if log::set_logger(&Capture).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    &LINES
}

/// A test's item, its kind named (`equity:AAPL`).
pub fn it(text: &str) -> taji_brokerage::Subject {
    taji_brokerage::parse_item(text).expect(text)
}

pub const ACCOUNT: &str = "taji_sim";

/// A stack whose active Desk holds one chart pane bound to `symbol`, and
/// that pane's id. The id is minted then inserted — exactly how production
/// installs a pane — so the `next_pane_id` counter stays consistent with the
/// live pane.
pub fn stack_with_pane(symbol: &str) -> (taji_pane_layout::Desks, u32) {
    use taji_pane_layout::{Desk, Desks, PaneLayout};

    let mut stack = Desks::empty();
    stack.add(Desk::new(PaneLayout::create()));
    let pane_id = stack.mint_pane_id();
    let grid = stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("the fixture stack is a Grid");
    grid.insert_pane_with(pane_id, |id| {
        Box::new(taji_chart::ChartPane::new(
            id,
            taji_chart::ChartEngine::new(800.0, 600.0),
            taji_chart::ChartBinding::new(crate::it(symbol), taji_types::Timeframe::FiveMinute),
        ))
    });
    grid.set_workspace_layout(taji_pane_layout::Tree::single(pane_id))
        .expect("the one pane is the root");
    (stack, pane_id)
}

/// `ids` side by side in equal columns, the first focused; split ids from
/// `mint`.
pub fn columns(ids: &[u32], mut mint: impl FnMut() -> u32) -> taji_pane_layout::Tree {
    use taji_pane_layout::tree::{Dir, LINES, Node};
    fn chain(ids: &[u32], from: u8, mint: &mut dyn FnMut() -> u32) -> Node {
        let stack = Node::Stack {
            panes: vec![ids[0]],
            active: ids[0],
        };
        if ids.len() == 1 {
            return stack;
        }
        let at = from + (LINES - from) / u8::try_from(ids.len()).expect("a few panes");
        Node::Split {
            id: mint(),
            dir: Dir::Row,
            at,
            a: Box::new(stack),
            b: Box::new(chain(&ids[1..], at, mint)),
        }
    }
    taji_pane_layout::Tree {
        root: chain(ids, 0, &mut mint),
        focused: ids[0],
    }
}

/// The sim arm booted headless over a temp state dir, with its root. The
/// directory is returned because dropping it takes the journal with it.
pub async fn sim_root() -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    sim_root_as(ACCOUNT).await
}

/// The sim root over a hub whose one client streams but never prints; the sim
/// fills a Market at the marked price.
pub async fn sim_root_as(
    account: &str,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    sim_root_on(
        account,
        Some(taji_trading::hub::Hub::quiet(
            tokio::runtime::Handle::current(),
        )),
    )
    .await
}

/// The sim root on `hub`; `None` boots a keyless one. The sim fills a Market at
/// the marked price.
pub async fn sim_root_on(
    account: &str,
    hub: Option<std::sync::Arc<taji_trading::hub::Hub>>,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    sim_root_gated(account, hub, Vec::new()).await
}

/// [`sim_root_on`], its gate admitting the signed seats `seat_gates`.
pub async fn sim_root_gated(
    account: &str,
    hub: Option<std::sync::Arc<taji_trading::hub::Hub>>,
    seat_gates: Vec<taji_trading::SeatGate>,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let dir = tempfile::tempdir().expect("a temp state dir");
    sim_root_over(dir, account, hub, seat_gates).await
}

/// [`sim_root_gated`] over `dir`, which may already hold a journal.
pub async fn sim_root_over(
    dir: tempfile::TempDir,
    account: &str,
    hub: Option<std::sync::Arc<taji_trading::hub::Hub>>,
    seat_gates: Vec<taji_trading::SeatGate>,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let sim = taji_trading::Arm::Sim;
    sim_root_carrying(dir, account, hub, seat_gates, sim, |carry| carry).await
}

/// [`sim_root`] bound as a live account, the sim still filling it.
pub async fn sim_root_live() -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let dir = tempfile::tempdir().expect("a temp state dir");
    let hub = taji_trading::hub::Hub::quiet(tokio::runtime::Handle::current());
    let live = taji_trading::Arm::Venue {
        venue: taji_types::Venue::register("alpaca").expect("a venue"),
        env: taji_trading::Env::Live,
    };
    sim_root_carrying(dir, ACCOUNT, Some(hub), Vec::new(), live, |carry| carry).await
}

/// [`sim_root`] whose every POST waits for a permit of `places`, and every
/// cancel's answer, the cancel taken, for one of `cancels`.
pub async fn sim_root_held(
    places: &std::sync::Arc<tokio::sync::Semaphore>,
    cancels: &std::sync::Arc<tokio::sync::Semaphore>,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let dir = tempfile::tempdir().expect("a temp state dir");
    let hub = taji_trading::hub::Hub::quiet(tokio::runtime::Handle::current());
    let sim = taji_trading::Arm::Sim;
    sim_root_carrying(dir, ACCOUNT, Some(hub), Vec::new(), sim, |carry| {
        carry.held(ACCOUNT, places, cancels)
    })
    .await
}

/// [`sim_root`] over a hub nothing streams to: its sim journals an equity order that
/// rests, then refuses it.
pub async fn sim_root_unfed() -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let dir = tempfile::tempdir().expect("a temp state dir");
    let hub = taji_trading::hub::Hub::stored(
        Vec::new(),
        tokio::runtime::Handle::current(),
        taji_trading::hub::store::Store::temp(),
    );
    let sim = taji_trading::Arm::Sim;
    sim_root_carrying(dir, ACCOUNT, Some(hub.clone()), Vec::new(), sim, |_| {
        taji_trading::config::Carry::hub(hub)
    })
    .await
}

/// [`sim_root_over`] bound as `bound`, on the carry `arm` makes of the sim's.
async fn sim_root_carrying(
    dir: tempfile::TempDir,
    account: &str,
    hub: Option<std::sync::Arc<taji_trading::hub::Hub>>,
    seat_gates: Vec<taji_trading::SeatGate>,
    bound: taji_trading::Arm,
    arm: impl FnOnce(taji_trading::config::Carry) -> taji_trading::config::Carry,
) -> (
    tempfile::TempDir,
    std::sync::Arc<taji_trading::TradingRoot>,
    TradingModel,
) {
    let mut config = taji_trading::TradingConfig {
        carry: None,
        state_dir: dir.path().to_path_buf(),
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![taji_trading::AccountConfig {
            account: account.to_string(),
            arm: bound,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: std::time::Duration::from_secs(3600),
        seat_gates,
        signed_holds: Vec::new(),
    };
    // The hub the root would have built, so a keyless root stays keyless.
    let hub = hub.unwrap_or_else(|| {
        taji_trading::hub::Hub::boot(
            &config,
            tokio::runtime::Handle::current(),
            &taji_trading::hub::Vendors::builtin(),
        )
    });
    let carry = taji_trading::config::Carry::hub(hub).sim_armed(account, Some(dir.path()));
    config.carry = Some(arm(carry));
    let root = taji_trading::TradingRoot::boot(&config)
        .await
        .expect("the sim arm boots");
    let model = TradingModel::boot(&root, account);
    (dir, root, model)
}

/// So is the bound-account set, and these tests run in one binary with the
/// wire's: every test that publishes one takes this first, or another test's
/// rows decide whether this one's seat is running.
static BOUND_SERIAL: Mutex<()> = Mutex::new(());

/// Held for the rest of the test. Poison is ignored: a failing test must not
/// take the others with it.
pub fn bound_guard() -> std::sync::MutexGuard<'static, ()> {
    BOUND_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A `/ws/live` reader on [`Rig::live`]'s frames, and the paths of an
/// envelope it has not handed out yet.
pub struct Events {
    frames: LiveFrames,
    queued: std::collections::VecDeque<serde_json::Value>,
}

/// A reader past `frames`' `hello`, so a verb sent after it cannot race it.
pub fn events(frames: LiveFrames) -> Events {
    let mut events = Events {
        frames,
        queued: std::collections::VecDeque::new(),
    };
    assert_eq!(event(&mut events).0, "hello");
    events
}

/// The next frame as [`heard`] reads it, within the socket's read timeout: a
/// missing frame fails rather than hanging the test.
pub fn event(events: &mut Events) -> (String, serde_json::Value) {
    events
        .within(std::time::Duration::from_secs(5))
        .expect("a frame")
}

impl Events {
    /// The next frame as [`heard`] reads it; `None` when none comes `within`.
    pub fn within(&mut self, within: std::time::Duration) -> Option<(String, serde_json::Value)> {
        loop {
            if let Some(path) = self.queued.pop_front() {
                return Some(("changed".into(), path));
            }
            if let Some(read) = heard(self.frames.next(within)?, &mut self.queued) {
                return Some(read);
            }
        }
    }
}

/// A `/ws/live` header as `(type, header less type and seq)`; `None` for one
/// a reader goes past: a `changed` envelope, its paths queued in order to be
/// read one `("changed", {path, …})` each, and `rate_limits`, on its own 1 Hz
/// tick rather than a change (`limits.rs` tests it).
pub fn heard(
    mut header: serde_json::Value,
    queued: &mut std::collections::VecDeque<serde_json::Value>,
) -> Option<(String, serde_json::Value)> {
    let header = header.as_object_mut().expect("an object");
    header.remove("seq");
    let kind = header.remove("type").expect("a type");
    if kind == "rate_limits" {
        return None;
    }
    if let Some(serde_json::Value::Array(paths)) =
        header.remove("paths").filter(|_| kind == "changed")
    {
        queued.extend(paths);
        return None;
    }
    Some((
        kind.as_str().expect("a word").to_string(),
        serde_json::Value::Object(header.clone()),
    ))
}

/// The rows a wire test runs against: one paper, one
/// live, with [`PAPER_ROW`] and [`LIVE_ROW`] for ids. A fake number, never a
/// venue's.
pub fn test_accounts() -> Vec<taji_trading::Account> {
    let brokerage =
        taji_trading::Brokerage::of(taji_types::Venue::register("alpaca").expect("a venue id"));
    let row = |id: &str, live: bool| taji_trading::Account {
        id: id.to_string(),
        brokerage,
        live,
        alias: taji_trading::accounts::default_alias(brokerage, live, "", "test"),
        tail: "test".to_string(),
        hash: String::new(),
        kind: String::new(),
        record: if live { "alpaca-live" } else { "alpaca" }.to_string(),
        linked_at: "2026-09-16T00:00:00Z".to_string(),
        approved: !live,
        approvals: None,
        mac: String::new(),
    };
    vec![row(PAPER_ROW, false), row(LIVE_ROW, true)]
}

pub const PAPER_ROW: &str = "alpaca_paper_test";
pub const LIVE_ROW: &str = "alpaca_live_test";

/// The contract with no bars and the span a fetch holds it empty over: the
/// one key the fetch writes and a run reads as held.
pub fn empty_contract() -> (taji_trading::hub::store::Series, (i64, i64)) {
    let empty = it("future:MNQZ27");
    let series = taji_trading::hub::store::Series {
        symbol: empty.key(),
        class: empty.class().expect("an instrument"),
        interval: taji_brokerage::Interval::OneMinute,
        adjustment: taji_types::Adjustment::SplitSpinoff,
        provider: taji_brokerage::ProviderId::register("tradestation").expect("a provider id"),
        session: taji_brokerage::EquitySession::Regular,
    };
    // 2024-01-02 and 2024-03-01, 00:00 UTC.
    (series, (1_704_153_600, 1_709_251_200))
}

/// A Desk id no test minted.
pub fn desk_id() -> taji_types::DeskId {
    taji_types::DeskId(taji_types::ids::mint("desk"))
}

/// A wire answer's body as JSON.
pub fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body:?}"))
}

/// What a refusal names: its code, or the field a `bad_ask` reason opens with.
pub fn word_of(body: &str) -> serde_json::Value {
    let said = json(body);
    if said["error"] != "bad_ask" {
        return said["error"].clone();
    }
    let reason = said["reason"].as_str().unwrap_or_default();
    serde_json::json!(
        reason
            .split(' ')
            .next()
            .unwrap_or_default()
            .trim_end_matches(':')
    )
}

pub fn names(body: &str, word: &str) -> bool {
    word_of(body) == word
}
