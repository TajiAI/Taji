//! The structural gate on the root: no credential type and no broker handle is
//! reachable above it, and the read model holds neither a broker handle nor a
//! journal writer.
//!
//! Every check is a text scan over source and manifests — no `cargo metadata`,
//! no graph walk. What that proves and what it does not:
//!
//! PROVES: this crate declares no `pub` item naming a credential or broker type;
//! `src/read_model.rs` contains no code line naming a broker handle or an append
//! method; `stadium` is declared by exactly one taji manifest; and no other taji
//! crate or plugin holds an `Arc<dyn ExecutionOps>` in code but the vendor
//! contract's venue module, which declares it.
//!
//! DOES NOT PROVE: that no such value is reachable by some other route — a
//! re-export chain, a generic parameter, a future crate that wraps this one. A
//! brittle reachability assertion is deliberately not attempted; what these
//! checks catch is the way the property actually gets lost, which is an edit
//! that adds a name.
//!
//! Each deny-list carries a guard-on-the-guard: a scan of a synthetic source
//! that DOES violate it, so a green here can never mean the list stopped
//! matching anything.

mod manifest;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use manifest::dep_names;

/// Types that must never appear in this crate's `pub` surface. A credential
/// (`KeyPair`, and the vault vocabulary it is read through) or a broker
/// handle (`ExecutionOps` and the two concrete adapters) named on a plain-`pub`
/// item is the property being lost.
///
/// `StadiumHandle`, `ReadModel` and `JournalAppend` are deliberately ABSENT:
/// they are the three things the root exposes upward.
const FORBIDDEN_IN_PUBLIC_SURFACE: &[&str] = &[
    "ExecutionOps",
    "SimBroker",
    "AlpacaEquityBroker",
    "AlpacaHttpClient",
    "KeyPair",
    "SecretBytes",
    "taji_secrets::ProviderId",
    "VaultHandle",
    "UnlockedVault",
    "MemJournal",
    "NotifyingJournal",
];

/// The sanctioned exceptions, matched exactly (trimmed): credentials that cross
/// INTO the root and are never handed back out. The session's unlocked vault:
/// `root.rs` reads the arms' records through it, `Hub::link` and
/// `Hub::link_probed` (a source's) seat the key linked after boot through it,
/// `Hub::unlocked` does the same for the data keys a vault opened after boot
/// holds, and `Hub::relink_venue` for the record a venue's credential change
/// left; `accounts::sign_all` MACs the account rows under a vault just sealed.
const ALLOWED_IN_PUBLIC_SURFACE: &[&str] = &[
    "pub vault: Option<Arc<UnlockedVault>>,",
    "pub fn sign_all(state_dir: &Path, vault: &UnlockedVault) -> std::io::Result<()> {",
    "pub fn link(&self, p: ProviderId, vault: Option<&Arc<UnlockedVault>>, plan: plugin::Plan) {",
    "pub fn link_probed(&self, p: ProviderId, vault: Option<&Arc<UnlockedVault>>) {",
    "pub fn relink_venue(&self, venue: Venue, vault: Option<&Arc<UnlockedVault>>) {",
    "pub fn unlocked(&self, vault: Option<&Arc<UnlockedVault>>) {",
    // test-support only: a live test drives a venue adapter through the kernel.
    "pub fn venue(ops: Arc<dyn ExecutionOps>, reads: Arc<dyn VenueReads>) -> Self {",
];

/// Symbols the read model may not name ANYWHERE, `pub` or not. Its one seam into
/// storage is `JournalReads`, which reads; a broker handle or an append method
/// appearing here is the pressbox discipline breaking.
const FORBIDDEN_IN_READ_MODEL: &[&str] = &[
    "ExecutionOps",
    "SimBroker",
    "AlpacaEquityBroker",
    "AlpacaHttpClient",
    "StadiumHandle",
    "MemJournal",
    "NotifyingJournal",
    "append_money",
];

/// The crate's whole upward surface, exhaustive. Each row is one of the three
/// permitted exposures or the config a caller needs to construct the root:
/// `TradingRoot` carries the per-account `StadiumHandle` and the notification;
/// `ReadModel`/`AccountView`/`BookRow`/`OrderView`/`HaltView` are the query
/// interface; `JournalAppend` is the notification payload; the two `commands`
/// rows are the place/cancel/flatten/advisory vocabulary, the `exits` row is
/// the held-exit service over the root's own handles, and the `rules` row is
/// the exit-plan-rule vocabulary, all plain data over the handle the root
/// already exposes; the rest is construction input and the refusal.
/// `TradingRoot` also carries a seat's three doors: its order
/// (`place_seat`, gated by its `SeatGate` row as any seat order is),
/// and its discrepancy table and decision (`declare_policy`,
/// `journal_decision`), one fixed journal row each, refused unless that row
/// admits the account. `Claim` and `Known` are its claim of a sender's
/// `intent_id` before a place: a held id and why none is held, plain data;
/// `order_legs` is the instruments and sides it compares, read off a kind.
///
/// `hub` is a fourth exposure and a deliberate one: the live bar plane is read
/// by the runner and by `data/hub`, and what crosses is bars and rows, never a
/// provider client. Within it, `hub::plane` is the one place naming what a
/// replay reads of the hub's private modules.
///
/// `arms::{LoginLimits, rate_limits}` is the rate-limit read: per login, a
/// provider, a label that is never the secret (a key's last four, a Gateway's
/// address) and its scopes' counters. It holds no credential and no handle.
///
/// `venues` is what each venue declares of itself (names, records, fees,
/// matrices): plain data read by id, no credential and no handle.
///
/// `AgentOrder` and `AGENT_SOURCE` ride the `commands` rows because the agent's
/// approved order routes agent-sourced. `AGENT_SOURCE` is its
/// own statement so the braced list stays under 100 columns: a wrapped one
/// collapses to `pub use commands::{` here and stops enumerating anything.
const UPWARD_SURFACE: &[&str] = &[
    "pub mod accounts;",
    "pub mod config;",
    "pub mod depth;",
    "pub mod fold;",
    "pub use accounts::{Account, Brokerage};",
    "pub use arms::{LoginLimits, rate_limits};",
    "pub use commands::AGENT_SOURCE;",
    "pub use commands::{AgentOrder, HumanIntent, HumanOrder, Placed, Verdict};",
    "pub use config::{AccountConfig, Arm, Env, Fee, SeatGate, TradingConfig};",
    "pub mod quotes;",
    "pub mod route;",
    "pub mod venues;",
    "pub use error::{TradingError, Word};",
    "pub use exits::{Bind, ExitKind, Exits, HeldExits, HeldOrder};",
    "pub use groups::{GroupMember, GroupRefusal, Groups, PositionGroup, groups_of};",
    "pub mod hub;",
    "pub mod instrument;",
    "pub use journal::JournalAppend;",
    "pub use marks::{Mark, Marks};",
    "pub use model::{AccountBook, Capability, MarkState, Position};",
    "pub use model::{AccountFills, Fill, FillSource, Intent, Order, Orders, PlacedOrder};",
    "pub use model::{Glyph, HeldLeg, LabelSide, Placement, RoundTrips, VenueOrder};",
    "pub use model::{RefreshFailure, StopCover, StopHolder};",
    "pub use model::{Actor, Direction, Draft, DraftPatch, Exec, ExitPair, Field};",
    "pub use model::{ExitAt, ExitBy, ExitUnit, Funds, PairAsk};",
    "pub use model::{LOT, PLAN_TRANCHES};",
    "pub use model::{Inferred, LineState, LiveIntent, ModelEvent, live_intent};",
    "pub use model::{OrderRow, PendingLeg, PendingReprice, Plan, PlanLeg};",
    "pub use model::{Refusal, RepriceAnswer, Reseat};",
    "pub use model::{Size, SymbolView, TradingModel};",
    "pub use model::{ArmWord, arm_word, clip, describe_trading_node, direction_of};",
    "pub use model::{buying_power_of, default_pair, exit_by, funds_pct};",
    "pub use model::{distance, infer_order_type, lot, unescape};",
    "pub use model::{next_pair_qty, reward_risk, spread_sizes, trail_line};",
    "pub use model::{EXTENDED_BRACKET, default_targets, ladder, stop_distance};",
    "pub use model::{TifChip, default_tif, market_kind, next_open_words, open_risk, session};",
    "pub use model::{side_word, size_draft};",
    "pub use read_model::{AccountView, BookRow, BreakKind, BreakRow, Breaks, HaltView};",
    "pub use read_model::{OrderView, ReadModel, VenueOrderRow};",
    "pub use root::{Claim, Known, TradingRoot};",
    "pub use rules::{FireDetail, Replacement, RuleFired, RulesDriver};",
    "pub use stadium::actor::order_legs;",
];

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> PathBuf {
    crate_root()
        .ancestors()
        .nth(3)
        .expect("engine/crates/<crate> sits three below the repo root")
        .to_path_buf()
}

fn rust_sources(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("readable src/") {
        let path = entry.expect("readable entry").path();
        if path.is_dir() {
            out.extend(rust_sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// A CODE line: not blank, not a `//`/`//!`/`///` comment. Prose about a
/// forbidden symbol is not a use of one, and excluding it is what lets these
/// files explain the property they carry.
fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim_start)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
}

/// Plain-`pub` item lines. `pub(crate)` / `pub(super)` are crate-internal and
/// deliberately not matched — the arms and the credential seam are `pub(crate)`
/// by design.
fn public_items(text: &str) -> Vec<&str> {
    code_lines(text).filter(|l| l.starts_with("pub ")).collect()
}

fn violations<'a>(lines: &[&'a str], forbidden: &[&str]) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|l| forbidden.iter().any(|bad| l.contains(bad)))
        .copied()
        .collect()
}

/// Set equality, not emptiness: a second leak fails, and so does an allow-row
/// whose line has gone — the exception can never outlive what it excuses.
#[test]
fn no_credential_and_no_broker_handle_in_the_public_surface() {
    let mut found: BTreeSet<String> = BTreeSet::new();
    for path in rust_sources(&crate_root().join("src")) {
        let text = std::fs::read_to_string(&path).expect("readable source");
        for line in violations(&public_items(&text), FORBIDDEN_IN_PUBLIC_SURFACE) {
            found.insert(line.to_string());
        }
    }
    let allowed: BTreeSet<String> = ALLOWED_IN_PUBLIC_SURFACE
        .iter()
        .map(|l| (*l).to_string())
        .collect();
    assert_eq!(
        found, allowed,
        "a credential or broker handle reached the root's public surface. Make the item \
         pub(crate), or the property is gone -- and an allow-row only stays while the line \
         it excuses does"
    );
}

#[test]
fn the_read_model_names_no_broker_handle_and_no_journal_writer() {
    let path = crate_root().join("src").join("read_model.rs");
    let text = std::fs::read_to_string(&path).expect("readable read_model.rs");
    let lines: Vec<&str> = code_lines(&text).collect();
    let found = violations(&lines, FORBIDDEN_IN_READ_MODEL);
    assert!(
        found.is_empty(),
        "the read model must be structurally read-only -- no broker handle, no journal \
         writer: {found:#?}"
    );
}

#[test]
fn the_upward_surface_is_exactly_what_the_root_may_expose() {
    let text =
        std::fs::read_to_string(crate_root().join("src").join("lib.rs")).expect("readable lib.rs");
    let declared: BTreeSet<&str> = code_lines(&text)
        .filter(|l| l.starts_with("pub "))
        .collect();
    let expected: BTreeSet<&str> = UPWARD_SURFACE.iter().copied().collect();
    assert_eq!(
        declared, expected,
        "the root's upward surface changed. A NEW export is forbidden unless it is one of \
         the three things this crate may expose; a departed one updates UPWARD_SURFACE in \
         the same commit"
    );
}

fn taji_manifests() -> Vec<PathBuf> {
    let root = repo_root();
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root.join("engine/crates")).expect("readable member dir") {
        let path = entry.expect("readable entry").path().join("Cargo.toml");
        if path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// The execution core is what makes a crate a composition root. Exactly one taji
/// manifest may declare it.
#[test]
fn taji_trading_is_the_only_crate_on_the_execution_core() {
    let declarers: Vec<PathBuf> = taji_manifests()
        .into_iter()
        .filter(|m| {
            dep_names(&std::fs::read_to_string(m).expect("readable manifest"))
                .iter()
                .any(|n| n == "stadium")
        })
        .collect();
    assert_eq!(
        declarers.len(),
        1,
        "exactly one taji crate may depend on `stadium` -- the composition root: {declarers:#?}"
    );
    assert!(
        declarers[0].ends_with(Path::new("taji-trading").join("Cargo.toml")),
        "{declarers:?}"
    );
}

/// The vendor contract's venue module, the one file outside `taji-trading`
/// that names a broker handle: `BoundArm` is what an arm hands the root.
const CONTRACT_MODULE: &str = "engine/crates/taji-plugin/src/vendor/venue.rs";

/// The claim `taji-trading` is named for: it is the only taji crate that HOLDS a
/// broker handle. Adapters implement `ExecutionOps`; holding one erased behind
/// an `Arc` is what a composition root does. Every crate under `engine/crates`
/// and `plugins` is scanned; the contract module only declares the handle's
/// type, and its exemption stays only while it does.
#[test]
fn no_other_taji_crate_holds_a_broker_handle() {
    let root = repo_root();
    let holds = |file: &Path| {
        let text = std::fs::read_to_string(file).expect("readable source");
        code_lines(&text).any(|l| l.contains("Arc<dyn ExecutionOps>"))
    };
    let mut found: Vec<String> = Vec::new();
    for dir in ["engine/crates", "plugins"] {
        for entry in std::fs::read_dir(root.join(dir)).expect("readable member dir") {
            let path = entry.expect("readable entry").path();
            if !path.join("src").is_dir() || path.ends_with("taji-trading") {
                continue;
            }
            for file in rust_sources(&path.join("src")) {
                if file != root.join(CONTRACT_MODULE) && holds(&file) {
                    found.push(file.display().to_string());
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "only the composition root may hold `Arc<dyn ExecutionOps>`: {found:#?}"
    );
    assert!(
        holds(&root.join(CONTRACT_MODULE)),
        "{CONTRACT_MODULE} no longer names the handle: drop its exemption"
    );
}

/// A vendor's own client type. The hub is the ONE place a bar is fetched over a
/// credential, so a crate above it naming one of these has a second resolver —
/// which is how the property gets lost, not by a re-export chain.
const VENDOR_CLIENTS: &[&str] = &[
    "AlpacaClient",
    "AlpacaHttpClient",
    "TsBars",
    "TsClient",
    "RhAgenticBars",
    "DatabentoClient",
    "WebClient",
];

#[test]
fn no_crate_outside_the_hub_names_a_vendor_client() {
    let root = repo_root();
    let mut found: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(root.join("engine/crates")).expect("readable member dir") {
        let path = entry.expect("readable entry").path();
        if !path.join("src").is_dir() || path.ends_with("taji-trading") {
            continue;
        }
        for file in rust_sources(&path.join("src")) {
            let text = std::fs::read_to_string(&file).expect("readable source");
            let lines: Vec<&str> = code_lines(&text).collect();
            for line in violations(&lines, VENDOR_CLIENTS) {
                found.push(format!("{}: {line}", file.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "only `taji_trading::hub` may name a vendor client -- every credential a bar is \
         fetched over is read there: {found:#?}"
    );
}

/// The guard on the guards. Both deny-lists pass when the crate is clean AND
/// when they name nothing a crate could plausibly add; those are
/// indistinguishable from a green. Running the same scanners over synthetic
/// sources that DO violate them closes that.
#[test]
fn the_deny_lists_still_catch_a_real_violation() {
    let leak = "\
//! Prose naming ExecutionOps must NOT trip this.
pub fn broker(&self) -> Arc<dyn ExecutionOps> { self.ops.clone() }
pub fn creds(&self) -> KeyPair { self.creds.clone() }
pub fn vault_id(&self) -> taji_secrets::ProviderId { todo!() }
pub(crate) fn hidden(&self) -> Arc<SimBroker> { self.sim.clone() }
";
    let public = violations(&public_items(leak), FORBIDDEN_IN_PUBLIC_SURFACE);
    assert_eq!(
        public.len(),
        3,
        "the public-surface list caught {public:#?}"
    );

    let writer = "let ids = self.journal.append_money(&events).await?;";
    let lines: Vec<&str> = code_lines(writer).collect();
    assert_eq!(violations(&lines, FORBIDDEN_IN_READ_MODEL).len(), 1);

    let vendor = "\
//! Prose naming DatabentoClient must NOT trip this.
use taji_alpaca::AlpacaClient;
let client = taji_databento::DatabentoClient::new(key);
let bars = TsBars::new(caller, tokens, limits);
";
    let lines: Vec<&str> = code_lines(vendor).collect();
    assert_eq!(
        violations(&lines, VENDOR_CLIENTS).len(),
        3,
        "the vendor-client list caught {:#?}",
        violations(&lines, VENDOR_CLIENTS)
    );
}

/// `FORBIDDEN_IN_PUBLIC_SURFACE` matches `taji_secrets::ProviderId` by path
/// because brokerage's `ProviderId` is legitimately public. That path match
/// only holds while no source in `src/` imports the vault's `ProviderId` bare.
#[test]
fn no_source_imports_vault_provider_id_bare() {
    let mut found: Vec<String> = Vec::new();
    for path in rust_sources(&crate_root().join("src")) {
        let text = std::fs::read_to_string(&path).expect("readable source");
        for line in code_lines(&text) {
            if line.starts_with("use ")
                && line.contains("taji_secrets")
                && (line.contains("ProviderId") || line.contains("::*"))
            {
                found.push(format!("{}: {line}", path.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "importing `taji_secrets::ProviderId` bare would let a `pub` item bypass \
         the path-qualified deny entry: {found:#?}"
    );
}
