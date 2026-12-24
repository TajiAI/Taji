//! The plugin registry: every plugin's contributions, built at boot, changed
//! after it only by [`Registry::seat`], [`Registry::unseat`] and
//! [`Registry::take_off`], and read per
//! request, so the wire, the tree, `GET /read/plugins`, the bridge's
//! derived tools and the skill's laid fragments all read one table. A plugin
//! is a crate on the one seam, `taji_plugin`; a binary composes it,
//! `Kernel::new().add(Mine::default).run()`. The kernel names one plugin
//! itself, `taji` (`crate::sessions`), which `Kernel::new` adds first.
//!
//! Entitlement is one check: a verb of a plugin whose `enabled()` is
//! `Err(reason)` answers `403 plugin_disabled {reason}`; its nodes still read.
//! A `{desk}` binding reaches a verb or node only for a Desk the kernel's list
//! holds ([`Registry::desk`]), whatever the plugin's kind.
//!
//! A process plugin (`taji_host`, tier 2) is one more row: `TAJI_PLUGINS`
//! names a directory of them, each admitted through the same checks as a
//! compiled-in plugin, plus its own ([`Registry::admit`]), or listed refused
//! with the sentence ([`Registry::refuse`]); never a boot error. One that
//! signs in links through the provider-named link sites by [`signs_in`].
//! Those shipped with this build ([`bundled_dir`]) boot after them
//! ([`Registry::bundle`]). One installed from the registry (`crate::install`) is seated.
//! A `[process] start = "boot"` plugin's process starts once the kernel runs,
//! with no call, and restarts while it stays seated ([`Registry::run`]); a
//! bundled one waits for your consent, given by hand in Taji's own window,
//! before it is seated at all ([`Registry::consent`]). Any other shipped with
//! this build, compiled in or bundled, `plugins.json` may record turned off:
//! the boot leaves it out ([`Registry::leave_out`]).

use crate::wire::Code;
use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::JoinHandle;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, ProviderId};
use taji_host::proxy::reaches;
use taji_plugin::{
    Answers, BoxFuture, Build, Call, Cx, DeskMove, Emit, Frame, Manifest, MarkDecl, NodeCtx,
    Plugin, Post, Puller, Refusal, Scope, Shape, SignInDecl, SignInKind, VerbDecl, bind,
};
use taji_trading::Env;
use taji_trading::fold::Fold;
use taji_trading::hub::Vendors;

use crate::data::{UserEvent, Wake};
use crate::wire::routes::{CORE, Gate, overlap};
use crate::wire::{Reply, Served, Spawn, awaited};

pub mod budget;
pub mod listing;
pub mod readiness;
pub(crate) mod records;
mod said;
pub mod shader;
pub use listing::{
    Origin, Plugin as Listed, PluginCard, PluginConsent, PluginDetails, PluginField, PluginKind,
    PluginLayer, PluginMark, PluginPane, PluginPaneKind, PluginProduct, PluginShot, PluginSidecar,
    PluginSource, PluginUi, PluginUpstreamRow, PluginVerb, PluginWrittenRow, Plugins,
};

/// The `reason` of a plugin you turned off.
pub(crate) const DISABLED: &str = "disabled";

/// A plugin's index in the registry, the address its events carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PluginId(pub usize);

/// One plugin event in flight: whatever the plugin posted, opaque to the kernel.
pub struct Event(pub Box<dyn Any + Send>);

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<plugin event>")
    }
}

/// `m`'s `[[products]]` as a `GET /read/plugins` row lists them: each
/// product's word, what a read takes and answers, and the spans its sources
/// read it at.
pub(crate) fn products(m: &Manifest) -> Vec<PluginProduct> {
    (m.products.iter())
        .map(|p| {
            let product = format!("{}.{}", m.id, p.name);
            let mut spans: Vec<&str> = (m.sources.iter())
                .flat_map(|s| s.reads.iter().flatten())
                .filter(|r| r.product == product)
                .map(|r| r.span.as_str())
                .collect();
            spans.sort_unstable();
            spans.dedup();
            PluginProduct {
                product,
                description: p.description.clone(),
                shape: p.shape,
                model: p.model.clone(),
                words: p.words.clone(),
                columns: p.columns.clone(),
                spans: spans.into_iter().map(String::from).collect(),
                figures: p.figures,
                piece_s: p.piece_s,
            }
        })
        .collect()
}

/// `m`'s `[[ui.layers]]`, each with its readiness against `world`.
pub(crate) fn layers_of(m: &Manifest, world: &readiness::World) -> Vec<PluginLayer> {
    (m.ui.iter().flat_map(|ui| &ui.layers))
        .map(|decl| PluginLayer {
            decl: decl.clone(),
            readiness: world.layer(m, decl),
            streams: world.streams(m, &decl.product),
        })
        .collect()
}

/// `m`'s `[[ui.panes]]` where its window half is compiled in (it lists no
/// `ui`), each with its props schema.
pub(crate) fn compiled_panes(m: &Manifest, ui: Option<&PluginUi>) -> Vec<PluginPaneKind> {
    if ui.is_some() {
        return Vec::new();
    }
    (m.ui.iter().flat_map(|ui| &ui.panes))
        .map(|decl| PluginPaneKind {
            kind: decl.kind.clone(),
            label: decl.label.clone(),
            props: crate::stock_panes::schema(&decl.kind),
        })
        .collect()
}

/// `panes`, `m`'s `[[ui.panes]]` as listed, each with its props schema and
/// its readiness against `world`.
pub(crate) fn panes_of(
    m: &Manifest,
    panes: Vec<PluginPane>,
    world: &readiness::World,
) -> Vec<PluginPane> {
    let decls = m.ui.iter().flat_map(|ui| &ui.panes);
    (panes.into_iter())
        .map(|pane| PluginPane {
            props: crate::stock_panes::schema(&pane.kind),
            readiness: (decls.clone())
                .find(|decl| decl.kind == pane.kind)
                .map_or_else(Vec::new, |decl| world.pane(m, decl)),
            ..pane
        })
        .collect()
}

/// One plugin added: its manifest, parsed once, the `Cx` its verbs get and
/// the parts of its `GET /read/plugins` row the registry settles at seating.
struct Added {
    plugin: Arc<dyn Plugin>,
    manifest: Manifest,
    cx: Cx,
    row: Origin,
    kind: PluginKind,
    mark_row: Option<PluginMark>,
    ui: Option<PluginUi>,
    /// Put by [`Registry::seat`], so `seat` may replace it and `unseat` remove it.
    seated: bool,
    /// Its package directory, kept for a manifest with `[ui]` or `[details]`:
    /// what `GET /plugin/<id>/…` serves ([`Registry::ui`], [`Registry::shot`]).
    code: Option<PathBuf>,
    /// The bytes of its manifest's `mark` file: `GET /plugin/<id>/mark`.
    mark: Option<Cow<'static, [u8]>>,
    /// A compiled-in plugin's launcher, whose rows its health hears.
    launcher: Option<Arc<taji_host::sidecar::Sidecars>>,
    /// Its pulled nodes' reads, kept until it says they moved.
    pulled: Arc<Mutex<Pulled>>,
}

/// A switchable plugin out of the registry ([`Tables::left`]): its manifest,
/// the bytes of its `mark` file and its row's `ui` key, so its row and
/// `GET /plugin/<id>/mark` read as its own while nothing of it is seated.
struct Left {
    manifest: Manifest,
    mark: Option<Cow<'static, [u8]>>,
    ui: Option<PluginUi>,
}

/// How many pulled reads a plugin's cache holds, the oldest dropped first.
const PULLED: usize = 64;

/// A pulled read's path and its query keys.
type PulledAt = (String, BTreeMap<String, String>);

/// A plugin's last [`PULLED`] pulled reads, oldest first, each kept until
/// the plugin frames `changed` at or above its path, or [`Frame::Cleared`].
#[derive(Default)]
struct Pulled {
    reads: VecDeque<(PulledAt, Value)>,
    /// The last [`PULLED`] drops' paths, oldest first, `None` every read.
    drops: VecDeque<Option<String>>,
    /// How many drops were ever made, so a pull knows which came after it.
    epoch: u64,
}

/// Whether a drop at `path` (`None` every path) covers a read at `at`.
fn drop_covers(path: Option<&str>, at: &str) -> bool {
    path.is_none_or(|path| {
        (at.strip_prefix(path)).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

impl Pulled {
    fn held(&self, at: &PulledAt) -> Option<Value> {
        (self.reads.iter()).find_map(|(held, value)| (held == at).then(|| value.clone()))
    }

    /// `value` read at `at` by a pull begun at `epoch` kept, unless a drop
    /// since covers `at` or more drops came than [`Pulled::drops`] holds.
    fn keep(&mut self, epoch: u64, at: PulledAt, value: Value) {
        let since = usize::try_from(self.epoch - epoch).unwrap_or(usize::MAX);
        let Some(first) = self.drops.len().checked_sub(since) else {
            return;
        };
        if (self.drops.range(first..)).any(|path| drop_covers(path.as_deref(), &at.0)) {
            return;
        }
        self.reads.retain(|(held, _)| *held != at);
        if self.reads.len() == PULLED {
            self.reads.pop_front();
        }
        self.reads.push_back((at, value));
    }

    /// Each read at or under `path` dropped; every read with `None`.
    fn drop_under(&mut self, path: Option<&str>) {
        self.epoch += 1;
        self.reads.retain(|((at, _), _)| !drop_covers(path, at));
        if self.drops.len() == PULLED {
            self.drops.pop_front();
        }
        self.drops.push_back(path.map(str::to_string));
    }
}

fn pulled(pulled: &Mutex<Pulled>) -> MutexGuard<'_, Pulled> {
    pulled.lock().unwrap_or_else(PoisonError::into_inner)
}

type Reader = Arc<dyn Fn(&NodeCtx) -> Option<Result<Value, Refusal>> + Send + Sync>;
type Line = Arc<dyn Fn(&NodeCtx) -> Option<String> + Send + Sync>;
type ReadKeys = Arc<dyn Fn(&NodeCtx) -> Option<serde_json::Map<String, Value>> + Send + Sync>;

struct Verb {
    plugin: usize,
    decl: VerbDecl,
    handler: Arc<dyn taji_plugin::Verb>,
}

/// How a node reads: now, on the asking thread, or pulled per request off
/// the kernel's thread ([`taji_plugin::Build::pull`]).
#[derive(Clone)]
enum Read {
    Now(Reader),
    Pulled(Puller),
}

/// A plugin node's read ([`Registry::read`]): answered, or a pull to await
/// off the kernel's thread.
pub enum NodeRead {
    Ready(Result<Value, Reply>),
    Pulled(BoxFuture<'static, Result<Value, Reply>>),
}

struct Node {
    plugin: usize,
    path: String,
    read: Read,
    describe: String,
    line: Option<Line>,
}

struct Field {
    plugin: usize,
    node: String,
    keys: Vec<&'static str>,
    read: ReadKeys,
}

/// What a request reads, behind the registry's one lock. No plugin closure
/// runs while it is held: one that read the registry again would wait behind
/// a writer waiting on it.
#[derive(Default)]
struct Tables {
    /// By [`PluginId`]: a slot `unseat` vacates stays `None`, so no index is
    /// reused and an event a gone plugin posted reaches no other.
    plugins: Vec<Option<Added>>,
    verbs: Vec<Verb>,
    nodes: Vec<Node>,
    fields: Vec<Field>,
    skill: Vec<(usize, String, Cow<'static, str>)>,
    /// Each native indicator definition, by the plugin that registered it.
    indicators: Vec<(usize, &'static taji_plugin::indicators::defs::Def)>,
    /// Each script indicator, compiled, by the plugin that registered it.
    scripts: Vec<(usize, taji_indicators_host::customs::Version)>,
    workers: Vec<JoinHandle<()>>,
    /// Plugins refused at boot, each a row `enabled: false` of its source.
    refused: Vec<(Manifest, String, PluginSource)>,
    /// Each `TAJI_PLUGINS` directory whose manifest does not parse, and why: a
    /// refused row under its folder's name, which holds no id ([`Registry::boots`]).
    unread: Vec<(Manifest, String)>,
    /// Each bundled plugin whose grant is widened, by its id: seated once
    /// you consent to it, a row `reason: "consent"` while not.
    consents: BTreeMap<String, Bundled>,
    /// Each switchable plugin out of the registry, by its id: left out by
    /// this launch, or a bundled one taken off since ([`Registry::take_off`]);
    /// a row `reason: "disabled"`.
    left: BTreeMap<String, Left>,
    /// Every process plugin's process by its plugin's id, stopped at quit.
    processes: BTreeMap<String, taji_host::Process>,
    /// Each held `[process] start = "boot"` process's seat by its plugin's
    /// id ([`Registry::run`]): dropped at its unseat, nothing restarts it.
    holds: BTreeMap<String, Arc<()>>,
    /// Each host a compiled-in venue's arm or link reaches, in either env,
    /// with the venue's id: no other plugin names one.
    venue_hosts: Vec<(String, &'static str)>,
    /// Each local endpoint a compiled-in venue's link declares, in either
    /// env, with the venue's id: no process plugin names one.
    venue_endpoints: Vec<(SocketAddr, &'static str)>,
    /// Each compiled-in messaging channel's arm ([`taji_plugin::Build::channel`]).
    channels: Vec<Arc<dyn taji_plugin::channel::Channel>>,
    /// Each compiled-in voice provider's arm ([`taji_plugin::Build::voice`]).
    voices: Vec<Arc<dyn taji_plugin::voice::Voice>>,
    /// The one compiled-in remote-access arm ([`taji_plugin::Build::remote`]).
    remote: Option<Arc<dyn taji_plugin::remote::Remote>>,
    /// What each plugin pushed: fields, search texts, busy items.
    said: said::Said,
    /// Each plugin's last `record`, by its id, as its [`RECORD`] file holds it:
    /// kept past its process's exit and the kernel's, gone with its state dir.
    records: BTreeMap<String, Vec<taji_brokerage::Subject>>,
}

/// The file in a plugin's `<state dir>/plugins/<id>/` holding its last `record`.
const RECORD: &str = "record.json";

/// A plugin shipped with this build whose grant is widened
/// ([`crate::install::widened`]): what you consent to before it runs, its
/// package directory, and how it is loaded idle to seat.
struct Bundled {
    manifest: Manifest,
    code: PathBuf,
    consent: crate::install::Consent,
    /// What the boot loaded, until its first seat takes it.
    hosted: Option<taji_host::Hosted>,
    /// Loads it anew, for each later seat: a process once stopped starts no more.
    load: Arc<dyn Fn() -> Result<taji_host::Hosted, String> + Send + Sync>,
}

/// A [`Bundled`] plugin loaded idle to seat on your consent
/// ([`Registry::consented`]): its package directory, and the consent to
/// what was loaded.
pub(crate) struct Consented {
    pub(crate) hosted: taji_host::Hosted,
    pub(crate) code: PathBuf,
    pub(crate) consent: crate::install::Consent,
}

/// `hosted`, a refused refresh of whose login forgets it in the hub's table.
fn forgets(hosted: &taji_host::Hosted) {
    let id = hosted.manifest().id;
    hosted.forget_with(move || {
        crate::entitlements::vault::egress().forget(&id, &id);
    });
}

/// The directory of plugins shipped with this build: `TAJI_BUNDLED` (set
/// but empty: none), else the package's `plugins/` beside the kernel's `bin/`.
#[must_use]
pub fn bundled_dir() -> Option<PathBuf> {
    match std::env::var_os("TAJI_BUNDLED") {
        Some(dir) if dir.is_empty() => None,
        Some(dir) => Some(dir.into()),
        None => crate::paths::packaged("plugins").filter(|dir| dir.is_dir()),
    }
}

/// Whether `a` and `b` name one directory, through links.
fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// Each directory in `dir` holding a `taji-plugin.toml`, in name order, with
/// its manifest or why it does not parse.
fn packages(dir: &Path) -> Vec<(PathBuf, Result<Manifest, String>)> {
    let mut dirs: Vec<PathBuf> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.join("taji-plugin.toml").is_file())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|code| {
            let path = code.join("taji-plugin.toml");
            let m = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| Manifest::try_parse(&text))
                .map_err(|e| format!("{}: {e}", path.display()));
            (code, m)
        })
        .collect()
}

/// Every plugin's contributions, built at boot and changed after it only by
/// [`Registry::seat`], [`Registry::unseat`] and [`Registry::take_off`]; read
/// per request.
pub struct Registry {
    tables: RwLock<Tables>,
    /// The sources' Python workers, stopped at quit.
    python: Option<Arc<crate::python::Workers>>,
    /// Held verbs dispatched whose [`UserEvent::HeldAnswered`] the loop has
    /// not served: one runs at a time.
    running: AtomicUsize,
    /// The loop's, which each held verb's [`Answered`] and every run-time
    /// [`UserEvent::PluginsMoved`] and [`UserEvent::ReadinessMoved`] posts to.
    wake: Option<Wake>,
    /// The built-in sources and arms and every plugin's: what each hub the
    /// kernel boots holds.
    vendors: Vendors,
    /// The ids a write's check runs on, whose products' readiness reads
    /// `checking` ([`crate::written::Checking`]).
    checks: std::sync::Mutex<BTreeMap<String, u32>>,
    /// Each id the package's own `plugins/` holds, with its directory there
    /// and its claims ([`Self::reserve`]).
    reserved: BTreeMap<String, (PathBuf, Vec<String>)>,
    /// The state dir a compiled-in plugin's `[[sidecars]]` rows run under
    /// ([`taji_host::sidecar::compiled`]); `None` hands it no launcher.
    state_dir: Option<PathBuf>,
    /// The runtime a `[process] start = "boot"` process starts on, from
    /// [`Self::run`].
    booted: std::sync::OnceLock<tokio::runtime::Handle>,
    /// The id of each Desk the kernel's list holds, directory or not: a
    /// `{desk}` binding outside it reaches no plugin ([`Self::desk`],
    /// [`Self::seed`]); a process's hello lists it ([`Self::listed`]).
    desks: Arc<RwLock<BTreeSet<String>>>,
    /// The ids `<state dir>/plugins.json` records turned off
    /// ([`crate::install::off`]), read by [`Self::new`]: each a plugin
    /// [`Self::add`] or [`Self::bundle`] leaves out ([`Self::leave_out`]).
    off: BTreeSet<String>,
    /// Each plugin shipped with this build that `plugins/disable` turns
    /// off, by id: a compiled-in one's `None` (the kernel's own, `taji`,
    /// aside), a bundled package's its directory (one waiting for your
    /// consent aside).
    switchable: BTreeMap<String, Option<PathBuf>>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            desks: Arc::default(),
            tables: RwLock::default(),
            python: None,
            running: AtomicUsize::new(0),
            wake: None,
            vendors: Vendors::builtin(),
            checks: std::sync::Mutex::default(),
            reserved: BTreeMap::new(),
            state_dir: None,
            booted: std::sync::OnceLock::new(),
            off: BTreeSet::new(),
            switchable: BTreeMap::new(),
        }
    }
}

/// Posts [`UserEvent::HeldAnswered`] when a held verb's work ends: returned,
/// panicked, or dropped unpolled, so none stalls the held queue.
struct Answered(Option<Wake>);

impl Drop for Answered {
    fn drop(&mut self) {
        if let Some(wake) = &self.0 {
            let _ = wake.send_event(UserEvent::HeldAnswered);
        }
    }
}

/// The root's own keys and the desk tree's tails: a claim on one of these is
/// a collision with the core. Hand-kept, but `no_plugin_claims_what_the_wire_serves`
/// fails on any word the wire's route table names that is missing here.
const CORE_ROOT: &[&str] = &[
    "active",
    "desks",
    "desk",
    "ui",
    "link",
    "data",
    "trading",
    "agent",
    "approvals",
    "strategies",
    "version",
    "update",
    "busy",
    "clock",
    "catalog",
    "routes",
    "openapi",
    "calendar",
    "options",
    "report",
    "plugins",
    "app",
    "channels",
    "voice",
    "remote",
    "flow",
    "flows",
    "events",
    "fetch",
    "get",
    "held",
    "reports",
    "venue",
    "ws",
    "seasonals",
    "plugin",
    "playbooks",
    "recorder",
];
const CORE_DESK: &[&str] = &[
    "meta",
    "layout",
    "layouts",
    "notes",
    "series",
    "watches",
    "watchlist",
    "symbol_notes",
    "instructions",
    "documents",
    "indicators",
    "undo",
    "chart",
    "budget",
    "delete",
    "drawings",
    "rename",
    "switch",
    "write",
    "studies",
    "tables",
    "playbooks",
    "badge",
    "recipe",
    "takeaway",
    "instruments",
];

/// The core nouns a longer claim may enter, each with the words the kernel
/// serves under it; every other core noun is the kernel's whole.
const CORE_UNDER: &[(&str, &[&str])] = &[(
    "link",
    &[
        "vault",
        "venues",
        "venue",
        "accounts",
        "account",
        "data",
        "linking",
        "last",
        "rate_limits",
        "prefer",
        "forms",
        "plugin",
    ],
)];

/// Whether the kernel serves what `claim` names: a core noun itself, or a
/// path under one that is not open to a plugin or whose next word it serves.
fn core_serves(claim: &str) -> bool {
    let mut words = claim.split('/');
    let noun = words.next().unwrap_or(claim);
    if !(CORE_ROOT.contains(&noun) || CORE_DESK.contains(&noun)) {
        return false;
    }
    let Some(next) = words.next() else {
        return true;
    };
    CORE_UNDER
        .iter()
        .find(|(n, _)| *n == noun)
        .is_none_or(|(_, served)| served.contains(&next))
}

/// Whether one path is the other's leading segments.
fn nests(a: &str, b: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split('/').collect(), b.split('/').collect());
    a.iter().zip(&b).all(|(x, y)| x == y)
}

/// Whether `route` (`desk/{desk}/<tail>` by its tail) lies under `claim`.
fn under(claim: &str, route: &str) -> bool {
    let tail = route.strip_prefix("desk/{desk}/").unwrap_or(route);
    claim.split('/').count() <= tail.split('/').count() && nests(claim, tail)
}

/// A read's path and its query keys, percent-decoded, the first of a repeated
/// key kept and an empty value an absent one.
fn query_keys(path: &str) -> (&str, HashMap<String, String>) {
    let (path, query) = crate::tree::split_query(path);
    let mut keys = HashMap::new();
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        if !value.is_empty() {
            keys.entry(taji_trading::unescape(key))
                .or_insert_with(|| taji_trading::unescape(value));
        }
    }
    (path, keys)
}

/// Each admitted process plugin that signs in, by its id: one table for the
/// process, as the hub's registered providers are.
static SIGNS_IN: RwLock<BTreeMap<String, SignInDecl>> = RwLock::new(BTreeMap::new());

/// How `provider` signs in: its admitted plugin's `[sign_in]`; `None` for
/// any other.
#[must_use]
pub fn signs_in(provider: ProviderId) -> Option<SignInKind> {
    sign_in(provider).map(|decl| decl.kind)
}

/// `provider`'s `[sign_in]`, as [`signs_in`] finds it.
#[must_use]
pub fn sign_in(provider: ProviderId) -> Option<SignInDecl> {
    let held = SIGNS_IN.read().unwrap_or_else(PoisonError::into_inner);
    held.get(provider.wire()).cloned()
}

/// Each seated plugin's products' typed query words, by product
/// (`<id>.<name>`): what a script's `data.product` entry is held to.
static PRODUCT_WORDS: RwLock<BTreeMap<String, Vec<taji_plugin::Word>>> =
    RwLock::new(BTreeMap::new());

/// `product`'s typed words, `None` for a product no seated plugin declares.
pub(crate) fn product_words(product: &str) -> Option<Vec<taji_plugin::Word>> {
    let held = PRODUCT_WORDS.read().unwrap_or_else(PoisonError::into_inner);
    held.get(product).cloned()
}

/// A shape's fold, the columns declaring `fold = "sum"`, and the `figures` it declares.
type Folded = (Fold, Arc<[String]>, Option<taji_plugin::Figures>);

/// Each seated plugin's products with a `shape` (`<id>.<name>`), stored or not, by how a
/// folded read folds them.
static FOLDS: RwLock<BTreeMap<String, Folded>> = RwLock::new(BTreeMap::new());

/// How a folded read folds `product`'s rows, the columns it sums and the figures it fills: a
/// seated plugin's product with a `shape`, else `None`.
pub(crate) fn fold_of(product: &str) -> Option<Folded> {
    let held = FOLDS.read().unwrap_or_else(PoisonError::into_inner);
    held.get(product).cloned()
}

/// Each seated plugin's products declaring `store = true` (`<id>.<name>`).
static STORED: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

/// Whether a seated plugin declares `product` `store = true`.
pub(crate) fn stored(product: &str) -> bool {
    (STORED.read().unwrap_or_else(PoisonError::into_inner)).contains(product)
}

/// Plugin `id`'s products' words, folds and stores, `manifest`'s (`None`, none).
pub(crate) fn set_product_words(id: &str, manifest: Option<&Manifest>) {
    let mut held = PRODUCT_WORDS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let mut folds = FOLDS.write().unwrap_or_else(PoisonError::into_inner);
    let mut stored = STORED.write().unwrap_or_else(PoisonError::into_inner);
    let of_id = |product: &str| product.split_once('.').is_some_and(|(of, _)| of == id);
    held.retain(|product, _| !of_id(product));
    folds.retain(|product, _| !of_id(product));
    stored.retain(|product| !of_id(product));
    for p in manifest.iter().flat_map(|m| &m.products) {
        let product = format!("{id}.{}", p.name);
        if p.store {
            stored.insert(product.clone());
        }
        if let Some(shape) = p.shape {
            let sum = (p.columns.iter())
                .filter(|c| c.fold == Some(taji_plugin::ColumnFold::Sum))
                .map(|c| c.name.clone())
                .collect();
            folds.insert(product.clone(), (fold_by(shape), sum, p.figures));
        }
        held.insert(product, p.words.clone());
    }
}

/// The fold a `shape` takes.
fn fold_by(shape: Shape) -> Fold {
    match shape {
        Shape::Cells => Fold::Cells,
        Shape::Values | Shape::Profile => Fold::Last,
        Shape::Marks => Fold::Sum,
    }
}

#[cfg(test)]
pub(crate) fn declare_fold(product: &str, fold: Fold, sum: &[&str]) {
    let sum = sum.iter().map(|&c| c.to_owned()).collect();
    (FOLDS.write().unwrap_or_else(PoisonError::into_inner))
        .insert(product.into(), (fold, sum, None));
}

#[cfg(test)]
pub(crate) fn declare_stored(product: &str, store: bool) {
    let mut stored = STORED.write().unwrap_or_else(PoisonError::into_inner);
    if store {
        stored.insert(product.into());
    } else {
        stored.remove(product);
    }
}

#[cfg(test)]
pub(crate) fn declare_product_words(product: &str, words: Vec<taji_plugin::Word>) {
    (PRODUCT_WORDS
        .write()
        .unwrap_or_else(PoisonError::into_inner))
    .insert(product.into(), words);
}

/// Whether `id` is a provider's the build names, `synthetic` or `composite`: no process
/// source takes it.
fn first_party_provider(id: &str) -> bool {
    taji_trading::hub::ties::build().names(id)
        || [ProviderId::SYNTHETIC, ProviderId::COMPOSITE]
            .iter()
            .any(|kernel| kernel.wire() == id)
}

/// Whether `id` is a [`first_party_provider`]'s, a venue's word, or a
/// venue's key record's, which no process plugin takes: a plugin keeps its
/// link and its source under its id.
pub(crate) fn first_party(id: &str) -> bool {
    first_party_provider(id)
        || (crate::entitlements::link::venues().into_iter()).any(|venue| {
            venue.wire() == id
                || [Env::Paper, Env::Live]
                    .into_iter()
                    .any(|env| taji_trading::config::key_record(env, venue) == Some(id))
        })
}

/// The manifest of the directory `dir` whose own does not parse: its name, and
/// nothing declared.
fn unread(dir: String) -> Manifest {
    Manifest {
        id: dir.clone(),
        name: dir,
        version: String::new(),
        claims: Vec::new(),
        ..Manifest::parse("id = \"unread\"\nname = \"unread\"\nversion = \"0.0.0\"")
    }
}

/// A process source under a first-party provider's id, refused.
fn taken_source(m: &Manifest) -> Result<(), String> {
    match m.sources.iter().find(|s| first_party_provider(&s.id)) {
        Some(source) => Err(format!(
            "source {}: a process source may not take a first-party provider's id",
            source.id
        )),
        None => Ok(()),
    }
}

/// Each `[grants] reads` word a data product: a core product's
/// ([`DataProduct::ALL`]), `calc`, which reads nothing itself, or a plugin's
/// `<id>.<name>`, so no grant reaches an account read such as `positions`.
pub(crate) fn granted(m: &Manifest) -> Result<(), String> {
    let product = |read: &str| {
        read == crate::wire::sums::CALC
            || DataProduct::ALL.iter().any(|p| p.wire() == read)
            || read
                .split_once('.')
                .is_some_and(|(id, name)| !id.is_empty() && !name.is_empty() && !name.contains('.'))
    };
    match m.grants.reads.iter().find(|read| !product(read)) {
        Some(read) => Err(format!(
            "grants: reads `{read}` is no data product: a core product's word or a plugin's `<id>.<name>`"
        )),
        None => Ok(()),
    }
}

/// Each `[grants] reads` word one of `m`'s needs names, word for word as the
/// host's `granted` matches a read (Data5): a `needs` row's `product`, an
/// optional one's too, a pane's `/get/<word>` route or a layer's `product`;
/// a product its own `[[sources]]` read needs none. A manifest with no
/// `[[products]]`, `[[kernel.indicators]]`, `[[ui.panes]]` or `[[ui.layers]]`
/// row could state no need: its grant is its statement. One with no
/// `[process]`, a written pane alone, has no process to read: the window
/// holds its frame to its grant (P5).
fn needed(m: &Manifest) -> Result<(), String> {
    if m.process.is_none() {
        return Ok(());
    }
    let panes = m.ui.iter().flat_map(|ui| &ui.panes);
    let layers = m.ui.iter().flat_map(|ui| &ui.layers);
    let carries = !m.products.is_empty()
        || !m.indicators.is_empty()
        || panes.clone().next().is_some()
        || layers.clone().next().is_some();
    if !carries {
        return Ok(());
    }
    let named: Vec<&str> = (m.products.iter().flat_map(|p| &p.needs))
        .chain(m.indicators.iter().flat_map(|i| &i.needs))
        .map(|need| need.product.as_str())
        .chain((panes.flat_map(|p| &p.reads)).filter_map(|route| route.strip_prefix("/get/")))
        .chain(layers.map(|l| l.product.as_str()))
        .chain(
            (m.sources.iter().flat_map(|s| s.reads.iter().flatten())).map(|r| r.product.as_str()),
        )
        .collect();
    match m
        .grants
        .reads
        .iter()
        .find(|read| !named.contains(&read.as_str()))
    {
        Some(read) => Err(format!(
            "grants: reads `{read}`, which no need names: state a need for it, a `needs` row of the [[products]] or [[kernel.indicators]] row that reads it, a [[ui.panes]] `reads` route `/get/{read}` or a [[ui.layers]] `product`, or drop it from [grants] reads"
        )),
        None => Ok(()),
    }
}

/// What a process plugin's manifest must hold beyond a compiled-in one's and its `taji` range.
pub(crate) fn process_admits(m: &Manifest) -> Result<(), String> {
    taken_source(m)?;
    granted(m)?;
    needed(m)?;
    if first_party(&m.id) {
        return Err("its id is a first-party record's name".into());
    }
    let own = |source: &str| {
        source == m.id
            || (source.strip_prefix(m.id.as_str()))
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|word| !word.is_empty())
    };
    if let Some(source) = m.sources.iter().find(|s| !own(&s.id)) {
        return Err(format!(
            "source {}: a source id is its plugin's id, `{}`, or `{}-<word>`",
            source.id, m.id, m.id
        ));
    }
    let table_target = (m.link.iter())
        .flat_map(|l| l.steps.iter().map(move |s| (l, s)))
        .find(|(_, s)| (s.open.as_ref()).is_some_and(|to| !to.starts_with("https://")));
    if let Some((l, s)) = table_target {
        return Err(format!(
            "[[link]] `{}`: step `{}` opens `{}`; a process plugin's step opens https:// only",
            l.form,
            s.id,
            s.open.as_deref().unwrap_or_default()
        ));
    }
    match (m.indicators.iter()).find(|i| i.source.is_none()) {
        Some(i) => Err(format!(
            "unsupported in a process plugin: the native indicator `{}`: a process plugin's [[kernel.indicators]] row ships a script as `source`",
            i.name
        )),
        None => Ok(()),
    }
}

/// A plugin's refusal, a verb's or a node's, as the wire answers it: its own
/// status and code, which no [`Code`] holds, marked by `plugin`.
fn refused(r: Refusal, plugin: &str) -> Reply {
    Reply::of(
        r.status,
        &crate::wire::answers::PluginRefusal {
            error: r.error,
            reason: r.reason,
            plugin: plugin.to_string(),
        },
    )
}

/// Whether plugin `id` is one your agent wrote.
fn written(t: &Tables, id: PluginId) -> bool {
    (t.plugins.get(id.0).and_then(Option::as_ref))
        .is_some_and(|p| p.row.source == PluginSource::Written)
}

/// A push of plugin `id`'s refused for `why`, logged the first time.
fn dropped(t: &mut Tables, id: PluginId, why: &'static str, what: &str) {
    let Some(p) = t.plugins.get(id.0).and_then(Option::as_ref) else {
        return;
    };
    let plugin = p.manifest.id.clone();
    if t.said.first(id.0, why) {
        log::warn!("plugin {plugin}: {why} dropped: {what}");
    }
}

/// The lock's guards; a panic under one poisons nothing a reader cannot use.
fn read(tables: &RwLock<Tables>) -> RwLockReadGuard<'_, Tables> {
    tables.read().unwrap_or_else(PoisonError::into_inner)
}

fn write(tables: &RwLock<Tables>) -> RwLockWriteGuard<'_, Tables> {
    tables.write().unwrap_or_else(PoisonError::into_inner)
}

/// Slot `i`'s plugin as the catalog names it, enabled while it is.
fn owner(t: &Tables, i: usize) -> taji_indicators_host::Owner {
    let added = t.plugins[i]
        .as_ref()
        .expect("`vacate` takes its indicators");
    let plugin = added.plugin.clone();
    taji_indicators_host::Owner {
        plugin: added.manifest.id.as_str().into(),
        version: added.manifest.version.as_str().into(),
        enabled: Arc::new(move || plugin.enabled()),
    }
}

impl Tables {
    /// Every plugin in place, with its index.
    fn added(&self) -> impl Iterator<Item = (usize, &Added)> {
        (self.plugins.iter().enumerate()).filter_map(|(i, p)| Some((i, p.as_ref()?)))
    }

    /// `register`'s checks of `manifest`, whose package directory is `code`,
    /// against every plugin but the one `seat` put under its id, which a
    /// `seated` one replaces: that one's index.
    fn admits(
        &self,
        manifest: &Manifest,
        code: Option<&Path>,
        seated: bool,
    ) -> Result<Option<usize>, String> {
        // A core row wins any overlap in `admits`, so such a verb could
        // never be called; refused first, before any claim is weighed.
        for verb in &manifest.verbs {
            if let Some(core) = CORE.iter().find(|row| overlap(&verb.route, row.route)) {
                return Err(format!(
                    "plugin {}: route `{}` can bind the core verb `{}`",
                    manifest.id, verb.route, core.route
                ));
            }
        }
        let replaced = match self.added().find(|(_, p)| p.manifest.id == manifest.id) {
            Some((i, p)) if seated && p.seated => Some(i),
            Some(_) => {
                let held = self.processes.get(&manifest.id).map(|held| held.code());
                let by = held.zip(code).map_or(String::new(), |(held, code)| {
                    format!(", by {} and {}", held.display(), code.display())
                });
                return Err(format!("plugin {}: added twice{by}", manifest.id));
            }
            None => None,
        };
        let others = || {
            (self.added())
                .filter(move |(i, _)| Some(*i) != replaced)
                .map(|(_, p)| &p.manifest)
        };
        for claim in &manifest.claims {
            if core_serves(claim) {
                return Err(format!(
                    "plugin {}: claims `{claim}`, which the kernel serves",
                    manifest.id
                ));
            }
            if let Some(other) = others().find(|m| m.claims.iter().any(|held| nests(held, claim))) {
                return Err(format!(
                    "plugin {}: claims `{claim}`, which plugin {} holds",
                    manifest.id, other.id
                ));
            }
        }
        let named = (manifest.grants.net.hosts.iter())
            .chain(manifest.sign_in.iter().flat_map(|s| &s.hosts));
        for entry in named {
            if let Some((host, venue)) = self.venue_hosts.iter().find(|(h, _)| covers(entry, h)) {
                return Err(format!(
                    "plugin {}: `{entry}` names {host}, a host of the venue {venue}, which only the venue reaches",
                    manifest.id
                ));
            }
            let literal = entry.parse::<SocketAddr>().ok();
            let reached = (self.venue_endpoints.iter())
                .find(|(at, _)| literal.is_some_and(|to| reaches(to, *at)));
            if let Some((_, venue)) = reached {
                return Err(format!(
                    "plugin {}: `{entry}` is where the venue {venue} takes orders, which no plugin reaches",
                    manifest.id
                ));
            }
        }
        if let Some(why) = crate::entitlements::forms::refused(manifest, others()) {
            return Err(format!("plugin {}: {why}", manifest.id));
        }
        let mut held: Vec<&str> = (others().flat_map(|m| &m.indicators))
            .map(|i| i.name.as_str())
            .collect();
        for name in manifest.indicators.iter().map(|i| i.name.as_str()) {
            if held.contains(&name) {
                return Err(format!(
                    "plugin {}: indicator {name} is registered twice",
                    manifest.id
                ));
            }
            held.push(name);
        }
        let mut keys: Vec<(&str, &str)> = (others().flat_map(|m| &m.fields))
            .map(|f| (f.node.as_str(), f.key.as_str()))
            .collect();
        for f in &manifest.fields {
            if !(f.node.is_empty() || f.node == "desk/{desk}") {
                return Err(format!(
                    "plugin {}: field node `{}` is neither \"\" (the root) nor `desk/{{desk}}` (a Desk's summary)",
                    manifest.id, f.node
                ));
            }
            taji_plugin::field_key(&manifest.claims, &f.key)
                .map_err(|why| format!("plugin {}: {why}", manifest.id))?;
            if keys.contains(&(f.node.as_str(), f.key.as_str())) {
                return Err(format!(
                    "plugin {}: field key `{}` of node `{}` is registered twice",
                    manifest.id, f.key, f.node
                ));
            }
            keys.push((f.node.as_str(), f.key.as_str()));
        }
        Ok(replaced)
    }

    /// Takes slot `i`'s plugin out, with every row it put in and its process.
    fn vacate(&mut self, i: usize) -> Option<taji_host::Process> {
        let gone = self.plugins.get_mut(i)?.take()?;
        self.verbs.retain(|v| v.plugin != i);
        self.nodes.retain(|n| n.plugin != i);
        self.fields.retain(|f| f.plugin != i);
        self.skill.retain(|(plugin, ..)| *plugin != i);
        self.indicators.retain(|(plugin, _)| *plugin != i);
        self.scripts.retain(|(plugin, _)| *plugin != i);
        self.said.vacate(i);
        self.holds.remove(&gone.manifest.id);
        self.processes.remove(&gone.manifest.id)
    }

    /// Plugin `i` as an answer names it, where it runs as a process.
    fn process_plugin(&self, i: usize) -> Option<Served> {
        let added = self.plugins.get(i)?.as_ref()?;
        added.manifest.process.as_ref()?;
        Some(Served::Plugin {
            id: added.manifest.id.clone(),
            shipped: added.row.source == PluginSource::Build,
        })
    }

    /// The node a plugin holds at `path` (query and all) and what it sees.
    fn node(&self, path: &str) -> Option<(&Node, NodeCtx)> {
        let (path, query) = query_keys(path);
        let (node, bindings) = self
            .nodes
            .iter()
            .find_map(|n| bind(&n.path, path).map(|bindings| (n, bindings)))?;
        Some((node, NodeCtx { bindings, query }))
    }
}

/// A host entry's host, lowercased, without its port or brackets.
fn host_of(entry: &str) -> String {
    if let Ok(addr) = entry.parse::<std::net::SocketAddr>() {
        return addr.ip().to_string();
    }
    (entry.rsplit_once(':').map_or(entry, |(host, _)| host)).to_ascii_lowercase()
}

/// Refuses each Gateway a link sealed, `(host:port, venue)`, at every process
/// plugin's CONNECT, at each address its host resolves to.
pub(crate) fn fence(sealed: &[(String, taji_types::Venue)]) {
    use std::net::ToSocketAddrs as _;
    for (at, venue) in sealed {
        match at.to_socket_addrs() {
            Ok(addrs) => {
                addrs.for_each(|addr| taji_host::proxy::venue_endpoint(addr, venue.wire()))
            }
            Err(e) => log::warn!(
                "the {} Gateway {at} did not resolve, so is not fenced from plugins: {e}",
                venue.wire()
            ),
        }
    }
}

/// Whether the host entry `entry` reaches `host`: the same host on any port,
/// or `*.<suffix>` with `host` under it.
fn covers(entry: &str, host: &str) -> bool {
    let (entry, host) = (host_of(entry), host_of(host));
    match entry.strip_prefix("*.") {
        Some(suffix) => (host.strip_suffix(suffix)).is_some_and(|head| head.ends_with('.')),
        None => entry == host,
    }
}

/// `GET /read/plugins` row's `mark` key: where the window loads it and its
/// declared `optical` scale; `null` without a `mark`.
pub(crate) fn mark_row(m: &Manifest) -> Option<PluginMark> {
    m.mark.as_ref().map(|mark| {
        // The scale as written: an `f32` widened to JSON would read 1.100000023841858.
        let optical = mark
            .optical
            .and_then(|o| o.to_string().parse::<serde_json::Number>().ok());
        PluginMark {
            src: format!("/plugin/{}/mark", m.id),
            optical,
        }
    })
}

/// `GET /read/plugins` row's `details` key: its `[details]` text and, where
/// `served` (a seated plugin with a package directory), each shot's
/// `GET /plugin/<id>/shot/<n>` path; `null` without the table.
pub(crate) fn details_row(m: &Manifest, served: bool) -> Option<PluginDetails> {
    m.details.as_ref().map(|details| PluginDetails {
        text: details.text.clone(),
        shots: (details.shots.iter().enumerate())
            .filter(|_| served)
            .map(|(n, shot)| PluginShot {
                src: format!("/plugin/{}/shot/{n}", m.id),
                caption: shot.caption.clone(),
            })
            .collect(),
    })
}

/// A `[ui]` manifest held to its package directory `code` (`None`, a
/// compiled-in plugin, whose window half the window compiles in and whose
/// `[ui]` holds pane kinds alone), and the `GET /read/plugins` row's `ui` key
/// it admits; `None` without `[ui]` or a package directory, or when `[ui]`
/// holds layers alone, which the window draws with no frame.
fn framed(m: &Manifest, code: Option<&Path>) -> Result<Option<PluginUi>, String> {
    let Some(ui) = &m.ui else {
        return Ok(None);
    };
    let Some(code) = code else {
        let bare = ui.items.is_empty()
            && (ui.panes.iter()).all(|p| p.icon.is_none() && p.reads.is_empty());
        return match bare {
            true => Ok(None),
            false => Err("a compiled-in plugin's [ui] holds pane kinds alone, `kind` and `label`: the rest is compiled into the window".into()),
        };
    };
    layers(m, ui, code)?;
    if ui.panes.is_empty() && ui.items.is_empty() {
        return Ok(None);
    }
    // A transformed pane's entry wins where a package made by hand holds both, as `plugin_ui::page` does.
    let entry = [".pane/plugin.js", "ui/index.js"]
        .into_iter()
        .find(|file| code.join(file).is_file())
        .unwrap_or("ui/index.js");
    if let Some(file) = std::iter::once(entry)
        .chain(ui.icons())
        .find(|file| !code.join(file).is_file())
    {
        return Err(format!(
            "its [ui] is declared and {file} is missing: bun run ui/pack.ts {}",
            code.display()
        ));
    }
    let at = format!("/plugin/{}", m.id);
    Ok(Some(PluginUi {
        frame: format!("{at}/frame"),
        name: m.name.clone(),
        panes: (ui.panes.iter())
            .map(|p| PluginPane {
                kind: p.kind.clone(),
                label: p.label.clone(),
                icon: p.icon.as_ref().map(|icon| format!("{at}/{icon}")),
                page: p.page,
                props: None,
                readiness: Vec::new(),
            })
            .collect(),
        items: ui.items.clone(),
        reads: m.ui_reads(),
        trades: ui.trades,
    }))
}

/// Each layer of `ui` held to the files of its package `code`: a custom
/// renderer's `ui/<name>.js` is there, and a shader's source passes
/// [`shader::module`].
fn layers(m: &Manifest, ui: &taji_plugin::UiDecl, code: &Path) -> Result<(), String> {
    for layer in &ui.layers {
        if !layer.renderer.starts_with("taji.") && !code.join(&layer.renderer).is_file() {
            return Err(format!(
                "its layer `{}` names {}, which is missing: bun run ui/pack.ts {}",
                layer.id,
                layer.renderer,
                code.display()
            ));
        }
        if let (Some(file), Some(Err(why))) = (&layer.shader, layer_shader(m, layer, code)) {
            return Err(format!("[[ui.layers]] `{}`: {file} {why}", layer.id));
        }
    }
    Ok(())
}

/// `layer`'s shader module from its file in the package `code`; `None` with
/// no `shader`, else `Err` the reason a seat or `taji plugin check` refuses it.
pub(crate) fn layer_shader(
    m: &Manifest,
    layer: &taji_plugin::UiLayer,
    code: &Path,
) -> Option<Result<shader::ShaderModule, String>> {
    let file = layer.shader.as_ref()?;
    let product = (m.products.iter())
        .find(|p| {
            (layer.product.strip_prefix(&m.id))
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| name == p.name)
        })
        .expect("a layer's product is one of its plugin's: UiDecl::checked");
    Some(match std::fs::read_to_string(code.join(file)) {
        Ok(source) => shader::module(layer, product, &source),
        Err(e) => Err(format!("unreadable: {e}")),
    })
}

/// How a plugin enters the registry.
enum Entry<'a> {
    /// At boot: the native door its `build` is handed, the vendors its
    /// sources and arms join, and the state dir a compiled-in plugin's
    /// `[[sidecars]]` rows run under, their programs beside the kernel's
    /// binary (`None`: no launcher handed).
    Boot(
        Option<&'a Arc<crate::native::Native>>,
        &'a mut Vendors,
        Option<&'a Path>,
    ),
    /// By [`Registry::seat`], with its process and the vendors its sources
    /// swap into; a plugin holding a venue arm is refused.
    Seat(Option<taji_host::Process>, &'a Vendors),
}

/// `add`'s, `admit`'s and `seat`'s checks around `build`, then the plugin put
/// in place under one write lock, the one it replaces taken out in the same
/// step; nothing changes unless every check passed. `code` is its package
/// directory ([`framed`]). Answers the replaced plugin's process. `build`
/// runs with no lock held.
fn register(
    tables: &RwLock<Tables>,
    plugin: Arc<dyn Plugin>,
    manifest: Manifest,
    wake: &Wake,
    row: Origin,
    code: Option<&Path>,
    entry: Entry<'_>,
) -> Result<Option<taji_host::Process>, String> {
    let ranged = manifest.process.is_some() || (manifest.ui.is_some() && code.is_some());
    // A written plugin's write asked: no later API stops a version it stored.
    if ranged && row.source != PluginSource::Written {
        manifest.runs_on(taji_plugin::API)?;
    }
    let ui = framed(&manifest, code)?;
    let package = code;
    let code = (manifest.ui.is_some() || manifest.details.is_some())
        .then_some(code)
        .flatten()
        .map(Path::to_path_buf);
    let (native, boot_vendors, seat_vendors, process, state_dir) = match entry {
        Entry::Boot(native, vendors, state_dir) => (native, Some(vendors), None, None, state_dir),
        Entry::Seat(process, vendors) => (None, None, Some(vendors), process, None),
    };
    let seated = boot_vendors.is_none();
    let weigh = |t: &Tables| t.admits(&manifest, package, seated);
    weigh(&read(tables))?;
    // Its own slot from here, which no later plugin takes: the `Post` below
    // may outlive a refusal.
    let index = {
        let mut t = write(tables);
        t.plugins.push(None);
        t.plugins.len() - 1
    };
    let post = {
        let wake = wake.clone();
        Post::new(move |event| {
            let _ = wake.send_event(UserEvent::Plugin(PluginId(index), Event(event)));
        })
    };
    // A compiled-in plugin's products are registered before its `build`, whose
    // sources' facts name them.
    let compiled_in = manifest.process.is_none();
    if compiled_in {
        taji_host::register_products(&manifest)
            .map_err(|e| format!("plugin {}: {e}", manifest.id))?;
    }
    let mut build = match native {
        Some(native) => Build::with_native(post.clone(), native.clone()),
        None => Build::new(post.clone()),
    };
    let launcher = state_dir.filter(|_| compiled_in).map(|state_dir| {
        let exe = taji_bun::exe();
        let beside = exe.parent().expect("the kernel's directory");
        taji_host::sidecar::compiled(&manifest, state_dir, beside)
    });
    if let Some(launcher) = &launcher {
        build = build.with_launch(launcher.clone());
    }
    plugin.build(&mut build);
    build.agrees(&manifest)?;
    if compiled_in {
        reads_own(&manifest, &build.sources)?;
    }
    let claimed = |route: &str| manifest.claims.iter().any(|c| under(c, route));
    if let Some(v) = manifest.verbs.iter().find(|v| !claimed(&v.route)) {
        return Err(format!(
            "plugin {}: route `{}` is outside its claims {:?}",
            manifest.id, v.route, manifest.claims
        ));
    }
    if let Some(n) = manifest.nodes.iter().find(|n| !claimed(&n.path)) {
        return Err(format!(
            "plugin {}: node `{}` is outside its claims {:?}",
            manifest.id, n.path, manifest.claims
        ));
    }
    let Build {
        verbs,
        nodes,
        pulls,
        mut lines,
        fields,
        skill,
        mark,
        indicators,
        scripts,
        workers,
        sources,
        venues,
        auths,
        channels,
        voices,
        remotes,
        ..
    } = build;
    // A venue is a plugin that registers an execution arm; every other is data.
    let kind = if venues.is_empty() {
        PluginKind::Data
    } else {
        PluginKind::Venue
    };
    // Compiled-in code is trusted; this keeps a venue's own verbs off the agent by mistake.
    if let Some(v) = (manifest.verbs.iter())
        .find(|v| kind == PluginKind::Venue && v.scopes.contains(&Scope::Agent))
    {
        return Err(format!(
            "plugin {}: verb `{}` is open to the agent beside a venue arm: a venue's verbs are closed to the agent",
            manifest.id, v.route
        ));
    }
    let hosts: Vec<(String, &'static str)> = {
        let envs = || [Env::Paper, Env::Live].into_iter();
        let arms = (venues.iter()).flat_map(|v| {
            let signs_in = v.facts().sign_in_hosts.iter().map(|h| (*h).to_string());
            (envs().flat_map(|e| v.hosts(e)).chain(signs_in)).map(|h| (h, v.id()))
        });
        let links =
            (auths.iter()).flat_map(|a| envs().flat_map(|e| a.hosts(e)).map(|h| (h, a.id())));
        arms.chain(links).collect()
    };
    let endpoints: Vec<(SocketAddr, &'static str)> = (auths.iter())
        .flat_map(|a| {
            [Env::Paper, Env::Live].map(|e| a.endpoints(e).into_iter().map(|at| (at, a.id())))
        })
        .flatten()
        .collect();
    assemblyscript(&manifest)?;
    let scripts = (scripts.into_iter())
        .map(|script| compiled(&manifest.id, script, taji_script::compiler()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut t = write(tables);
    // Again under the lock that places it: another seat may have moved the
    // registry while `build` ran.
    let replaced = weigh(&t)?;
    match (boot_vendors, seat_vendors) {
        (Some(vendors), _) => {
            if remotes.len() + usize::from(t.remote.is_some()) > 1 {
                return Err(format!(
                    "plugin {}: a second remote-access arm: a build seats one",
                    manifest.id
                ));
            }
            (vendors.add(sources, venues, auths))
                .map_err(|e| format!("plugin {}: {e}", manifest.id))?;
            t.venue_hosts.extend(hosts);
            for (addr, venue) in &endpoints {
                taji_host::proxy::venue_endpoint(*addr, venue);
            }
            t.venue_endpoints.extend(endpoints);
            t.channels.extend(channels);
            t.voices.extend(voices);
            t.remote = t.remote.take().or(remotes.into_iter().next());
        }
        (None, _) if !(venues.is_empty() && auths.is_empty()) => {
            return Err(format!("plugin {}: a venue arm seats at boot", manifest.id));
        }
        (None, _) if !channels.is_empty() => {
            return Err(format!(
                "plugin {}: a channel arm seats at boot",
                manifest.id
            ));
        }
        (None, _) if !voices.is_empty() => {
            return Err(format!("plugin {}: a voice arm seats at boot", manifest.id));
        }
        (None, _) if !remotes.is_empty() => {
            return Err(format!(
                "plugin {}: a remote-access arm seats at boot",
                manifest.id
            ));
        }
        (None, Some(vendors)) => {
            let out: Vec<&str> = replaced
                .and_then(|i| t.plugins[i].as_ref())
                .map(|p| p.manifest.sources.iter().map(|s| s.id.as_str()).collect())
                .unwrap_or_default();
            if !(out.is_empty() && sources.is_empty()) {
                (vendors.swap(&out, sources))
                    .map_err(|e| format!("plugin {}: {e}", manifest.id))?;
            }
        }
        (None, None) => {}
    }
    let mark_row = mark_row(&manifest);
    let gone = replaced.and_then(|i| t.vacate(i));
    // In the manifest's order; `agrees` holds one handler to each declaration.
    for decl in &manifest.verbs {
        let handler = verbs
            .iter()
            .find(|(route, _)| *route == decl.route)
            .map(|(_, h)| h.clone())
            .expect("agrees");
        t.verbs.push(Verb {
            plugin: index,
            decl: decl.clone(),
            handler,
        });
    }
    let reads = (nodes.into_iter())
        .map(|(path, read)| (path, Read::Now(Reader::from(read))))
        .chain(
            pulls
                .into_iter()
                .map(|(path, pull)| (path, Read::Pulled(pull))),
        );
    for (path, read) in reads {
        let describe = manifest
            .nodes
            .iter()
            .find(|n| n.path == path)
            .map(|n| n.description.clone())
            .expect("agrees");
        let line = lines
            .iter()
            .position(|(p, _)| *p == path)
            .map(|at| Line::from(lines.swap_remove(at).1));
        t.nodes.push(Node {
            plugin: index,
            path,
            read,
            describe,
            line,
        });
    }
    for (node, keys, read) in fields {
        // The root's builders hold field keys as `&'static str`; a key a
        // plugin seated again repeats is leaked again, a few bytes each.
        let keys = (keys.into_iter())
            .map(|key| &*Box::leak(key.into_boxed_str()))
            .collect();
        t.fields.push(Field {
            plugin: index,
            node,
            keys,
            read: ReadKeys::from(read),
        });
    }
    t.skill
        .extend(skill.into_iter().map(|(path, body)| (index, path, body)));
    (t.indicators).extend(indicators.into_iter().map(|def| (index, def)));
    (t.scripts).extend(scripts.into_iter().map(|version| (index, version)));
    t.workers.extend(workers);
    if let Some(process) = process {
        t.processes.insert(manifest.id.clone(), process);
    }
    if let Some(sign_in) = &manifest.sign_in {
        (SIGNS_IN.write().unwrap_or_else(PoisonError::into_inner))
            .insert(manifest.id.clone(), sign_in.clone());
    } else if replaced.is_some() {
        (SIGNS_IN.write().unwrap_or_else(PoisonError::into_inner)).remove(&manifest.id);
    }
    set_product_words(&manifest.id, Some(&manifest));
    t.left.remove(&manifest.id);
    t.plugins[index] = Some(Added {
        cx: Cx::new(&manifest.id, post),
        plugin,
        manifest,
        row,
        kind,
        mark_row,
        ui,
        seated,
        code,
        mark,
        launcher,
        pulled: Arc::default(),
    });
    Ok(gone)
}

/// Whether a `[[sources]]` row of `m` reads what a chart's series opens on:
/// `bars`, or `quotes`, a spread's live side. A compiled-in row reads its own
/// products alone.
fn serves_charts(m: &Manifest) -> bool {
    (m.sources.iter())
        .flat_map(|s| s.reads.iter().flatten())
        .any(|r| r.product == "bars" || r.product == "quotes")
}

/// Each of `m`'s sources reads its plugin's own products exactly as its
/// `[[sources]]` row declares: the row is what the listing, layers and
/// readiness read, the facts what the hub serves.
fn reads_own(m: &Manifest, sources: &[taji_plugin::vendor::Make]) -> Result<(), String> {
    let own: Vec<DataProduct> = (m.products.iter())
        .filter_map(|p| DataProduct::of_wire(&format!("{}.{}", m.id, p.name)))
        .collect();
    for make in sources {
        let facts = make().facts();
        let mut held: Vec<String> = (facts.reads.iter())
            .filter(|(_, product, _)| own.contains(product))
            .map(|&(class, product, span)| {
                let span = match span {
                    taji_plugin::vendor::Span::History => "history",
                    taji_plugin::vendor::Span::Live => "live",
                    taji_plugin::vendor::Span::Now => "now",
                };
                format!("{} {} {span}", class.wire(), product.wire())
            })
            .collect();
        let mut declared: Vec<String> = (m.sources.iter())
            .filter(|s| s.id == facts.id)
            .flat_map(|s| s.reads.iter().flatten())
            .map(|r| format!("{} {} {}", r.class, r.product, r.span))
            .collect();
        for reads in [&mut held, &mut declared] {
            reads.sort_unstable();
            reads.dedup();
        }
        if held != declared {
            return Err(format!(
                "plugin {}: source {} reads {held:?} of its own products, and its [[sources]] row declares {declared:?}",
                m.id, facts.id
            ));
        }
    }
    Ok(())
}

/// Why `m` does not seat: a `[[kernel.indicators]]` script in AssemblyScript,
/// which no lane compiles.
pub(crate) fn assemblyscript(m: &Manifest) -> Result<(), String> {
    let old =
        (m.indicators.iter()).find(|i| i.source.as_deref().is_some_and(|s| s.ends_with(".ts")));
    match old {
        Some(i) => Err(format!(
            "plugin {}: {}",
            m.id,
            crate::customs::assemblyscript(&format!("indicator {}", i.name))
        )),
        None => Ok(()),
    }
}

/// `script` compiled on the lane, which starts at the first one, as the
/// catalog holds it. With no `compiler` in this package it is held on that
/// sentence, faulting where bound, and its plugin seats.
fn compiled(
    id: &str,
    script: taji_plugin::Script,
    compiler: Result<(), String>,
) -> Result<taji_indicators_host::customs::Version, String> {
    if let Err(why) = compiler {
        return Ok(taji_indicators_host::customs::Version {
            name: script.name,
            n: 1,
            source: script.source.into(),
            manifest: None,
            held: Some(why),
        });
    }
    let compiled = taji_script::Lane::shared()
        .compile(&script.source)
        .map_err(|d| {
            format!(
                "plugin {id}: indicator {} does not compile: {}",
                script.name,
                d.first().map_or("", |d| d.message.as_str())
            )
        })?;
    Ok(taji_indicators_host::customs::Version {
        name: script.name,
        n: 1,
        source: script.source.into(),
        manifest: Some(compiled.manifest),
        held: None,
    })
}

impl Registry {
    /// An empty registry posting to `wake`, which [`Self::seat`] needs,
    /// whose compiled-in plugins' sidecars run under `state_dir`; with none,
    /// their sidecars have no launcher and start nothing.
    #[must_use]
    pub fn new(wake: &Wake, state_dir: Option<&Path>) -> Self {
        Self {
            wake: Some(wake.clone()),
            state_dir: state_dir.map(Path::to_path_buf),
            off: state_dir.map(crate::install::off).unwrap_or_default(),
            ..Self::default()
        }
    }

    /// Adds `plugin`, parsing its manifest once, and runs its `build`; a claim
    /// already taken, or one the core serves, and a handler that disagrees
    /// with the manifest, are boot errors (a panic naming it), since a route
    /// two plugins hold would answer for one of them by luck. `native` is
    /// the door its `build` is handed ([`taji_plugin::Build::native`]):
    /// a compiled-in plugin's, withheld (`None`) from any other. One with a
    /// `[card]` that `plugins.json` records turned off is left out, its
    /// build read for its mark alone.
    pub fn add(
        &mut self,
        plugin: Arc<dyn Plugin>,
        wake: &Wake,
        native: Option<&Arc<crate::native::Native>>,
    ) {
        let manifest = plugin.manifest();
        // The window offers a switch on a card alone: without one, an off record names nothing to leave out.
        if manifest.id != crate::sessions::ID && manifest.card.is_some() {
            self.switchable.insert(manifest.id.clone(), None);
            if self.off.contains(&manifest.id) {
                // Its build is where a compiled-in plugin hands its mark; nothing of it is registered.
                let mut build = Build::new(Post::new(|_| {}));
                plugin.build(&mut build);
                let (mark, ui) = (build.mark, None);
                self.leave_out(Left { manifest, mark, ui });
                return;
            }
        }
        if let Err(e) = self.boot(plugin, manifest, wake, native, Origin::default(), None) {
            panic!("{e}");
        }
    }

    /// `add` for a plugin that may be refused: Err leaves nothing registered.
    /// A process plugin is held to its own rules too ([`process_admits`]),
    /// and is handed no native door.
    ///
    /// # Errors
    /// The sentence `add` would panic with, or the process rule it breaks.
    pub fn admit(
        &mut self,
        plugin: Arc<dyn Plugin>,
        wake: &Wake,
        row: Origin,
    ) -> Result<(), String> {
        self.admit_at(plugin, wake, row, None)
    }

    /// [`Self::admit`] of a plugin whose package directory is `code`.
    fn admit_at(
        &mut self,
        plugin: Arc<dyn Plugin>,
        wake: &Wake,
        row: Origin,
        code: Option<&Path>,
    ) -> Result<(), String> {
        let manifest = plugin.manifest();
        if manifest.process.is_some() {
            process_admits(&manifest)?;
        }
        self.boot(plugin, manifest, wake, None, row, code)
    }

    /// [`register`] on the boot path, which alone adds venue arms.
    fn boot(
        &mut self,
        plugin: Arc<dyn Plugin>,
        manifest: Manifest,
        wake: &Wake,
        native: Option<&Arc<crate::native::Native>>,
        row: Origin,
        code: Option<&Path>,
    ) -> Result<(), String> {
        self.wake.get_or_insert_with(|| wake.clone());
        let entry = Entry::Boot(native, &mut self.vendors, self.state_dir.as_deref());
        register(&self.tables, plugin, manifest, wake, row, code, entry).map(drop)
    }

    /// Puts `plugin` in place of the plugin `seat` put under its id, if one
    /// is there. Every check `admit` runs is made against the registry
    /// without the plugin it replaces; then, under one write lock, the old
    /// plugin's rows, sources and process leave and the new one's enter.
    /// `Err` leaves the registry and vendors as they were. Refused: an id
    /// `add`, `admit` or `host` put there ("plugin <id>: added twice", and by
    /// which directories where both are process plugins'), and a
    /// `Build` holding a venue arm ("plugin <id>: a venue arm seats at boot").
    /// `process` is a `Hosted`'s, `None` for a manifest-only plugin; `code`
    /// its package directory, which a `[ui]` manifest needs. Answers
    /// the replaced process, for the caller to stop. Two at once are
    /// serialised by the write lock that places each, every check run again
    /// under it.
    ///
    /// # Errors
    /// The sentence of the rule it breaks.
    pub fn seat(
        &self,
        plugin: Arc<dyn Plugin>,
        process: Option<taji_host::Process>,
        code: Option<&Path>,
        row: Origin,
    ) -> Result<Option<taji_host::Process>, String> {
        let manifest = plugin.manifest();
        let Some(wake) = &self.wake else {
            return Err(format!("plugin {}: the registry has no wake", manifest.id));
        };
        if manifest.process.is_some() {
            process_admits(&manifest)?;
        }
        let mut reads = self.reads(&manifest.id, false);
        reads.extend(
            manifest
                .products
                .iter()
                .map(|p| format!("get/{}.{}", manifest.id, p.name)),
        );
        let charts = serves_charts(&manifest) || self.seated_serves_charts(&manifest.id, false);
        if let Some(process) = &process {
            let wake = wake.clone();
            // Its strategies run in it: its turn off holds their rows (decision 11).
            process.on_life(move |life| {
                if matches!(life, taji_host::process::Life::Off(_)) {
                    let _ = wake.send_event(UserEvent::PluginsMoved { charts: false });
                }
            });
        }
        let entry = Entry::Seat(process, &self.vendors);
        let gone = register(&self.tables, plugin, manifest, wake, row, code, entry)?;
        self.hold();
        self.post_moved(charts);
        reads.into_iter().for_each(|path| self.framed(path));
        Ok(gone)
    }

    /// Whether the plugin seated under `id` (with `any`, put here by any
    /// path) serves a chart's series.
    fn seated_serves_charts(&self, id: &str, any: bool) -> bool {
        let t = read(&self.tables);
        let seated = t
            .added()
            .find(|(_, p)| (any || p.seated) && p.manifest.id == id);
        seated.is_some_and(|(_, p)| serves_charts(&p.manifest))
    }

    /// `get/<product>` of each product the plugin seated under `id` (with
    /// `any`, put here by any path) serves: what a seat or unseat framed, so
    /// every client reads its products again.
    fn reads(&self, id: &str, any: bool) -> BTreeSet<String> {
        let t = read(&self.tables);
        let seated = t
            .added()
            .find(|(_, p)| (any || p.seated) && p.manifest.id == id);
        (seated.into_iter())
            .flat_map(|(_, p)| &p.manifest.products)
            .map(|p| format!("get/{id}.{}", p.name))
            .collect()
    }

    /// Every check [`Self::seat`] makes of `m` before its `build`, against
    /// the registry without the plugin `seat` put under `m.id`, its `taji`
    /// range aside: a process plugin's own rules, core overlap, claims,
    /// forms, an id `add`, `admit` or `host` holds.
    ///
    /// # Errors
    /// The sentence of the rule it breaks.
    pub fn weigh(&self, m: &Manifest) -> Result<(), String> {
        if m.process.is_some() {
            process_admits(m)?;
        }
        self.beside(m)
    }

    /// [`Self::weigh`]'s checks of `m` against what the registry holds:
    /// core overlap, claims, venue hosts, forms, an id `add`, `admit` or
    /// `host` holds.
    ///
    /// # Errors
    /// The sentence of the rule it breaks.
    pub fn beside(&self, m: &Manifest) -> Result<(), String> {
        read(&self.tables).admits(m, None, true).map(drop)
    }

    /// Removes the plugin `seat` put under `id`, whole; its sources and
    /// process, if it had them. `None`, changing nothing, for any other id.
    pub fn unseat(&self, id: &str) -> Option<taji_host::Process> {
        self.vacate(id, false)
    }

    /// Removes the bundled package's plugin `id` names, whole, as
    /// [`Self::unseat`] does, whether the boot or a seat put it here, and
    /// lists it `reason: "disabled"` until a seat puts it back; its process
    /// answered, for the caller to stop. `None`, changing nothing, for an id
    /// no bundled package of this build holds.
    pub(crate) fn take_off(&self, id: &str) -> Option<taji_host::Process> {
        matches!(self.switchable.get(id), Some(Some(_))).then(|| self.vacate(id, true))?
    }

    /// [`Self::unseat`]; with `off`, of a plugin any path put here, then
    /// listed left ([`Tables::left`]).
    fn vacate(&self, id: &str, off: bool) -> Option<taji_host::Process> {
        let reads = self.reads(id, off);
        let charts = self.seated_serves_charts(id, off);
        let process = {
            let mut t = write(&self.tables);
            let (i, manifest, mark, ui) = (t.added())
                .find(|(_, p)| (off || p.seated) && p.manifest.id == id)
                .map(|(i, p)| (i, p.manifest.clone(), p.mark.clone(), p.ui.clone()))?;
            let out: Vec<String> = manifest.sources.iter().map(|s| s.id.clone()).collect();
            let had_sign_in = manifest.sign_in.is_some();
            if !out.is_empty() {
                let refs: Vec<&str> = out.iter().map(String::as_str).collect();
                if let Err(e) = self.vendors.swap(&refs, Vec::new()) {
                    log::warn!("plugin {id}: unseat sources: {e}");
                }
            }
            if had_sign_in {
                SIGNS_IN
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(id);
            }
            set_product_words(id, None);
            // Read again from its file at its next seat: an uninstall removes it.
            t.records.remove(id);
            if off {
                (t.left).insert(id.to_string(), Left { manifest, mark, ui });
            }
            t.vacate(i)
        };
        self.post_moved(charts);
        reads.into_iter().for_each(|path| self.framed(path));
        process
    }

    /// The version a write's check on `id` would store, while it runs.
    #[must_use]
    pub fn checks(&self, id: &str) -> Option<u32> {
        (self.checks.lock().unwrap_or_else(PoisonError::into_inner))
            .get(id)
            .copied()
    }

    /// `id` marked checking version `n`, or no longer for `None`, and the
    /// loop told its products' readiness moved: nothing seated changed, so
    /// nothing is laid again.
    pub(crate) fn checking(&self, id: &str, n: Option<u32>) {
        {
            let mut checks = self.checks.lock().unwrap_or_else(PoisonError::into_inner);
            match n {
                Some(n) => checks.insert(id.to_string(), n),
                None => checks.remove(id),
            };
        }
        if let Some(wake) = &self.wake {
            let _ = wake.send_event(UserEvent::ReadinessMoved);
        }
    }

    /// A move in the kernel's Desk list: the set follows it, then each seated
    /// plugin's [`Plugin::on_desk`] runs, off the registry's lock. Answers
    /// what each framed, for the loop to land.
    pub fn desk(&self, mv: &DeskMove) -> Vec<(PluginId, Vec<Frame>)> {
        {
            let mut desks = self.desks.write().unwrap_or_else(PoisonError::into_inner);
            match mv {
                DeskMove::Made(id) | DeskMove::Restored(id) => desks.insert(id.clone()),
                DeskMove::Deleted(id) => desks.remove(id),
            };
        }
        if let DeskMove::Deleted(id) = mv {
            write(&self.tables).said.deleted(id);
        }
        let plugins: Vec<(PluginId, Arc<dyn Plugin>)> = (read(&self.tables).added())
            .map(|(i, p)| (PluginId(i), p.plugin.clone()))
            .collect();
        (plugins.into_iter())
            .filter_map(|(id, plugin)| {
                let mut emit = Emit::default();
                plugin.on_desk(mv, &mut emit);
                let frames = emit.frames();
                (!frames.is_empty()).then_some((id, frames))
            })
            .collect()
    }

    /// The set replaced by `ids`, the kernel's whole Desk list, telling no
    /// plugin.
    pub fn seed(&self, ids: impl IntoIterator<Item = String>) {
        *self.desks.write().unwrap_or_else(PoisonError::into_inner) = ids.into_iter().collect();
    }

    /// The set's ids, read afresh at each call: what a process's hello lists
    /// ([`taji_host::Asks::desks`]), handed out before the registry is shared.
    #[must_use]
    pub fn listed(&self) -> taji_host::Desks {
        let desks = self.desks.clone();
        Arc::new(move || {
            let desks = desks.read().unwrap_or_else(PoisonError::into_inner);
            desks.iter().cloned().collect()
        })
    }

    /// The process of the process plugin `id` names, while it is seated.
    #[must_use]
    pub fn process(&self, id: &str) -> Option<taji_host::Process> {
        read(&self.tables).processes.get(id).cloned()
    }

    /// Each compiled-in plugin's launcher, by its plugin's id.
    pub(crate) fn launchers(&self) -> Vec<(String, Arc<taji_host::sidecar::Sidecars>)> {
        (read(&self.tables).added())
            .filter_map(|(_, p)| Some((p.manifest.id.clone(), p.launcher.clone()?)))
            .collect()
    }

    /// `path` framed `changed`, from off the loop, as a change made off it is.
    pub(crate) fn framed(&self, path: String) {
        if let Some(wake) = &self.wake {
            let changed = taji_trading::ModelEvent::Changed { path };
            let _ = wake.send_event(UserEvent::Trading(changed));
        }
    }

    /// `desk/<id>/layout` framed for each Desk the list holds, as
    /// [`Self::framed`] frames: a written plugin's health or seat moved the
    /// state of a pane over its products ([`crate::recipe::written_pane`]).
    pub(crate) fn layouts_framed(&self) {
        // Every Desk's: the layouts are the loop's, so which panes read the plugin is not known here.
        let desks = self
            .desks
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for desk in desks {
            self.framed(format!("desk/{desk}/layout"));
        }
    }

    /// The loop lays the skill again and frames `plugins` and `link`: after
    /// every installed or written record that moved with no seat.
    pub(crate) fn moved(&self) {
        self.post_moved(false);
    }

    /// [`Self::moved`] after a seat or unseat; `charts` whether the plugin
    /// it put in or took out serves a chart's series, so the loop reloads them.
    fn post_moved(&self, charts: bool) {
        if let Some(wake) = &self.wake {
            let _ = wake.send_event(UserEvent::PluginsMoved { charts });
        }
    }

    /// A plugin of `source` listed `enabled: false` with `reason`,
    /// registering nothing: each of its sources is unseated on every hub
    /// booted after, `reason` its words ([`Vendors::refuse`]). An id never
    /// registered names no pin, so it is not filed.
    pub fn refuse(&mut self, manifest: Manifest, reason: String, source: PluginSource) {
        for decl in &manifest.sources {
            if let Some(p) = ProviderId::from_wire(&decl.id) {
                self.vendors.refuse(p, reason.clone());
            }
        }
        (self.tables.get_mut())
            .unwrap_or_else(PoisonError::into_inner)
            .refused
            .push((manifest, reason, source));
    }

    /// `left`'s plugin, which `plugins.json` records turned off, left out: a
    /// row `enabled: false`, `reason: "disabled"`, registering nothing, its
    /// sources unseated on every hub as [`Self::refuse`]'s are.
    fn leave_out(&mut self, left: Left) {
        log::info!("plugin {}: turned off, left out", left.manifest.id);
        for decl in &left.manifest.sources {
            if let Some(p) = ProviderId::from_wire(&decl.id) {
                self.vendors.refuse(p, DISABLED.into());
            }
        }
        (self.tables.get_mut())
            .unwrap_or_else(PoisonError::into_inner)
            .left
            .insert(left.manifest.id.clone(), left);
    }

    /// Whether `id` names a plugin shipped with this build that
    /// `plugins/disable` turns off: `Some(None)` a compiled-in one, whose
    /// switch the next launch reads, `Some(Some(dir))` a bundled package's,
    /// switched while Taji runs.
    pub(crate) fn switchable(&self, id: &str) -> Option<Option<&Path>> {
        self.switchable.get(id).map(Option::as_deref)
    }

    /// Whether the switchable plugin `id` names is out of the registry.
    #[must_use]
    pub fn left(&self, id: &str) -> bool {
        read(&self.tables).left.contains_key(id)
    }

    /// Each hub's sources' Python workers made by `workers`, stopped at quit.
    pub fn workers(&mut self, workers: Arc<crate::python::Workers>) {
        let made = workers.clone();
        self.vendors
            .workers(Arc::new(move |id: &str, ask| made.worker(id, ask)));
        self.python = Some(workers);
    }

    /// Reserves each id the package's own plugins directory `package` holds
    /// (`crate::paths::packaged("plugins")`, read whatever `TAJI_BUNDLED`
    /// names), and its claims: [`Self::host`] and [`Self::bundle`] refuse a
    /// copy of one from elsewhere, or a plugin claiming its routes, and an
    /// install or a write takes none of the ids. A manifest that does not
    /// parse reserves nothing, as it loads nothing.
    pub fn reserve(&mut self, package: &Path) {
        self.reserved = (packages(package).into_iter())
            .filter_map(|(code, m)| m.ok().map(|m| (m.id, (code, m.claims))))
            .collect();
    }

    /// The package's directory of `id`, where the package holds it
    /// ([`Self::reserve`]), whether or not that copy loaded.
    #[must_use]
    pub fn reserves(&self, id: &str) -> Option<&Path> {
        self.reserved.get(id).map(|(dir, _)| dir.as_path())
    }

    /// Why `m` under `var` is refused, where the package holds its id or a
    /// claim nesting one of its claims ([`Self::reserve`]), by
    /// [`Tables::admits`]' rule, whether or not the package's copy loaded.
    fn shadows(&self, m: &Manifest, var: &str) -> Option<String> {
        let id = &m.id;
        if let Some(dir) = self.reserves(id) {
            return Some(format!(
                "{id} ships in this Taji's package, at {}: a {var} copy of it does not load, so give the copy its own id",
                dir.display()
            ));
        }
        m.claims.iter().find_map(|claim| {
            let (holder, (dir, _)) = (self.reserved.iter())
                .find(|(_, (_, held))| held.iter().any(|held| nests(held, claim)))?;
            Some(format!(
                "plugin {id}: claims `{claim}`, which {holder} holds, shipped in this Taji's package at {}: a {var} plugin claims routes of its own",
                dir.display()
            ))
        })
    }

    /// `TAJI_PLUGINS`: admits each process plugin in `dir` with its
    /// `sandbox` row key, or refuses its row, a copy of a reserved id, a
    /// plugin claiming a reserved plugin's routes ([`Self::reserve`]) and one
    /// whose manifest does not parse ([`unread`]) among them; `gate` runs only when `dir` holds
    /// one; a Python row runs on `python`; `asks` answers their asks.
    pub fn host(
        &mut self,
        dir: &Path,
        state_dir: &Path,
        python: &Result<taji_host::Runtime, String>,
        wake: &Wake,
        gate: impl Fn(bool) -> taji_host::Gate + Send + Sync + 'static,
        asks: taji_host::Asks,
    ) {
        for found in taji_host::discover(dir, state_dir, python, gate, asks) {
            let (manifest, why) = match found {
                Ok(hosted) => {
                    let manifest = hosted.manifest();
                    let admitted = match self.shadows(&manifest, "TAJI_PLUGINS") {
                        Some(why) => Err(why),
                        None => self.admit_hosted(hosted, wake, PluginSource::Dev),
                    };
                    match admitted {
                        Ok(()) => continue,
                        Err(why) => (manifest, why),
                    }
                }
                // A reserved id or claim, then a taken provider id, is named before what building the source found wrong with it.
                Err((Ok(manifest), why)) => {
                    let why = (self.shadows(&manifest, "TAJI_PLUGINS"))
                        .or_else(|| taken_source(&manifest).err())
                        .unwrap_or(why);
                    (*manifest, why)
                }
                Err((Err(dir), why)) => {
                    log::warn!("plugin {dir}: refused: {why}");
                    (self.tables.get_mut())
                        .unwrap_or_else(PoisonError::into_inner)
                        .unread
                        .push((unread(dir), why));
                    continue;
                }
            };
            log::warn!("plugin {}: refused: {why}", manifest.id);
            self.refuse(manifest, why, PluginSource::Dev);
        }
    }

    /// The packages shipped with this build in `dir` ([`bundled_dir`]), each
    /// admitted with `source` `build` or a refused row: a `[process]` one held
    /// to an installed plugin's host and proxy rules, idle until its first
    /// call, or run from its seat where it starts at boot; one without, a manifest-only plugin. One whose grant is widened
    /// ([`crate::install::widened`]) is loaded and admitted not: it waits for
    /// your consent ([`Self::consent`]); any other is switchable, and one
    /// `plugins.json` records turned off is left out, unloaded
    /// ([`Self::leave_out`]). An id [`Self::host`] holds
    /// is skipped, so a `TAJI_PLUGINS` copy wins, but for a reserved id,
    /// whose copy is a refused row; a reserved id, or a reserved plugin's
    /// claim, here from a directory other than the package's is a refused
    /// row too.
    pub fn bundle(
        &mut self,
        dir: &Path,
        state_dir: &Path,
        python: &Result<taji_host::Runtime, String>,
        wake: &Wake,
        gate: impl Fn(bool) -> taji_host::Gate + Clone + Send + Sync + 'static,
        asks: taji_host::Asks,
    ) {
        let found = packages(dir);
        let of = found.len();
        for (at, (code, m)) in found.into_iter().enumerate() {
            crate::boot::step(crate::boot::Step::Plugins { at: at + 1, of });
            let code = &code;
            let m = match m {
                Ok(m) => m,
                Err(why) => {
                    log::warn!("plugins: {why}");
                    continue;
                }
            };
            if self.boots(&m.id) && self.reserves(&m.id).is_none() {
                log::info!(
                    "plugin {}: bundled copy skipped: TAJI_PLUGINS holds it",
                    m.id
                );
                continue;
            }
            let packaged = (self.reserves(&m.id)).is_some_and(|dir| same_dir(dir, code));
            let shadowed = (!packaged)
                .then(|| self.shadows(&m, "TAJI_BUNDLED"))
                .flatten();
            if shadowed.is_none() && !crate::install::widened(&m) {
                self.switchable.insert(m.id.clone(), Some(code.clone()));
                if self.off.contains(&m.id) {
                    let mark = taji_host::mark(code, &m).map(|bytes| bytes.map(Cow::Owned));
                    let ui = (m.runs_on(taji_plugin::API)).and_then(|()| framed(&m, Some(code)));
                    let (mark, ui) = match (mark, ui) {
                        (Ok(mark), Ok(ui)) => (mark, ui),
                        // Its switch turned on reads the package again and refuses it there.
                        (Err(why), _) | (_, Err(why)) => {
                            log::warn!("plugin {}: left out, lists no mark or panes: {why}", m.id);
                            (None, None)
                        }
                    };
                    self.leave_out(Left {
                        manifest: m,
                        mark,
                        ui,
                    });
                    continue;
                }
            }
            let (manifest, why) = if let Some(why) = shadowed {
                (m, why)
            } else if m.process.is_some() {
                let load = {
                    let (code, state_dir) = (code.clone(), state_dir.to_path_buf());
                    let (python, asks, gate) = (python.clone(), asks.clone(), gate.clone());
                    move || {
                        let loaded = taji_host::load(
                            &code,
                            &state_dir,
                            &python,
                            &asks,
                            taji_host::Kind::Bundled,
                            taji_host::proxy::system,
                            gate.clone(),
                        );
                        loaded.map_err(|(_, why)| why)
                    }
                };
                match load() {
                    Ok(hosted) if crate::install::widened(&m) => {
                        match crate::install::consent(code, &m) {
                            Ok(consent) => {
                                log::info!("plugin {}: bundled, waits for your consent", m.id);
                                forgets(&hosted);
                                let bundled = Bundled {
                                    manifest: m,
                                    code: code.clone(),
                                    consent,
                                    hosted: Some(hosted),
                                    load: Arc::new(load),
                                };
                                let tables = self
                                    .tables
                                    .get_mut()
                                    .unwrap_or_else(PoisonError::into_inner);
                                tables.consents.insert(bundled.manifest.id.clone(), bundled);
                                continue;
                            }
                            Err(why) => (m, why),
                        }
                    }
                    Ok(hosted) => match self.admit_hosted(hosted, wake, PluginSource::Build) {
                        Ok(()) => continue,
                        Err(why) => (m, why),
                    },
                    Err(why) => (m, why),
                }
            } else {
                let row = Origin {
                    source: PluginSource::Build,
                    ..Origin::default()
                };
                let admitted = crate::install::Packaged::read(code, m.clone())
                    .and_then(|p| self.admit_at(Arc::new(p), wake, row, Some(code)));
                match admitted {
                    Ok(()) => continue,
                    Err(why) => (m, why),
                }
            };
            log::warn!("plugin {}: refused: {why}", manifest.id);
            self.refuse(manifest, why, PluginSource::Build);
        }
    }

    /// Admits `hosted` with its `sandbox` row key and holds its process, or
    /// answers why it is refused.
    fn admit_hosted(
        &mut self,
        hosted: taji_host::Hosted,
        wake: &Wake,
        source: PluginSource,
    ) -> Result<(), String> {
        let (id, process) = (hosted.manifest().id, hosted.process().clone());
        forgets(&hosted);
        let row = Origin {
            source,
            sandbox: Some(process.sandbox()),
            ..Origin::default()
        };
        self.admit_at(Arc::new(hosted), wake, row, Some(process.code()))?;
        log::info!("plugin {id}: admitted, {}", process.sandbox());
        let tables = self
            .tables
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        tables.processes.insert(id, process);
        self.hold();
        Ok(())
    }

    /// From now on each seated `[process] start = "boot"` process runs on
    /// `rt` (a bundled one's is seated on your consent alone): started at
    /// once, and after each exit that leaves it restartable started again at
    /// its backoff's end, with no call, until it is unseated. The kernel's,
    /// once its wire answers a process's asks.
    pub fn run(&self, rt: &tokio::runtime::Handle) {
        let _ = self.booted.set(rt.clone());
        self.hold();
    }

    /// Once [`Self::run`] ran, each seated `[process] start = "boot"` process
    /// not yet held is started, its restart held while its seat is kept in
    /// [`Tables::holds`].
    fn hold(&self) {
        let Some(rt) = self.booted.get() else { return };
        let started: Vec<taji_host::Process> = {
            let mut t = write(&self.tables);
            let Tables {
                plugins,
                processes,
                holds,
                ..
            } = &mut *t;
            let boots = (plugins.iter().flatten()).filter(|p| {
                (p.manifest.process.as_ref()).is_some_and(|d| d.start == taji_plugin::Start::Boot)
            });
            boots
                .filter_map(|p| {
                    let id = &p.manifest.id;
                    let process = processes.get(id).filter(|_| !holds.contains_key(id))?;
                    let seat = Arc::new(());
                    let seated = Arc::downgrade(&seat);
                    process.restart_while(move || seated.strong_count() > 0);
                    holds.insert(id.clone(), seat);
                    Some(process.clone())
                })
                .collect()
        };
        for process in started {
            // A start that fails leaves it off, its sentence logged and told to its health.
            rt.spawn(async move { drop(process.start().await) });
        }
    }

    /// Stops every process plugin's process, every compiled-in plugin's sidecar and every worker: the loop's quit.
    pub async fn stop(&self) {
        let processes: Vec<taji_host::Process> =
            read(&self.tables).processes.values().cloned().collect();
        for process in &processes {
            process.stop().await;
        }
        for (_, launcher) in self.launchers() {
            launcher.stop().await;
        }
        if let Some(workers) = &self.python {
            workers.stop().await;
        }
    }

    /// The sources and arms each hub the kernel boots holds: the built-in
    /// ones and every plugin's ([`taji_plugin::Build::source`],
    /// [`taji_plugin::Build::venue`]).
    #[must_use]
    pub fn vendors(&self) -> &Vendors {
        &self.vendors
    }

    /// Every compiled-in messaging channel's arm.
    #[must_use]
    pub fn channels(&self) -> Vec<Arc<dyn taji_plugin::channel::Channel>> {
        read(&self.tables).channels.clone()
    }

    /// Every compiled-in voice provider's arm.
    #[must_use]
    pub fn voices(&self) -> Vec<Arc<dyn taji_plugin::voice::Voice>> {
        read(&self.tables).voices.clone()
    }

    /// The compiled-in remote-access arm, if this build seats one.
    #[must_use]
    pub fn remote(&self) -> Option<Arc<dyn taji_plugin::remote::Remote>> {
        read(&self.tables).remote.clone()
    }

    /// The plugin `id` names, for the loop to hand an event to; `None` once
    /// `unseat` vacated its slot.
    #[must_use]
    pub fn plugin(&self, id: PluginId) -> Option<Arc<dyn Plugin>> {
        let t = read(&self.tables);
        (t.plugins.get(id.0)?.as_ref()).map(|p| p.plugin.clone())
    }

    /// Whether `id` is a plugin's that `add`, `admit`, `host` or `bundle`
    /// put here, listed, refused, waiting for your consent or switchable,
    /// left out or not: one only its consent or its switch seats, and no
    /// other seat replaces.
    #[must_use]
    pub fn boots(&self, id: &str) -> bool {
        let t = read(&self.tables);
        t.added().any(|(_, p)| !p.seated && p.manifest.id == id)
            || t.refused.iter().any(|(m, _, _)| m.id == id)
            || t.consents.contains_key(id)
            || self.switchable.contains_key(id)
    }

    /// `true` once anything was added, seated, refused or set waiting.
    #[must_use]
    pub fn any(&self) -> bool {
        let t = read(&self.tables);
        !t.plugins.is_empty()
            || !t.refused.is_empty()
            || !t.unread.is_empty()
            || !t.consents.is_empty()
    }

    /// The manifest of the bundled plugin `id` names whose grant is widened,
    /// seated or waiting, and what you consent to before it runs.
    pub(crate) fn consent(&self, id: &str) -> Option<(Manifest, crate::install::Consent)> {
        let t = read(&self.tables);
        let b = t.consents.get(id)?;
        Some((b.manifest.clone(), b.consent.clone()))
    }

    /// Whether the bundled plugin `id` names waits for your consent.
    #[must_use]
    pub fn waits(&self, id: &str) -> bool {
        let t = read(&self.tables);
        t.consents.contains_key(id) && !t.added().any(|(_, p)| p.manifest.id == id)
    }

    /// The bundled plugin `id` names whose grant is widened, loaded idle to
    /// seat on your consent: the one the boot loaded, else loaded anew off
    /// its package as it is now, whose manifest and consent its row then
    /// shows. `None` for any other id.
    ///
    /// # Errors
    /// Why it no longer loads, or its consent cannot be read.
    pub(crate) fn consented(&self, id: &str) -> Option<Result<Consented, String>> {
        let (hosted, load, code, consent) = {
            let mut t = write(&self.tables);
            let b = t.consents.get_mut(id)?;
            (
                b.hosted.take(),
                b.load.clone(),
                b.code.clone(),
                b.consent.clone(),
            )
        };
        if let Some(hosted) = hosted {
            return Some(Ok(Consented {
                hosted,
                code,
                consent,
            }));
        }
        let loaded = load().inspect(forgets).and_then(|hosted| {
            let manifest = hosted.manifest();
            let consent = crate::install::consent(&code, &manifest)?;
            Ok((hosted, manifest, consent))
        });
        Some(loaded.map(|(hosted, manifest, consent)| {
            if let Some(b) = write(&self.tables).consents.get_mut(id) {
                (b.manifest, b.consent) = (manifest, consent.clone());
            }
            Consented {
                hosted,
                code,
                consent,
            }
        }))
    }

    /// `404 no_node`, as `GET /read/desk/<id>` answers it, where `bindings`
    /// binds `{desk}` to a Desk the kernel's list does not hold.
    fn unheld(&self, bindings: &HashMap<String, String>) -> Option<Reply> {
        let desk = bindings.get("desk")?;
        let desks = self.desks.read().unwrap_or_else(PoisonError::into_inner);
        (!desks.contains(desk))
            .then(|| Reply::refusal(Code::NoNode, format_args!("no node at desk/{desk}")))
    }

    /// `POST /verb/<target>`: the verb whose route binds `target`, `404
    /// no_node` for a `{desk}` binding the kernel does not hold, refused
    /// `403 plugin_disabled {reason}` while its plugin's `enabled()` says so
    /// and `400 bad_args` for a body that is not an object, else run on
    /// `spawn`, told `by` whose token called, and answered once it has; `None`
    /// for a target no plugin holds.
    #[must_use]
    pub fn dispatch(
        &self,
        target: &str,
        body: &[u8],
        by: Scope,
        spawn: &Spawn<'_>,
    ) -> Option<Reply> {
        let (plugin, manifest, handler, cx, id, bindings, status, held) = {
            let t = read(&self.tables);
            let (verb, bindings) =
                (t.verbs.iter()).find_map(|v| bind(&v.decl.route, target).map(|b| (v, b)))?;
            if let Some(unheld) = self.unheld(&bindings) {
                return Some(unheld);
            }
            let added = t.plugins.get(verb.plugin)?.as_ref()?;
            let status = match verb.decl.answers {
                Answers::Direct => 200,
                Answers::Changes => 202,
            };
            (
                added.plugin.clone(),
                added.manifest.clone(),
                verb.handler.clone(),
                added.cx.clone(),
                added.manifest.id.clone(),
                bindings,
                status,
                verb.decl.held,
            )
        };
        if let Err(reason) = self.enabled(&*plugin, &manifest) {
            return Some(Reply::refusal_with(
                Code::PluginDisabled,
                reason,
                json!({ "plugin": id }),
            ));
        }
        let args = if body.is_empty() {
            serde_json::Map::new()
        } else {
            match serde_json::from_slice(body) {
                Ok(Value::Object(args)) => args,
                _ => {
                    return Some(Reply::refusal(
                        Code::BadArgs,
                        "the body is not a JSON object",
                    ));
                }
            }
        };
        let held = held.then(|| {
            self.running.fetch_add(1, Ordering::SeqCst);
            Answered(self.wake.clone())
        });
        Some(awaited(spawn, async move {
            let _held = held;
            let call = Call { bindings, args, by };
            match handler.call(call, &cx).await {
                Ok(answer) => Reply::json(status, &answer),
                Err(r) => refused(r, &id),
            }
        }))
    }

    /// Whether a caller holding `scope` may `POST /verb/<target>`: the first
    /// `CORE` row whose route binds `target`, else the plugin verb that does;
    /// `Ok` its gate, [`Gate::None`] for a plugin verb.
    ///
    /// # Errors
    /// 404 `unknown_route` where neither binds; 403 `scope` where its route's
    /// scopes omit `scope`.
    pub fn admits(&self, target: &str, scope: Scope) -> Result<Gate, Reply> {
        let t = read(&self.tables);
        let core = CORE.iter().find(|row| bind(row.route, target).is_some());
        let (route, scopes, gate) = match core {
            Some(row) => (row.route, row.scopes, row.gate),
            None => (t.verbs.iter())
                .find(|v| bind(&v.decl.route, target).is_some())
                .map(|v| (v.decl.route.as_str(), v.decl.scopes.as_slice(), Gate::None))
                .ok_or_else(|| {
                    Reply::refusal(
                        Code::UnknownRoute,
                        format_args!("no route answers `{target}`"),
                    )
                })?,
        };
        if scopes.contains(&scope) {
            return Ok(gate);
        }
        Err(Reply::refusal(
            Code::Scope,
            crate::wire::routes::refused(route, target, scopes, scope),
        ))
    }

    /// Whether a held verb runs: dispatched, its [`UserEvent::HeldAnswered`]
    /// not yet served.
    #[must_use]
    pub fn holding(&self) -> bool {
        self.running.load(Ordering::SeqCst) > 0
    }

    /// The loop served a [`UserEvent::HeldAnswered`]; called only there.
    pub(crate) fn answered(&self) {
        let _ = (self.running).try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
    }

    /// Whether `target` is a plugin's verb that waits out a trading boot in
    /// flight and runs one at a time (`VerbDecl::held`).
    #[must_use]
    pub fn held(&self, target: &str) -> bool {
        (read(&self.tables).verbs.iter())
            .any(|v| v.decl.held && bind(&v.decl.route, target).is_some())
    }

    /// `GET /read/<path>` for a node a plugin holds; reads stay open whatever
    /// `enabled()` says. A node's refusal is the reply a verb's would be, and
    /// a `{desk}` binding the kernel does not hold is `404 no_node` unread.
    #[must_use]
    pub fn read(&self, path: &str) -> Option<NodeRead> {
        let (read, ctx, id, kept) = {
            let t = read(&self.tables);
            let (n, ctx) = t.node(path)?;
            if let Some(unheld) = self.unheld(&ctx.bindings) {
                return Some(NodeRead::Ready(Err(unheld)));
            }
            let added = t.plugins.get(n.plugin)?.as_ref()?;
            let kept = added.pulled.clone();
            (n.read.clone(), ctx, added.manifest.id.clone(), kept)
        };
        let pull = match read {
            Read::Now(read) => {
                return Some(NodeRead::Ready(read(&ctx)?.map_err(|r| refused(r, &id))));
            }
            Read::Pulled(pull) => pull,
        };
        let at: PulledAt = (
            crate::tree::split_query(path).0.to_string(),
            ctx.query.clone().into_iter().collect(),
        );
        let epoch = {
            let held = pulled(&kept);
            if let Some(value) = held.held(&at) {
                return Some(NodeRead::Ready(Ok(value)));
            }
            held.epoch
        };
        Some(NodeRead::Pulled(Box::pin(async move {
            let value = pull(ctx).await.map_err(|r| refused(r, &id))?;
            pulled(&kept).keep(epoch, at, value.clone());
            Ok(value)
        })))
    }

    /// Plugin `id`'s `changed <path>`: its pulled reads at and under `path`
    /// dropped.
    pub(crate) fn changed(&self, id: PluginId, path: &str) {
        let t = read(&self.tables);
        if let Some(added) = t.plugins.get(id.0).and_then(Option::as_ref) {
            pulled(&added.pulled).drop_under(Some(path));
        }
    }

    /// `GET /describe/<path>` for a node a plugin holds: its line read now,
    /// else its manifest `description`; a process plugin's ends naming it
    /// (constraint C6).
    #[must_use]
    pub fn describe(&self, path: &str) -> Option<String> {
        let (line, describe, ctx, process) = {
            let t = read(&self.tables);
            let (n, ctx) = t.node(path)?;
            let added = t.plugins.get(n.plugin)?.as_ref()?;
            let process = (added.manifest.process.is_some()).then(|| added.manifest.id.clone());
            (n.line.clone(), n.describe.clone(), ctx, process)
        };
        let line = match line {
            Some(line) => line(&ctx)?,
            None => describe,
        };
        Some(match process {
            Some(id) => format!("{line}; computed by {id}, not a Taji study"),
            None => line,
        })
    }

    /// The id of the plugin whose node `path` is, or with `verb` whose verb
    /// binds `path` as [`Self::dispatch`] finds it.
    #[must_use]
    pub fn owner(&self, path: &str, verb: bool) -> Option<String> {
        let t = read(&self.tables);
        let i = if verb {
            (t.verbs.iter())
                .find(|v| bind(&v.decl.route, path).is_some())?
                .plugin
        } else {
            t.node(path)?.0.plugin
        };
        Some(t.plugins.get(i)?.as_ref()?.manifest.id.clone())
    }

    /// The process plugin whose node `path` is, for the agent's next order
    /// to name ([`Served::Plugin`]); `None` for a compiled-in plugin's.
    #[must_use]
    pub fn computed_by(&self, path: &str) -> Option<Served> {
        let t = read(&self.tables);
        let (n, _) = t.node(path)?;
        t.process_plugin(n.plugin)
    }

    /// Each process plugin holding a key `kept` keeps in the core node at
    /// `path`, as [`Self::computed_by`] names one.
    #[must_use]
    pub fn fields_computed_by(&self, path: &str, kept: impl Fn(&str) -> bool) -> Vec<Served> {
        let t = read(&self.tables);
        (t.fields.iter())
            .filter(|f| bind(&f.node, path).is_some() && f.keys.iter().any(|key| kept(key)))
            .filter_map(|f| t.process_plugin(f.plugin))
            .collect()
    }

    /// The id of each plugin, compiled in or not, holding a key `kept` keeps
    /// in the core node at `path`: whose words that node carries.
    #[must_use]
    pub fn field_owners(&self, path: &str, kept: impl Fn(&str) -> bool) -> Vec<String> {
        let t = read(&self.tables);
        (t.fields.iter())
            .filter(|f| bind(&f.node, path).is_some() && f.keys.iter().any(|key| kept(key)))
            .filter_map(|f| Some(t.plugins.get(f.plugin)?.as_ref()?.manifest.id.clone()))
            .collect()
    }

    /// The keys plugins add inside the core node at `path` (`""` the root).
    #[must_use]
    pub fn fields(&self, path: &str) -> Vec<(&'static str, Value)> {
        let (reads, pushed) = {
            let t = read(&self.tables);
            let bound = || (t.fields.iter()).filter_map(|f| Some((f, bind(&f.node, path)?)));
            let reads: Vec<(ReadKeys, Vec<&'static str>, HashMap<String, String>)> = bound()
                .map(|(f, bindings)| (f.read.clone(), f.keys.clone(), bindings))
                .collect();
            let pushed: Vec<(&'static str, Value)> = bound()
                .flat_map(|(f, _)| {
                    let said = &t.said;
                    (f.keys.iter()).filter_map(move |&key| {
                        Some((key, said.value(f.plugin, path, key)?.clone()))
                    })
                })
                .collect();
            (reads, pushed)
        };
        reads
            .into_iter()
            .filter_map(|(read, keys, bindings)| {
                let ctx = NodeCtx {
                    bindings,
                    query: HashMap::new(),
                };
                let mut read = read(&ctx)?;
                Some(
                    keys.into_iter()
                        .filter_map(move |key| Some((key, read.remove(key)?))),
                )
            })
            .flatten()
            .chain(pushed)
            .collect()
    }

    /// Plugin `id`'s pushed `key` on `node`, kept while it declares `key` on
    /// a node `node` binds, of a Desk the list holds; otherwise dropped and
    /// logged once. It frames nothing: the root and a Desk's summary read it.
    pub(crate) fn said_field(&self, id: PluginId, node: &str, key: &str, value: Value) {
        let mut t = write(&self.tables);
        let declared = (t.fields.iter())
            .filter(|f| f.plugin == id.0 && f.keys.contains(&key))
            .find_map(|f| bind(&f.node, node));
        let why = match declared {
            None => "a field it does not declare",
            Some(bindings) if self.unheld(&bindings).is_some() => {
                "a field of a Desk the kernel does not hold"
            }
            Some(_) => return t.said.field(id.0, node, key, value),
        };
        dropped(&mut t, id, why, &format!("`{key}` on `{node}`"));
    }

    /// Plugin `id`'s search of the Desk `desk` replaced, unless the list
    /// does not hold `desk` or the plugin is written: then dropped and
    /// logged once.
    pub(crate) fn said_search(
        &self,
        id: PluginId,
        desk: &str,
        texts: Vec<String>,
        found: Option<String>,
    ) {
        let held = (self.desks.read().unwrap_or_else(PoisonError::into_inner)).contains(desk);
        let mut t = write(&self.tables);
        let why = if !held {
            "a search of a Desk the kernel does not hold"
        } else if written(&t, id) {
            "a written plugin's search"
        } else {
            return t.said.search(id.0, desk, texts, found);
        };
        dropped(&mut t, id, why, desk);
    }

    /// Plugin `id`'s busy items replaced, unless it is written: then dropped
    /// and logged once. Whether the root's `busy` moved.
    pub(crate) fn said_busy(&self, id: PluginId, items: Vec<String>) -> bool {
        let mut t = write(&self.tables);
        if written(&t, id) {
            dropped(&mut t, id, "a written plugin's busy items", "");
            return false;
        }
        t.said.busy(id.0, items)
    }

    /// Plugin `id`'s recorded chains replaced and kept in its [`RECORD`] file,
    /// so the next boot's recorder holds them before the plugin is called: the
    /// host let only a manifest reading `chains` say them.
    pub(crate) fn said_record(&self, id: PluginId, chains: Vec<taji_brokerage::Subject>) {
        let Some(plugin) = (read(&self.tables).plugins.get(id.0))
            .and_then(Option::as_ref)
            .map(|p| p.manifest.id.clone())
        else {
            return;
        };
        if let Some(state) = &self.state_dir {
            let dir = state.join("plugins").join(&plugin);
            let text = serde_json::to_string(&chains).expect("items serialize");
            if let Err(e) =
                std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(RECORD), text))
            {
                log::warn!("plugin {plugin}: its recorded chains are not kept: {e}");
            }
        }
        write(&self.tables).records.insert(plugin, chains);
    }

    /// Every item whose chain a plugin in place whose `enabled()` is `Ok` asked
    /// the recorder to hold, its [`RECORD`] file read at its first ask.
    #[must_use]
    pub fn recorded(&self) -> Vec<taji_brokerage::Subject> {
        let seated: Vec<(Manifest, Arc<dyn Plugin>)> = (read(&self.tables).added())
            .map(|(_, p)| (p.manifest.clone(), p.plugin.clone()))
            .collect();
        let mut out = Vec::new();
        for (manifest, plugin) in seated {
            if self.enabled(&*plugin, &manifest).is_err() {
                continue;
            }
            let id = manifest.id;
            let held = read(&self.tables).records.get(&id).cloned();
            let chains = held.unwrap_or_else(|| {
                let kept: Vec<taji_brokerage::Subject> = (self.state_dir.as_ref())
                    .and_then(|s| std::fs::read(s.join("plugins").join(&id).join(RECORD)).ok())
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default();
                write(&self.tables).records.insert(id, kept.clone());
                kept
            });
            out.extend(chains);
        }
        out
    }

    /// Everything plugin `id` pushed, and every pulled read of its nodes,
    /// dropped. Whether its busy items were.
    pub(crate) fn said_cleared(&self, id: PluginId) -> bool {
        let mut t = write(&self.tables);
        if let Some(added) = t.plugins.get(id.0).and_then(Option::as_ref) {
            pulled(&added.pulled).drop_under(None);
        }
        t.said.clear(id.0)
    }

    /// Whether a plugin unseated or replaced since the last ask took busy
    /// items with it, which the loop frames at [`UserEvent::PluginsMoved`].
    pub(crate) fn vacated_busy(&self) -> bool {
        write(&self.tables).said.vacated_busy()
    }

    /// The root's `busy`: each plugin's pushed items, `<id>: ` first, in
    /// seat order.
    #[must_use]
    pub fn busy(&self) -> Vec<String> {
        let t = read(&self.tables);
        (t.said.busy_items())
            .filter_map(|(i, items)| Some((&t.plugins.get(i)?.as_ref()?.manifest.id, items)))
            .flat_map(|(id, items)| items.iter().map(move |item| format!("{id}: {item}")))
            .collect()
    }

    /// Each plugin's search texts for the Desk `desk`, and what its ranked
    /// row shows, keyed by the plugin's id.
    #[must_use]
    pub fn searched(&self, desk: &str) -> (Vec<String>, Vec<(String, String)>) {
        let t = read(&self.tables);
        let mut found = (Vec::new(), Vec::new());
        for (i, texts, words) in t.said.searched(desk) {
            found.0.extend_from_slice(texts);
            if let (Some(words), Some(Some(p))) = (words, t.plugins.get(i)) {
                found.1.push((p.manifest.id.clone(), words.to_string()));
            }
        }
        found
    }

    /// The indicator catalog: every plugin's native definitions and scripts
    /// in the order registered, each enabled while its plugin is.
    #[must_use]
    pub fn indicators(&self) -> taji_indicators_host::IndicatorHost {
        let defs = {
            let t = read(&self.tables);
            (t.indicators.iter())
                .map(|&(i, def)| (def, owner(&t, i)))
                .collect()
        };
        taji_indicators_host::IndicatorHost::new(defs, self.scripts(), self.layers())
    }

    /// Every plugin's `[[ui.layers]]` now, each with its product's words and
    /// model, under their owners: what
    /// [`taji_indicators_host::IndicatorHost::replug`] takes beside the scripts.
    #[must_use]
    pub fn layers(&self) -> Vec<(taji_indicators_host::Layer, taji_indicators_host::Owner)> {
        let t = read(&self.tables);
        (t.added())
            .flat_map(|(i, p)| {
                let m = &p.manifest;
                let product = |layer: &taji_plugin::UiLayer| {
                    (m.products.iter()).find(|d| format!("{}.{}", m.id, d.name) == layer.product)
                };
                (m.ui.iter().flat_map(|ui| &ui.layers)).map(move |decl| {
                    let d = product(decl).expect("a layer's product is its plugin's");
                    let layer = taji_indicators_host::Layer {
                        decl: decl.clone(),
                        words: d.words.clone(),
                        model: d.model.clone(),
                    };
                    (layer, i)
                })
            })
            .map(|(layer, i)| (layer, owner(&t, i)))
            .collect()
    }

    /// Every plugin's scripts now, under their owners: what
    /// [`taji_indicators_host::IndicatorHost::replug`] takes once a seat moved them.
    #[must_use]
    pub fn scripts(
        &self,
    ) -> Vec<(
        taji_indicators_host::customs::Version,
        taji_indicators_host::Owner,
    )> {
        let t = read(&self.tables);
        (t.scripts.iter())
            .map(|(i, version)| (version.clone(), owner(&t, *i)))
            .collect()
    }

    /// Every plugin's manifest, in slot order.
    #[must_use]
    pub fn manifests(&self) -> Vec<Manifest> {
        (read(&self.tables).added())
            .map(|(_, p)| p.manifest.clone())
            .collect()
    }

    /// Every plugin's id, version and how it came, in slot order.
    #[must_use]
    pub fn seated(&self) -> Vec<(String, String, PluginSource)> {
        (read(&self.tables).added())
            .map(|(_, p)| {
                (
                    p.manifest.id.clone(),
                    p.manifest.version.clone(),
                    p.row.source,
                )
            })
            .collect()
    }

    /// The written plugin seated as the server of `product`, `<id>.<name>`:
    /// `<id>@<N>`, the version seated, its hosts and those its seat added.
    #[must_use]
    pub fn written(&self, product: &str) -> Option<(String, Vec<String>, Vec<String>)> {
        let (id, name) = product.split_once('.')?;
        let t = read(&self.tables);
        let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
        if !p.manifest.products.iter().any(|d| d.name == name) {
            return None;
        }
        let w = p.row.written.as_ref()?;
        Some((
            format!("{id}@{}", w.seated?),
            w.hosts.clone(),
            w.added.clone(),
        ))
    }

    /// What the panes of the seated plugin `id` were granted to read
    /// ([`Manifest::ui_reads`]); none for one not seated or with no `[ui]`.
    #[must_use]
    pub fn pane_reads(&self, id: &str) -> Option<Vec<String>> {
        let t = read(&self.tables);
        let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
        p.manifest.ui.is_some().then(|| p.manifest.ui_reads())
    }

    /// Every plugin's `(id, about)` where its manifest declares one, in slot order.
    #[must_use]
    pub fn abouts(&self) -> Vec<(String, String)> {
        (read(&self.tables).added())
            .filter_map(|(_, p)| Some((p.manifest.id.clone(), p.manifest.about.clone()?)))
            .collect()
    }

    /// The ids of the plugins this build added.
    #[must_use]
    pub fn shipped(&self) -> Vec<String> {
        (read(&self.tables).added())
            .filter(|(_, p)| p.row.source == PluginSource::Build)
            .map(|(_, p)| p.manifest.id.clone())
            .collect()
    }

    /// `plugin`'s `enabled()`, then its sources' Python workers' status: an
    /// in-kernel source on a worker the sandbox refuses serves no read.
    fn enabled(&self, plugin: &dyn Plugin, manifest: &Manifest) -> Result<(), String> {
        plugin.enabled()?;
        let Some(workers) = &self.python else {
            return Ok(());
        };
        (manifest.sources.iter()).try_for_each(|source| workers.status(&source.id))
    }

    /// Every plugin's manifest whose `enabled()` is `Ok` now, in slot order.
    #[must_use]
    pub fn enabled_manifests(&self) -> Vec<Manifest> {
        let added: Vec<(Arc<dyn Plugin>, Manifest)> = (read(&self.tables).added())
            .map(|(_, p)| (p.plugin.clone(), p.manifest.clone()))
            .collect();
        (added.into_iter())
            .filter(|(plugin, m)| self.enabled(&**plugin, m).is_ok())
            .map(|(_, m)| m)
            .collect()
    }

    /// The package directory and manifest of the plugin `id` names, while it
    /// declares `[ui]` and its `enabled()` is `Ok` (a hosted plugin's, its
    /// process's status): what `GET /plugin/<id>/…` serves.
    #[must_use]
    pub fn ui(&self, id: &str) -> Option<(PathBuf, Manifest)> {
        let (plugin, code, manifest) = {
            let t = read(&self.tables);
            let (_, p) =
                (t.added()).find(|(_, p)| p.manifest.id == id && p.manifest.ui.is_some())?;
            (p.plugin.clone(), p.code.clone()?, p.manifest.clone())
        };
        self.enabled(&*plugin, &manifest).ok()?;
        Some((code, manifest))
    }

    /// The package directory of the draft seated under `id`: a written plugin
    /// with no version stored (`written::provisional`).
    pub(crate) fn draft(&self, id: &str) -> Option<PathBuf> {
        let t = read(&self.tables);
        let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
        let unstored = p.row.written.as_ref()?.head.is_none();
        unstored.then(|| p.code.clone())?
    }

    /// `id`'s declared mark: its file's bytes, and the decl. Any seated
    /// plugin's, enabled or not, or a switchable one's left out.
    #[must_use]
    pub fn mark(&self, id: &str) -> Option<(Cow<'static, [u8]>, MarkDecl)> {
        let t = read(&self.tables);
        let (mark, m) = match t.added().find(|(_, p)| p.manifest.id == id) {
            Some((_, p)) => (&p.mark, &p.manifest),
            None => t.left.get(id).map(|l| (&l.mark, &l.manifest))?,
        };
        Some((mark.clone()?, m.mark.clone()?))
    }

    /// The file of `id`'s `n`th declared shot, at most
    /// [`taji_plugin::SHOT_BYTES`]: read off its package at each ask, never
    /// held. Any seated plugin's, enabled or not.
    #[must_use]
    pub fn shot(&self, id: &str, n: usize) -> Option<PathBuf> {
        let t = read(&self.tables);
        let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
        let path = (p.code.as_ref()?).join(&p.manifest.details.as_ref()?.shots.get(n)?.file);
        let small = std::fs::metadata(&path)
            .is_ok_and(|file| file.is_file() && file.len() <= taji_plugin::SHOT_BYTES);
        small.then_some(path)
    }

    /// Whether `kind`, `<plugin id>.<word>`, is a `[[ui.panes]]` row of the
    /// seated plugin `<plugin id>` while its `enabled()` is `Ok`, installed
    /// or compiled in.
    #[must_use]
    pub fn pane_kind(&self, kind: &str) -> bool {
        let Some((id, _)) = kind.split_once('.') else {
            return false;
        };
        let (plugin, manifest) = {
            let t = read(&self.tables);
            let Some((_, p)) = t.added().find(|(_, p)| p.manifest.id == id) else {
                return false;
            };
            let declared = (p.manifest.ui.iter()).any(|ui| ui.panes.iter().any(|p| p.kind == kind));
            if !declared {
                return false;
            }
            (p.plugin.clone(), p.manifest.clone())
        };
        self.enabled(&*plugin, &manifest).is_ok()
    }

    /// `GET /read/plugins`: one row per plugin, `enabled` read now, its
    /// layers' and panes' readiness judged against `world` (one seated on
    /// your consent carries it), then one per bundled plugin waiting for your
    /// consent, then one per refused plugin, then one per switchable plugin
    /// out of the registry.
    #[must_use]
    pub fn rows(&self, world: &readiness::World) -> Vec<Listed> {
        let t = read(&self.tables);
        let added: Vec<(Arc<dyn Plugin>, Manifest, Listed)> = (t.added())
            .map(|(i, p)| {
                let m = &p.manifest;
                let row = Listed {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    version: m.version.clone(),
                    free: m.free,
                    terms: m.terms.clone(),
                    kind: p.kind,
                    mark: p.mark_row.clone(),
                    card: m.card.as_ref().map(PluginCard::from),
                    details: details_row(m, p.code.is_some()),
                    source: p.row.source,
                    publisher: p.row.publisher.clone(),
                    sandbox: p.row.sandbox.clone(),
                    enabled: false,
                    reason: None,
                    written: p.row.written.clone(),
                    // Seated on your consent: the consent given, by which the window draws its switch.
                    consent: (p.row.source == PluginSource::Build)
                        .then(|| t.consents.get(&m.id))
                        .flatten()
                        .map(|b| PluginConsent {
                            lines: b.consent.lines.clone(),
                            digest: b.consent.digest.clone(),
                        }),
                    relaunch: None,
                    live: None,
                    orders: m.orders.is_some(),
                    sidecars: listing::sidecars(m),
                    data_budget: Decimal::ZERO,
                    spent_usd: Decimal::ZERO,
                    desk_records: m.desk_records,
                    notices: m.notices,
                    claims: m.claims.clone(),
                    verbs: (t.verbs.iter())
                        .filter(|v| v.plugin == i)
                        .map(|v| PluginVerb::from(&v.decl))
                        .collect(),
                    nodes: (t.nodes.iter())
                        .filter(|n| n.plugin == i)
                        .map(|n| n.path.clone())
                        .collect(),
                    fields: (t.fields.iter())
                        .filter(|f| f.plugin == i)
                        .flat_map(|f| f.keys.iter().map(move |key| (f.node.as_str(), *key)))
                        .map(|(node, key)| PluginField {
                            node: node.to_string(),
                            key: key.to_string(),
                            description: (m.fields.iter())
                                .find(|d| d.node == node && d.key == key)
                                .map(|d| d.description.clone())
                                .unwrap_or_default(),
                        })
                        .collect(),
                    skill: m.skill.clone(),
                    indicators: m.indicators.iter().map(|i| i.name.clone()).collect(),
                    products: products(m),
                    layers: layers_of(m, world),
                    panes: compiled_panes(m, p.ui.as_ref()),
                    ui: p.ui.clone().map(|ui| PluginUi {
                        panes: panes_of(m, ui.panes, world),
                        ..ui
                    }),
                };
                (p.plugin.clone(), p.manifest.clone(), row)
            })
            .collect();
        let seated: BTreeSet<&str> = t.added().map(|(_, p)| p.manifest.id.as_str()).collect();
        let waiting = (t.consents.values())
            .filter(|b| !seated.contains(b.manifest.id.as_str()))
            .map(|b| {
                (
                    &b.manifest,
                    "consent".to_string(),
                    PluginSource::Build,
                    Some(&b.consent),
                    listing::sidecars(&b.manifest),
                    None,
                )
            });
        // A refused or left plugin runs nothing, so it lists no helper.
        let refused = (t.refused.iter())
            .map(|(m, reason, source)| (m, reason, *source))
            .chain((t.unread.iter()).map(|(m, reason)| (m, reason, PluginSource::Dev)))
            .map(|(m, reason, source)| (m, reason.clone(), source, None, Vec::new(), None));
        // A left plugin lists what its manifest declares, as declared: none of it is seated.
        let left = (t.left.values()).map(|l| {
            let (m, source) = (&l.manifest, PluginSource::Build);
            (m, DISABLED.to_string(), source, None, Vec::new(), Some(l))
        });
        let refused: Vec<Listed> = (waiting.chain(refused).chain(left))
            .map(|(m, reason, source, consent, sidecars, left)| Listed {
                id: m.id.clone(),
                name: m.name.clone(),
                version: m.version.clone(),
                free: m.free,
                terms: m.terms.clone(),
                kind: PluginKind::Data,
                mark: left.and_then(|_| mark_row(m)),
                card: m.card.as_ref().map(PluginCard::from),
                details: details_row(m, false),
                source,
                publisher: None,
                sandbox: None,
                enabled: false,
                reason: Some(reason),
                written: None,
                consent: consent.map(|c| PluginConsent {
                    lines: c.lines.clone(),
                    digest: c.digest.clone(),
                }),
                relaunch: None,
                live: None,
                orders: m.orders.is_some(),
                sidecars,
                data_budget: Decimal::ZERO,
                spent_usd: Decimal::ZERO,
                desk_records: m.desk_records,
                notices: m.notices,
                claims: m.claims.clone(),
                verbs: Vec::new(),
                nodes: Vec::new(),
                fields: Vec::new(),
                skill: Vec::new(),
                indicators: Vec::new(),
                products: Vec::new(),
                layers: left.map_or_else(Vec::new, |_| layers_of(m, world)),
                panes: left.map_or_else(Vec::new, |l| compiled_panes(m, l.ui.as_ref())),
                ui: left.and_then(|l| l.ui.clone()).map(|ui| PluginUi {
                    panes: panes_of(m, ui.panes, world),
                    ..ui
                }),
            })
            .collect();
        drop(t);
        let added = added.into_iter().map(|(plugin, manifest, mut row)| {
            match self.enabled(&*plugin, &manifest) {
                Ok(()) => row.enabled = true,
                Err(reason) => row.reason = Some(reason),
            }
            row
        });
        added.chain(refused).collect()
    }

    /// `GET /describe/plugins`.
    #[must_use]
    pub fn line(&self) -> String {
        let (plugins, refused, verbs) = {
            let t = read(&self.tables);
            let plugins: Vec<(Arc<dyn Plugin>, Manifest)> = (t.added())
                .map(|(_, p)| (p.plugin.clone(), p.manifest.clone()))
                .collect();
            let waiting = (t.consents.keys())
                .filter(|id| !t.added().any(|(_, p)| p.manifest.id == **id))
                .count();
            (
                plugins,
                t.refused.len() + t.unread.len() + t.left.len() + waiting,
                t.verbs.len(),
            )
        };
        let on = (plugins.iter())
            .filter(|(p, m)| self.enabled(&**p, m).is_ok())
            .count();
        format!(
            "{} plugins, {on} enabled, {verbs} verbs",
            plugins.len() + refused
        )
    }

    /// Every plugin's skill fragments, `(id, path, body)` in slot order.
    #[must_use]
    pub fn skill(&self) -> Vec<(String, String, Cow<'static, str>)> {
        let t = read(&self.tables);
        (t.skill.iter())
            .filter_map(|(i, path, body)| {
                let id = &t.plugins.get(*i)?.as_ref()?.manifest.id;
                Some((id.clone(), path.clone(), body.clone()))
            })
            .collect()
    }

    /// `references/plugins.md` for the laid skill: each plugin's routes and
    /// the bridge tool that calls each, in the route table's own shape.
    #[must_use]
    pub fn references(&self) -> String {
        let mut out = String::from(
            "# Plugins\n\nEvery route a plugin of this build adds to the wire, and the tool that calls it (`describe {route}` for its body). A plugin whose `enabled` is false answers its verbs `403 plugin_disabled {reason}`; its nodes still read.\n",
        );
        let t = read(&self.tables);
        for (i, p) in t.added() {
            let m = &p.manifest;
            out.push_str(&format!(
                "\n## {} {}\n\n| Route | Tool | Answer |\n|---|---|---|\n",
                m.id, m.version
            ));
            for n in t.nodes.iter().filter(|n| n.plugin == i) {
                out.push_str(&format!(
                    "| `GET /read/{}` | `read` | {} |\n",
                    n.path, n.describe
                ));
            }
            for f in &m.fields {
                let route = if f.node.is_empty() {
                    "`GET /`".to_string()
                } else {
                    format!("`GET /read/{}`", f.node)
                };
                out.push_str(&format!(
                    "| {route} `{}` | `read` | {} |\n",
                    f.key, f.description
                ));
            }
            for v in t.verbs.iter().filter(|v| v.plugin == i) {
                let answer = match v.decl.answers {
                    Answers::Direct => "200",
                    Answers::Changes => "202 `{node}`, the outcome `changed` there",
                };
                out.push_str(&format!(
                    "| `POST /verb/{}` | `commit` | {answer} — {} |\n",
                    v.decl.route, v.decl.description
                ));
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use taji_plugin::async_trait;

    use super::*;

    /// `registry`'s `GET /read/plugins` rows as the wire prints them.
    pub(crate) fn rows_of(registry: &Registry) -> Value {
        crate::wire::to_wire(registry.rows(&readiness::World::now(registry)))
    }

    /// What a node read now serves; a node that refuses or pulls panics.
    fn value(registry: &Registry, path: &str) -> Option<Value> {
        registry.read(path).map(|read| now(read).expect("a value"))
    }

    /// A node read answered now; a pull panics.
    fn now(read: NodeRead) -> Result<Value, Reply> {
        match read {
            NodeRead::Ready(read) => read,
            NodeRead::Pulled(_) => panic!("a pull"),
        }
    }

    /// A layer whose product every source reads at `history` says it
    /// streams not, so the window opens no stream the hub would refuse; one
    /// read `live` says it does.
    #[test]
    fn a_history_only_products_layer_says_it_streams_not() {
        let gex = include_str!("../../../../plugins/taji-gex/taji-plugin.toml");
        let gex = Manifest::try_parse(gex).expect("parses");
        let taji = Manifest::parse(include_str!("sessions.toml"));
        let world = readiness::World::default();
        let streams = |m: &Manifest| {
            (layers_of(m, &world).into_iter())
                .map(|layer| (layer.decl.id, layer.streams))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            streams(&taji),
            [
                ("taji.session_levels".to_owned(), false),
                ("taji.path_bands".to_owned(), false),
                ("taji.path_fan".to_owned(), false),
            ]
        );
        assert!(
            streams(&gex).iter().all(|(_, on)| *on),
            "{:?}",
            streams(&gex)
        );
    }

    #[test]
    fn a_figures_product_row_says_its_figures() {
        let flow = include_str!("../../../../plugins/taji-orderflow/taji-plugin.toml");
        let flow = Manifest::try_parse(flow).expect("parses");
        let rows = crate::wire::to_wire(products(&flow));
        let figures = |product: &str| {
            let rows = rows.as_array().expect("rows");
            let row = rows.iter().find(|r| r["product"] == product);
            row.expect("listed").get("figures").cloned()
        };
        assert_eq!(
            figures("taji-orderflow.footprint"),
            Some(json!("footprint"))
        );
        assert_eq!(figures("taji-orderflow.prints"), Some(Value::Null));
    }

    struct Waved;

    const HELLO: &str = r#"
id = "hello"
name = "Hello"
version = "0.1.0"
skill = ["SKILL.md"]

[[kernel.verbs]]
route = "hello/wave"
name = "hello_wave"
scopes = ["local", "agent", "page"]
description = "Wave."
schema = { type = "object", properties = {} }

[[kernel.nodes]]
path = "hello"
description = "the waves so far"

[[kernel.nodes]]
path = "desk/{desk}/hello"
description = "a desk's waves"

[[kernel.fields]]
node = ""
key = "hello_waves"
description = "the waves, on the root"
"#;

    struct Wave;
    #[async_trait]
    impl taji_plugin::Verb for Wave {
        async fn call(&self, call: Call, cx: &Cx) -> Result<Value, Refusal> {
            cx.post(Waved);
            Ok(json!({"node": "hello", "args": call.args, "by": call.by}))
        }
    }

    #[derive(Default)]
    struct Hello {
        off: bool,
        waves: Arc<Mutex<u64>>,
    }

    impl Plugin for Hello {
        fn manifest(&self) -> Manifest {
            Manifest::parse(HELLO)
        }
        fn enabled(&self) -> Result<(), String> {
            if self.off {
                Err("off".to_string())
            } else {
                Ok(())
            }
        }
        fn build(&self, k: &mut Build) {
            k.verb("hello/wave", Wave);
            let waves = self.waves.clone();
            k.node("hello", move |_| {
                Some(Ok(json!({"waves": *waves.lock().unwrap()})))
            });
            let waves = self.waves.clone();
            k.node("desk/{desk}/hello", move |ctx| {
                Some(Ok(
                    json!({"desk": ctx.desk(), "waves": *waves.lock().unwrap()}),
                ))
            });
            let waves = self.waves.clone();
            k.field("", "hello_waves", move |_| {
                Some(json!(*waves.lock().unwrap()))
            });
            k.skill("SKILL.md", "## Hello\n\n`hello_wave` waves.\n");
        }
        fn on_event(&self, event: &dyn Any, emit: &mut Emit) {
            if event.is::<Waved>() {
                *self.waves.lock().unwrap() += 1;
                emit.changed("hello");
            }
        }
    }

    fn registry(off: bool) -> (Registry, Arc<Hello>, std::sync::mpsc::Receiver<UserEvent>) {
        let (wake, lanes) = crate::data::wake_lanes();
        let hello = Arc::new(Hello {
            off,
            ..Hello::default()
        });
        let mut registry = Registry::default();
        registry.add(hello.clone(), &wake, None);
        (registry, hello, lanes.events)
    }

    /// `POST /verb/<target>` as the wire answers it: run on a runtime, settled.
    fn call(registry: &Registry, target: &str, body: &[u8]) -> Option<Reply> {
        call_by(registry, target, body, Scope::Local)
    }

    fn call_by(registry: &Registry, target: &str, body: &[u8], by: Scope) -> Option<Reply> {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let spawn = move |work| {
            handle.spawn(work);
        };
        registry
            .dispatch(target, body, by, &spawn)
            .map(Reply::settled)
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    #[test]
    fn a_verb_dispatches_posts_its_event_and_the_handler_frames_the_node() {
        let (registry, hello, events) = registry(false);
        let reply = call(&registry, "hello/wave", b"{\"hand\": \"left\"}").expect("held");
        assert_eq!(reply.status, 200);
        assert_eq!(body(&reply)["args"], json!({"hand": "left"}));
        let UserEvent::Plugin(id, event) = events.try_recv().expect("posted") else {
            panic!("not a plugin event")
        };
        assert_eq!(id, PluginId(0));
        let mut emit = Emit::default();
        registry
            .plugin(id)
            .expect("hello")
            .on_event(event.0.as_ref(), &mut emit);
        assert_eq!(
            emit.frames(),
            vec![taji_plugin::Frame::Changed("hello".into())]
        );
        assert_eq!(*hello.waves.lock().unwrap(), 1);
        assert_eq!(value(&registry, "hello"), Some(json!({"waves": 1})));
        assert_eq!(registry.fields(""), vec![("hello_waves", json!(1))]);
    }

    #[test]
    fn a_disabled_plugins_verb_is_403_and_its_nodes_still_read() {
        let (registry, _, events) = registry(true);
        let reply = call(&registry, "hello/wave", b"{}").expect("held");
        assert_eq!(reply.status, 403);
        let body = body(&reply);
        assert_eq!(body["error"], "plugin_disabled");
        assert_eq!(body["plugin"], "hello");
        assert_eq!(body["reason"], "off");
        assert!(events.try_recv().is_err(), "nothing posted");
        assert_eq!(value(&registry, "hello"), Some(json!({"waves": 0})));
        assert_eq!(rows_of(&registry)[0]["enabled"], false);
        assert_eq!(rows_of(&registry)[0]["reason"], "off");
    }

    #[test]
    fn a_verb_is_told_whose_token_called() {
        let (registry, _hello, _events) = registry(false);
        for (by, word) in [(Scope::Page, "page"), (Scope::Agent, "agent")] {
            let reply = call_by(&registry, "hello/wave", b"{}", by).expect("held");
            assert_eq!(body(&reply)["by"], word);
        }
    }

    #[test]
    fn an_empty_body_is_an_empty_object_and_any_other_non_object_is_400() {
        let (registry, _, events) = registry(false);
        let reply = call(&registry, "hello/wave", b"").expect("held");
        assert_eq!(
            (reply.status, body(&reply)["args"].clone()),
            (200, json!({}))
        );
        events.try_recv().expect("posted");
        for bad in [&b"[]"[..], b"1", b"{"] {
            let reply = call(&registry, "hello/wave", bad).expect("held");
            assert_eq!(reply.status, 400);
            assert_eq!(
                body(&reply),
                json!({"error": "bad_args", "reason": "the body is not a JSON object"})
            );
        }
        assert!(events.try_recv().is_err(), "no handler ran");
    }

    struct Grumpy;
    struct No;
    struct Boom;
    #[async_trait]
    impl taji_plugin::Verb for No {
        async fn call(&self, _: Call, _: &Cx) -> Result<Value, Refusal> {
            Err(Refusal::new(409, "grumpy", "not today"))
        }
    }
    #[async_trait]
    impl taji_plugin::Verb for Boom {
        async fn call(&self, _: Call, _: &Cx) -> Result<Value, Refusal> {
            panic!("boom")
        }
    }
    impl Plugin for Grumpy {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"
id = "grumpy"
name = "Grumpy"
version = "0.1.0"

[[kernel.verbs]]
route = "grumpy/no"
name = "grumpy_no"
scopes = ["local", "agent", "page"]
description = "Refuses."
schema = { type = "object" }
answers = "changes"

[[kernel.verbs]]
route = "grumpy/boom"
name = "grumpy_boom"
scopes = ["local", "agent", "page"]
description = "Panics."
schema = { type = "object" }
"#,
            )
        }
        fn build(&self, k: &mut Build) {
            k.verb("grumpy/no", No);
            k.verb("grumpy/boom", Boom);
        }
    }

    #[test]
    fn a_plugin_declaring_orders_lists_orders_true_and_one_without_false() {
        let head = "name = \"P\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n";
        let orders = "\n[orders]\nclasses = [\"equity\"]\nkinds = [\"limit\"]\nreprice = false\nruns = [\"child\"]\n";
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (id, extra) in [("orderly", orders), ("quiet", "")] {
            let dir = plugins.path().join(id);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(
                dir.join("taji-plugin.toml"),
                format!("id = \"{id}\"\n{head}{extra}"),
            )
            .unwrap();
            std::fs::write(dir.join("bin"), "").unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let orders = |id: &str| {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .map(|r| r["orders"].clone())
        };
        assert_eq!(orders("orderly"), Some(json!(true)), "{rows}");
        assert_eq!(orders("quiet"), Some(json!(false)), "{rows}");
    }

    #[test]
    fn a_refusal_names_the_plugin_and_a_panicking_verb_answers_503() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Grumpy), &wake, None);
        let reply = call(&registry, "grumpy/no", b"{}").expect("held");
        assert_eq!(reply.status, 409);
        assert_eq!(
            body(&reply),
            json!({"error": "grumpy", "reason": "not today", "plugin": "grumpy"})
        );
        let reply = call(&registry, "grumpy/boom", b"{}").expect("held");
        assert_eq!(reply.status, 503);
        assert_eq!(body(&reply)["error"], "no_answer");
        assert_eq!(rows_of(&registry)[0]["verbs"][0]["answers"], "changes");
    }

    struct Quiet;
    struct Hush;
    #[async_trait]
    impl taji_plugin::Verb for Hush {
        async fn call(&self, _: Call, _: &Cx) -> Result<Value, Refusal> {
            Ok(json!({"hushed": true}))
        }
    }
    impl Plugin for Quiet {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"
id = "quiet"
name = "Quiet"
version = "0.1.0"

[[kernel.verbs]]
route = "quiet/hush"
description = "Hushes."
schema = { type = "object" }
"#,
            )
        }
        fn build(&self, k: &mut Build) {
            k.verb("quiet/hush", Hush);
        }
    }

    #[test]
    fn a_verb_with_no_name_is_routed_and_listed_without_one() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Quiet), &wake, None);
        let reply = call(&registry, "quiet/hush", b"{}").expect("held");
        assert_eq!((reply.status, body(&reply)), (200, json!({"hushed": true})));
        let verb = &rows_of(&registry)[0]["verbs"][0];
        assert_eq!(verb["route"], "quiet/hush");
        assert!(verb.get("name").is_none(), "{verb}");
        let refs = registry.references();
        assert!(
            refs.contains("| `POST /verb/quiet/hush` | `commit` | 200 — Hushes. |"),
            "{refs}"
        );
    }

    #[test]
    fn routes_bind_their_segments_and_nothing_else() {
        let (registry, _, _) = registry(false);
        assert!(call(&registry, "hello", b"").is_none());
        assert!(call(&registry, "hello/wave/more", b"").is_none());
        assert!(call(&registry, "desks/new", b"").is_none());
        registry.seed(["abc".to_string()]);
        let read = value(&registry, "desk/abc/hello").expect("bound");
        assert_eq!(read["desk"], "abc");
        assert!(value(&registry, "desk//hello").is_none());
        assert_eq!(
            registry.describe("hello").as_deref(),
            Some("the waves so far")
        );
        assert!(registry.describe("hi").is_none());
    }

    /// `(status, error, reason)` of what `admits` refused.
    fn refused(registry: &Registry, target: &str, scope: Scope) -> (u16, Value, Value) {
        let reply = registry.admits(target, scope).expect_err("refused");
        let body = body(&reply);
        (reply.status, body["error"].clone(), body["reason"].clone())
    }

    #[test]
    fn a_verb_admits_the_scopes_it_names() {
        use Scope::{Agent, Local, Page, Sheet};
        let (mut registry, _, _) = registry(false);
        let (wake, _) = crate::data::wake_lanes();
        registry.add(Arc::new(Quiet), &wake, None);
        let scope = |reason: &str| (403, json!("scope"), json!(reason));
        for by in [Local, Page] {
            registry.admits("quiet/hush", by).expect("the default");
        }
        assert_eq!(
            refused(&registry, "quiet/hush", Agent),
            scope(
                "`quiet/hush` answers local or page, not agent: the user does it in Taji's window"
            )
        );
        for by in [Local, Agent, Page] {
            assert!(matches!(registry.admits("hello/wave", by), Ok(Gate::None)));
        }
        for (verb, named) in [
            ("quiet/hush", "local or page"),
            ("hello/wave", "local, agent or page"),
        ] {
            assert_eq!(
                refused(&registry, verb, Sheet),
                scope(&format!("`{verb}` answers {named}, not sheet"))
            );
        }
        registry
            .admits("link/vault/unlock", Sheet)
            .expect("a core row");
        assert!(matches!(
            registry.admits("trading/taji_sim/draft/place", Agent),
            Ok(Gate::Policy)
        ));
        assert_eq!(
            refused(&registry, "trading/taji_sim/draft/place", Sheet),
            scope("`trading/{account}/draft/place` answers local, agent or page, not sheet")
        );
    }

    #[test]
    fn an_unlisted_target_is_no_route() {
        let (registry, _, _) = registry(false);
        for target in [
            "nope/nope",
            "hello",
            "hello/wave/more",
            "plugins/nope",
            "nope/held",
            "link/nope/go",
        ] {
            for by in [Scope::Local, Scope::Agent, Scope::Page, Scope::Sheet] {
                assert_eq!(
                    refused(&registry, target, by),
                    (
                        404,
                        json!("unknown_route"),
                        json!(format!("no route answers `{target}`"))
                    )
                );
            }
        }
    }

    #[test]
    fn the_rows_and_the_references_carry_every_descriptor() {
        let (registry, _, _) = registry(false);
        let rows = rows_of(&registry);
        assert_eq!(rows[0]["id"], "hello");
        assert_eq!(rows[0]["verbs"][0]["name"], "hello_wave");
        assert_eq!(rows[0]["verbs"][0]["route"], "hello/wave");
        assert_eq!(rows[0]["verbs"][0]["answers"], "direct");
        assert_eq!(rows[0]["nodes"][1], "desk/{desk}/hello");
        assert_eq!(rows[0]["skill"][0], "SKILL.md");
        assert_eq!(registry.line(), "1 plugins, 1 enabled, 1 verbs");
        let refs = registry.references();
        assert!(
            refs.contains("| `POST /verb/hello/wave` | `commit` | 200 — Wave. |"),
            "{refs}"
        );
        assert!(
            refs.contains("| `GET /read/hello` | `read` | the waves so far |"),
            "{refs}"
        );
        assert!(
            refs.contains("| `GET /` `hello_waves` | `read` | the waves, on the root |"),
            "{refs}"
        );
        assert_eq!(
            registry.skill(),
            vec![(
                "hello".to_string(),
                "SKILL.md".to_string(),
                Cow::Borrowed("## Hello\n\n`hello_wave` waves.\n")
            )]
        );
    }

    struct Termed;
    impl Plugin for Termed {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"termed\"\nname = \"Termed\"\nversion = \"0.1.0\"\nterms = \"Its terms.\"\n",
            )
        }
        fn build(&self, _: &mut Build) {}
    }

    #[test]
    fn a_row_carries_its_manifests_terms() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Termed), &wake, None);
        registry.add(Arc::new(Hello::default()), &wake, None);
        let rows = rows_of(&registry);
        assert_eq!(rows[0]["terms"], "Its terms.", "{rows}");
        assert!(rows[1].get("terms").is_none(), "{rows}");
    }

    /// `fold_of` answers a `figures` product's fold with its figures, and another's without.
    #[test]
    fn a_figures_products_fold_has_its_figures() {
        let manifest = Manifest::parse(
            "id = \"folds\"\nname = \"F\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"f\"]\n\n[[products]]\nname = \"footprint\"\ndescription = \"F.\"\nshape = \"cells\"\nfigures = \"footprint\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"span_ms\", type = \"int\" }, { name = \"price\", type = \"list<decimal>\" }, { name = \"value\", type = \"list<float>\", fold = \"sum\" }, { name = \"buy\", type = \"list<float>\", fold = \"sum\" }, { name = \"sell\", type = \"list<float>\", fold = \"sum\" }]\n\n[[products]]\nname = \"book\"\ndescription = \"B.\"\nshape = \"cells\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"span_ms\", type = \"int\" }, { name = \"price\", type = \"list<decimal>\" }, { name = \"value\", type = \"list<float>\" }]\n",
        );
        set_product_words("folds", Some(&manifest));
        let (fold, sum, figures) = fold_of("folds.footprint").unwrap();
        assert_eq!(
            (fold, &sum[..], figures),
            (
                Fold::Cells,
                &["value".to_string(), "buy".into(), "sell".into()][..],
                Some(taji_plugin::Figures::Footprint)
            )
        );
        let (fold, sum, figures) = fold_of("folds.book").unwrap();
        assert_eq!((fold, sum.is_empty(), figures), (Fold::Cells, true, None));
        set_product_words("folds", None);
    }

    struct Squatter(Vec<String>);
    impl Plugin for Squatter {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"squatter\"\nname = \"Squatter\"\nversion = \"0.1.0\"\nclaims = {:?}\n",
                self.0
            ))
        }
        fn build(&self, _: &mut Build) {}
    }

    fn squat(claim: &str) -> Arc<Squatter> {
        Arc::new(Squatter(vec![claim.to_string()]))
    }

    #[test]
    #[should_panic(expected = "claims `link`, which the kernel serves")]
    fn a_core_noun_is_a_boot_error() {
        let (wake, _) = crate::data::wake_lanes();
        Registry::default().add(squat("link"), &wake, None);
    }

    /// Every root word and desk tail the wire's own route table (the `//!`
    /// header of `wire/mod.rs`) names.
    fn routed_words() -> Vec<String> {
        let word = |s: &str| {
            s.chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                .collect::<String>()
        };
        let mut words = Vec::new();
        for line in include_str!("wire/mod.rs").lines() {
            let Some(row) = line.strip_prefix("//! | `") else {
                continue;
            };
            let Some(path) = row
                .strip_prefix("GET /")
                .or_else(|| row.strip_prefix("POST /"))
            else {
                continue;
            };
            let path = path.split('`').next().unwrap_or("");
            let path = ["read/", "verb/", "describe/"]
                .iter()
                .find_map(|p| path.strip_prefix(p))
                .unwrap_or(path);
            match path.strip_prefix("desk/<id>/{") {
                Some(tails) => words.extend(tails.split(',').map(word)),
                None => words.push(word(path.strip_prefix("desk/<id>/").unwrap_or(path))),
            }
            // `link/<word>`: the paths a longer claim may not enter.
            if let Some(under) = path.strip_prefix("link/") {
                match under.strip_prefix('{') {
                    Some(nouns) => {
                        words.extend(nouns.split(',').map(|noun| format!("link/{}", word(noun))))
                    }
                    None => words.push(format!("link/{}", word(under))),
                }
            }
        }
        words.retain(|w| !w.is_empty());
        words.sort();
        words.dedup();
        words
    }

    #[test]
    fn no_plugin_claims_what_the_wire_serves() {
        let named = ["get", "reports", "venue", "held", "fetch"];
        let words = routed_words();
        assert!(words.len() > 20, "{words:?}");
        let mut claimable = Vec::new();
        for claim in words.iter().map(String::as_str).chain(named) {
            let (wake, _) = crate::data::wake_lanes();
            let refused = std::panic::catch_unwind(|| {
                Registry::default().add(squat(claim), &wake, None);
            });
            if refused.is_ok() {
                claimable.push(claim);
            }
        }
        assert!(claimable.is_empty(), "claimable: {claimable:?}");
        assert!(words.contains(&"link/vault".to_string()), "{words:?}");
    }

    /// Claims a binding and routes three bindings: were it admitted, every
    /// three-segment core verb (`link/venue/link`) would be its.
    const SHADOW: &str = r#"id = "shadow"
name = "Shadow"
version = "0.1.0"
taji = ">=0.4, <0.5"
claims = ["{a}"]

[process]
run = ["bin"]

[[kernel.verbs]]
route = "{a}/{b}/{c}"
description = "Every three-segment verb."
schema = { type = "object" }
"#;
    const SHADOW_REFUSED: &str =
        "taji-plugin.toml: claim `{a}` is not ^[a-z0-9_-]+(/[a-z0-9_-]+)*$";

    #[test]
    fn a_claim_with_a_binding_is_refused() {
        let (wake, _) = crate::data::wake_lanes();
        let compiled_in = std::panic::catch_unwind(|| {
            Registry::default().add(squat("{a}"), &wake, None);
        });
        let said = compiled_in.expect_err("a compiled-in `{a}` claim ends the boot");
        let said = (said.downcast_ref::<String>().cloned())
            .or_else(|| said.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_default();
        assert!(said.contains("claim `{a}` is not "), "{said}");

        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = plugins.path().join("shadow");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("taji-plugin.toml"), SHADOW).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        let found = taji_host::discover(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let [Err((Err(dir), why))] = found.as_slice() else {
            panic!(
                "admitted or listed: {:?}",
                found.iter().map(Result::is_ok).collect::<Vec<_>>()
            )
        };
        assert!(why.ends_with(SHADOW_REFUSED), "{why}");
        assert_eq!(dir, "shadow");
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(registry.line(), "1 plugins, 0 enabled, 0 verbs");
        assert!(call(&registry, "link/venue/link", b"{}").is_none());
    }

    /// No route a plugin may hold binds a core verb: the one above is refused
    /// at parse, and no in-tree plugin manifest's route binds one.
    #[test]
    fn no_plugin_route_binds_a_core_verb() {
        assert_eq!(Manifest::try_parse(SHADOW).unwrap_err(), SHADOW_REFUSED);
        let in_tree = [
            hello::Hello::default().manifest(),
            Manifest::parse(include_str!("../../../../plugins/echo/taji-plugin.toml")),
        ];
        for m in &in_tree {
            for v in &m.verbs {
                for core in [
                    "link/venue/link",
                    "link/vault/unlock",
                    "trading/x/draft/place",
                ] {
                    assert!(
                        bind(&v.route, core).is_none(),
                        "plugin {}: `{}` binds `{core}`",
                        m.id,
                        v.route
                    );
                }
            }
        }
    }

    struct Deep;
    struct Go;
    #[async_trait]
    impl taji_plugin::Verb for Go {
        async fn call(&self, call: Call, _: &Cx) -> Result<Value, Refusal> {
            Ok(json!({"name": call.bindings["name"]}))
        }
    }
    impl Plugin for Deep {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"
id = "deep"
name = "Deep"
version = "0.1.0"
claims = ["link/deep", "deep"]

[[kernel.verbs]]
route = "link/deep/{name}/go"
name = "deep_go"
scopes = ["local", "agent", "page"]
description = "Goes."
schema = { type = "object" }
held = true

[[kernel.nodes]]
path = "desk/{desk}/deep/{name}/log"
description = "a log"

[[kernel.nodes]]
path = "deep"
description = "the deep"
"#,
            )
        }
        fn build(&self, k: &mut Build) {
            k.verb("link/deep/{name}/go", Go);
            k.node("desk/{desk}/deep/{name}/log", |ctx| {
                Some(Ok(
                    json!({"name": ctx.bindings["name"], "tail": ctx.query.get("tail")}),
                ))
            });
            k.node("deep", |_| Some(Ok(json!({}))));
            k.line("desk/{desk}/deep/{name}/log", |ctx| {
                Some(format!("{} at {}", ctx.bindings["name"], ctx.desk()?))
            });
        }
    }

    fn deep() -> Registry {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Deep), &wake, None);
        registry
    }

    /// A held verb is counted running only once it is dispatched; a refusal
    /// before it runs counts nothing, and the loop's count never goes below 0.
    #[test]
    fn a_refused_held_verb_counts_nothing() {
        let registry = deep();
        let reply = call(&registry, "link/deep/breakout/go", b"[1]").expect("held");
        assert_eq!(reply.status, 400);
        assert!(!registry.holding(), "a refusal runs nothing");
        let reply = call(&registry, "link/deep/breakout/go", b"").expect("held");
        assert_eq!(reply.status, 200);
        assert!(
            registry.holding(),
            "counted until the loop serves its answer"
        );
        registry.answered();
        assert!(!registry.holding());
        registry.answered();
        assert!(!registry.holding(), "never below zero");
    }

    /// Routes under a noun the kernel serves (`link/deep/…`) need a claim longer than the noun.
    #[test]
    fn a_longer_claim_enters_a_core_noun_where_the_kernel_leaves_it_open() {
        let registry = deep();
        let reply = call(&registry, "link/deep/breakout/go", b"").expect("held");
        assert_eq!(
            (reply.status, body(&reply)),
            (200, json!({"name": "breakout"}))
        );
        assert!(call(&registry, "link/vault/mint", b"").is_none());
        assert!(registry.held("link/deep/breakout/go"));
        assert!(!registry.held("link/deep/breakout"));
        for served in [
            "link/vault",
            "trading/deep",
            "desk/deep",
            "link",
            "update",
            "update/check",
        ] {
            let (wake, _) = crate::data::wake_lanes();
            let refused = std::panic::catch_unwind(|| {
                Registry::default().add(squat(served), &wake, None);
            });
            assert!(refused.is_err(), "{served} is claimable");
        }
    }

    #[test]
    #[should_panic(expected = "claims `link/deep/more`, which plugin deep holds")]
    fn a_claim_inside_another_plugins_is_a_boot_error() {
        let mut registry = deep();
        let (wake, _) = crate::data::wake_lanes();
        registry.add(squat("link/deep/more"), &wake, None);
    }

    /// `desk/<id>/things/<name>/log?tail=` and `history/<id>/diff?against=`
    /// read their query keys; their `/describe` lines are counted per request.
    #[test]
    fn a_read_sees_its_query_keys_and_a_line_is_read_per_request() {
        let registry = deep();
        registry.seed(["abc".to_string()]);
        assert_eq!(
            value(&registry, "desk/abc/deep/breakout/log?tail=5&tail=6&empty="),
            Some(json!({"name": "breakout", "tail": "5"}))
        );
        assert_eq!(
            value(&registry, "desk/abc/deep/breakout/log"),
            Some(json!({"name": "breakout", "tail": null}))
        );
        assert_eq!(
            value(&registry, "desk/abc/deep/breakout/log?%74ail=a%20b%3Ac"),
            Some(json!({"name": "breakout", "tail": "a b:c"}))
        );
        assert_eq!(
            registry
                .describe("desk/abc/deep/breakout/log?tail=5")
                .as_deref(),
            Some("breakout at abc")
        );
        assert_eq!(registry.describe("deep").as_deref(), Some("the deep"));
    }

    #[test]
    #[should_panic(expected = "claims `hello`, which plugin hello holds")]
    fn a_shared_claim_is_a_boot_error() {
        let (mut registry, _, _) = registry(false);
        let (wake, _) = crate::data::wake_lanes();
        registry.add(squat("hello"), &wake, None);
    }

    struct Stray;
    impl Plugin for Stray {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"stray\"\nname = \"Stray\"\nversion = \"0.1.0\"\n\n[[kernel.nodes]]\npath = \"elsewhere\"\ndescription = \"not mine\"\n",
            )
        }
        fn build(&self, k: &mut Build) {
            k.node("elsewhere", |_| None);
        }
    }

    #[test]
    #[should_panic(expected = "node `elsewhere` is outside its claims")]
    fn a_node_outside_the_claims_is_a_boot_error() {
        let (wake, _) = crate::data::wake_lanes();
        Registry::default().add(Arc::new(Stray), &wake, None);
    }

    /// A `TAJI_PLUGINS` directory: `echo` and three that break a rule, each
    /// a `[process]` manifest beside a file named as its program.
    fn plugins_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let echo = r#"id = "echo"
name = "Echo"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[kernel.verbs]]
route = "echo/say"
name = "echo_say"
scopes = ["local", "agent", "page"]
description = "Say."
schema = { type = "object" }

[[kernel.nodes]]
path = "echo"
description = "the last text"
"#;
        let native = "\n[[kernel.indicators]]\nname = \"sma\"\n";
        for (name, manifest) in [
            ("echo", echo.to_string()),
            (
                "echo_clash",
                echo.replace("id = \"echo\"", "id = \"echo_clash\"\nclaims = [\"echo\"]")
                    .replace("echo_say", "echo_clash_say"),
            ),
            (
                "echo_range",
                echo.replace("id = \"echo\"", "id = \"echo_range\"")
                    .replace(">=0.4, <0.5", ">=9.0")
                    .replace("echo/", "echo_range/")
                    .replace("echo_say", "echo_range_say")
                    .replace("path = \"echo\"", "path = \"echo_range\""),
            ),
            (
                "echo_native",
                format!(
                    "{}{native}",
                    echo.replace("id = \"echo\"", "id = \"echo_native\"")
                        .replace("echo/", "echo_native/")
                        .replace("echo_say", "echo_native_say")
                        .replace("path = \"echo\"", "path = \"echo_native\"")
                ),
            ),
            ("unread", "id = \"unread\"\nname =".to_string()),
        ] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join("taji-plugin.toml"), manifest).unwrap();
            std::fs::write(dir.path().join(name).join("bin"), "").unwrap();
        }
        dir
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_process_plugin_breaking_a_rule_is_a_refused_row_never_a_panic() {
        let (plugins, state) = (plugins_dir(), tempfile::tempdir().unwrap());
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let said: Vec<(String, bool, Value)> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["id"].as_str().unwrap().to_string(),
                    r["enabled"].as_bool().unwrap(),
                    r["reason"].clone(),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("echo".into(), true, Value::Null),
                (
                    "echo_clash".into(),
                    false,
                    json!("plugin echo_clash: claims `echo`, which plugin echo holds")
                ),
                (
                    "echo_native".into(),
                    false,
                    json!(
                        "unsupported in a process plugin: the native indicator `sma`: a process plugin's [[kernel.indicators]] row ships a script as `source`"
                    )
                ),
                (
                    "echo_range".into(),
                    false,
                    json!(format!(
                        "its taji-plugin.toml asks for taji `>=9.0`; this kernel speaks {}",
                        taji_plugin::API
                    ))
                ),
                ("unread".into(), false, rows[4]["reason"].clone()),
            ]
        );
        assert_eq!(rows[0]["sandbox"], "unsandboxed (dev)");
        assert_eq!(rows[0]["verbs"][0]["name"], "echo_say");
        assert_eq!(
            (rows[1]["verbs"].clone(), rows[1].get("sandbox")),
            (json!([]), None)
        );
        assert_eq!(registry.line(), "5 plugins, 1 enabled, 1 verbs");
        assert_eq!(
            value(&registry, "echo"),
            Some(Value::Null),
            "null until it first says"
        );
        assert!(
            !state.path().join("plugins").exists(),
            "nothing started at boot"
        );
    }

    /// A `TAJI_PLUGINS` directory whose manifest does not parse is a refused
    /// row under its own name, with the parser's sentence.
    #[test]
    fn a_dev_plugin_whose_manifest_does_not_parse_is_a_refused_row() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let toml = plugins.path().join("torn").join("taji-plugin.toml");
        std::fs::create_dir(toml.parent().unwrap()).unwrap();
        std::fs::write(&toml, "id = \"mine\"\n").unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let why = Manifest::try_parse("id = \"mine\"\n").unwrap_err();
        let rows = rows_of(&registry);
        assert_eq!(rows.as_array().map(Vec::len), Some(1), "{rows}");
        let row = &rows[0];
        assert_eq!(
            (&row["id"], &row["source"], &row["enabled"], &row["claims"]),
            (&json!("torn"), &json!("dev"), &json!(false), &json!([]))
        );
        assert_eq!(row["reason"], format!("{}: {why}", toml.display()));
    }

    /// A `TAJI_PLUGINS` directory whose manifest does not parse holds no id: the
    /// bundled plugin its folder is named for loads, and the folder is a refused row.
    #[test]
    fn a_manifest_that_does_not_parse_holds_no_id() {
        let empty = tempfile::tempdir().unwrap();
        let (plugins, bundled) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir(plugins.path().join("sect")).unwrap();
        std::fs::write(plugins.path().join("sect/taji-plugin.toml"), "id = \n").unwrap();
        let files = ["ui/index.js", "ui/levels.svg"];
        package(bundled.path(), "sect", &windowed("sect", ""), &files);
        let rows = rows_booted(empty.path(), plugins.path(), bundled.path());
        let said: Vec<[&Value; 3]> = (rows.iter())
            .map(|[id, source, enabled, _]| [id, source, enabled])
            .collect();
        assert_eq!(
            said,
            [
                [&json!("sect"), &json!("build"), &json!(true)],
                [&json!("sect"), &json!("dev"), &json!(false)],
            ]
        );
    }

    /// `taji-plugin/tests/fixtures/served.toml` hosted from `TAJI_PLUGINS`
    /// over `state`, its program an empty file, and its plugins directory.
    pub(crate) fn served(state: &Path) -> (Registry, tempfile::TempDir) {
        let plugins = tempfile::tempdir().unwrap();
        let dir = plugins.path().join("p");
        std::fs::create_dir_all(dir.join("refs")).unwrap();
        let toml = include_str!("../../taji-plugin/tests/fixtures/served.toml");
        for (file, text) in [
            ("taji-plugin.toml", toml),
            ("p", ""),
            ("SKILL.md", "# P\n"),
            ("refs/levels.md", "# Levels\n"),
        ] {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state,
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        (registry, plugins)
    }

    /// `served.toml`, which `a_process_manifest_holds_what_the_kernel_admits`
    /// validates, seated: the schema and the kernel admit one shape.
    #[test]
    fn a_process_plugin_with_a_desk_verb_bound_node_and_field_is_seated() {
        let state = tempfile::tempdir().unwrap();
        let (registry, _plugins) = served(state.path());
        assert_eq!(said(&registry), [(json!("p"), json!(true), Value::Null)]);
        let row = &rows_of(&registry)[0];
        assert_eq!(
            (row["verbs"][0]["route"].clone(), row["nodes"].clone()),
            (json!("desk/{desk}/p/go"), json!(["desk/{desk}/p/levels"]))
        );
        assert_eq!(
            (
                row["fields"][0]["node"].clone(),
                row["fields"][0]["key"].clone()
            ),
            (json!("desk/{desk}"), json!("p_level")),
            "the key it adds to a Desk's summary names it"
        );
        assert_eq!(row["skill"], json!(["SKILL.md", "refs/levels.md"]));
    }

    /// A process plugin's node, and a Desk summary key it holds, name it for
    /// the agent's next order; a compiled-in plugin's name none.
    #[test]
    fn a_process_plugins_node_and_field_name_it() {
        let state = tempfile::tempdir().unwrap();
        let (mut registry, _plugins) = served(state.path());
        let (wake, _) = crate::data::wake_lanes();
        registry.add(Arc::new(Pushes), &wake, None);
        let p = Served::Plugin {
            id: "p".into(),
            shipped: false,
        };
        assert_eq!(registry.computed_by("desk/d1/p/levels"), Some(p.clone()));
        assert_eq!(registry.computed_by("desk/d1/nothing"), None);
        assert_eq!(
            registry.fields_computed_by("desk/d1", |key| key == "p_level"),
            [p]
        );
        assert_eq!(
            registry.fields_computed_by("desk/d1", |key| key == "pushes_n"),
            [],
            "a compiled-in plugin's key"
        );
        assert_eq!(registry.fields_computed_by("desk/d1", |_| false), []);
    }

    /// What `GET /read/desk/<desk>` answers for a Desk the kernel does not hold.
    fn no_desk(desk: &str) -> (u16, Value) {
        let reason = format!("no node at desk/{desk}");
        (404, json!({"error": "no_node", "reason": reason}))
    }

    #[test]
    fn a_desk_verb_on_an_unknown_desk_never_reaches_the_process() {
        let state = tempfile::tempdir().unwrap();
        let (registry, _plugins) = served(state.path());
        registry.seed(["d1".to_string()]);
        for desk in ["no-such-desk", "..%2F..%2Fetc", "d2"] {
            let reply = call(&registry, &format!("desk/{desk}/p/go"), b"{}").expect("p's route");
            assert_eq!((reply.status, body(&reply)), no_desk(desk));
            let read = registry.read(&format!("desk/{desk}/p/levels"));
            let reply = now(read.expect("p's node")).expect_err("refused");
            assert_eq!((reply.status, body(&reply)), no_desk(desk));
        }
        let p = registry.process("p").expect("seated");
        assert_eq!(p.phase(), taji_host::Phase::Idle, "never started");
        assert!(!state.path().join("plugins").exists(), "nothing laid");
    }

    /// Constraint S3: a process plugin's desk verb is a row of
    /// `GET /read/routes`, dispatched there after the desk check.
    #[test]
    fn a_process_plugins_desk_verb_is_a_catalog_row() {
        let state = tempfile::tempdir().unwrap();
        let (registry, _plugins) = served(state.path());
        let catalog = crate::wire::routes::catalog(&registry);
        let row = (catalog.rows.iter())
            .find(|row| row.route == "/verb/desk/<desk>/p/go")
            .expect("a catalog row");
        assert_eq!(row.method, crate::wire::routes::Method::Post);
        let reply = call(&registry, "desk/d1/p/go", b"{}").expect("p's route");
        assert_eq!((reply.status, body(&reply)), no_desk("d1"));
    }

    #[test]
    fn the_desk_set_follows_each_move_and_a_seed_tells_no_plugin() {
        struct Told(Arc<Mutex<Vec<DeskMove>>>);
        impl Plugin for Told {
            fn manifest(&self) -> Manifest {
                Manifest::parse("id = \"told\"\nname = \"Told\"\nversion = \"0.1.0\"\n")
            }
            fn build(&self, _: &mut Build) {}
            fn on_desk(&self, mv: &DeskMove, emit: &mut Emit) {
                self.0.lock().unwrap().push(mv.clone());
                emit.changed("told");
            }
        }
        let (mut registry, _, _) = registry(false);
        let told = Arc::new(Mutex::new(Vec::new()));
        let (wake, _) = crate::data::wake_lanes();
        registry.add(Arc::new(Told(told.clone())), &wake, None);
        let read = |desk: &str| {
            now(registry
                .read(&format!("desk/{desk}/hello"))
                .expect("hello's"))
        };
        registry.seed(["d1".to_string()]);
        assert!(read("d1").is_ok());
        let moves = [
            DeskMove::Made("d2".into()),
            DeskMove::Deleted("d1".into()),
            DeskMove::Restored("d3".into()),
        ];
        for mv in &moves {
            let framed = vec![(PluginId(1), vec![Frame::Changed("told".into())])];
            assert_eq!(registry.desk(mv), framed);
        }
        assert_eq!(*told.lock().unwrap(), moves);
        let held = ["d2", "d3"].map(|desk| read(desk).is_ok());
        assert_eq!((read("d1").is_err(), held), (true, [true, true]));
        registry.seed(["d1".to_string()]);
        assert_eq!(told.lock().unwrap().len(), 3, "a seed tells no plugin");
        assert!(read("d1").is_ok() && read("d2").is_err());
    }

    /// A plugin that signs in keeps its record under its id: one named as a
    /// record Taji writes, a provider's word or a venue's key record, is a
    /// refused row.
    #[test]
    #[cfg(debug_assertions)]
    fn a_sign_in_named_as_a_first_party_record_is_refused() {
        let _vendors = crate::wire::fixture::composed();
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let manifest = r#"id = "ID"
name = "Signs in"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "ID"
reads = [{ class = "index", product = "quotes", span = "live", delay_s = 0 }]

[sign_in]
kind = "key"
hosts = ["127.0.0.1:9"]
"#;
        // A venue's word is a first-party provider's too; its live record is a vault record's name alone.
        let venue = crate::entitlements::link::venues()[0];
        let provider = venue.wire();
        assert!(taji_brokerage::ProviderId::from_wire(provider).is_some());
        let record = taji_trading::config::key_record(Env::Live, venue).unwrap();
        assert_ne!(record, provider);
        for id in [provider, record] {
            let dir = plugins.path().join(id);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("taji-plugin.toml"), manifest.replace("ID", id)).unwrap();
            std::fs::write(dir.join("bin"), "").unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let mut said: Vec<(Value, Value, Value)> = (rows_of(&registry).as_array().unwrap().iter())
            .map(|r| (r["id"].clone(), r["enabled"].clone(), r["reason"].clone()))
            .collect();
        said.sort_by_key(|(id, ..)| id.to_string());
        let refused = |id: &str, why: &str| (json!(id), json!(false), json!(why));
        let mut want = [
            refused(
                provider,
                &format!(
                    "source {provider}: a process source may not take a first-party provider's id"
                ),
            ),
            refused(record, "its id is a first-party record's name"),
        ];
        want.sort_by_key(|(id, ..)| id.to_string());
        assert_eq!(said, want);
    }

    /// `root/<id>`, a process plugin whose manifest ends with `extra`.
    fn hosting(root: &Path, id: &str, extra: &str) {
        let dir = root.join(id);
        std::fs::create_dir(&dir).unwrap();
        let toml = format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n{extra}"
        );
        std::fs::write(dir.join("taji-plugin.toml"), toml).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
    }

    /// `registry`'s rows as `(id, enabled, reason)`, by id.
    fn said(registry: &Registry) -> Vec<(Value, Value, Value)> {
        let mut said: Vec<_> = (rows_of(registry).as_array().unwrap().iter())
            .map(|r| (r["id"].clone(), r["enabled"].clone(), r["reason"].clone()))
            .collect();
        said.sort_by_key(|(id, ..)| id.to_string());
        said
    }

    /// A venue's hosts are its own: a dev plugin naming one in `[sign_in]` or
    /// `net.hosts`, exactly or under a wildcard, is a refused row.
    #[test]
    fn a_venue_host_in_a_dev_plugins_sign_in_or_net_hosts_is_refused() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(
            plugins.path(),
            "signs",
            "\n[[sources]]\nid = \"signs\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"api.brokery.example\"]\n",
        );
        hosting(
            plugins.path(),
            "reaches",
            "\n[grants]\nnet.hosts = [\"*.brokery.example\"]\n",
        );
        hosting(
            plugins.path(),
            "elsewhere",
            "\n[grants]\nnet.hosts = [\"brokery.example.org\"]\n",
        );
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Brokery), &wake, None);
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(
            said(&registry),
            [
                (json!("brokery"), json!(true), Value::Null),
                (json!("elsewhere"), json!(true), Value::Null),
                (
                    json!("reaches"),
                    json!(false),
                    json!(
                        "plugin reaches: `*.brokery.example` names api.brokery.example, a host of the venue brokery, which only the venue reaches"
                    )
                ),
                (
                    json!("signs"),
                    json!(false),
                    json!(
                        "plugin signs: `api.brokery.example` names api.brokery.example, a host of the venue brokery, which only the venue reaches"
                    )
                ),
            ]
        );
    }

    /// A verb whose `schema` is no JSON Schema object refuses its manifest, so
    /// the plugin's refused row declares no verb.
    #[test]
    fn a_verb_schema_that_is_no_object_refuses_the_manifest() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let schemas = [("one", "1"), ("text", "\"x\""), ("yes", "true")];
        for (id, schema) in schemas {
            hosting(
                plugins.path(),
                id,
                &format!(
                    "\n[[kernel.verbs]]\nroute = \"{id}/go\"\ndescription = \"Go.\"\nschema = {schema}\n"
                ),
            );
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(registry.line(), "3 plugins, 0 enabled, 0 verbs");
        for (id, _) in schemas {
            let refused = hosted(&plugins.path().join(id), state.path()).err();
            let why = format!("[[kernel.verbs]] `{id}/go`: `schema` must be a JSON Schema object");
            assert!(
                refused.as_ref().is_some_and(|e| e.contains(&why)),
                "{refused:?}"
            );
        }
    }

    /// A compiled-in venue's local order endpoint is no process plugin's, a
    /// dev one's included, in `net.hosts` or `[sign_in]`; the same address on
    /// another port is.
    #[test]
    fn a_venues_local_endpoint_is_refused_to_a_dev_plugin() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(
            plugins.path(),
            "gateway",
            "\n[grants]\nnet.hosts = [\"127.0.0.1:4001\"]\n",
        );
        hosting(
            plugins.path(),
            "signs",
            "\n[[sources]]\nid = \"signs\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"[::1]:4002\"]\n",
        );
        hosting(
            plugins.path(),
            "beside",
            "\n[grants]\nnet.hosts = [\"127.0.0.1:4003\"]\n",
        );
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(taji_ibkr::Plugin), &wake, None);
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(
            said(&registry),
            [
                (json!("beside"), json!(true), Value::Null),
                (
                    json!("gateway"),
                    json!(false),
                    json!(
                        "plugin gateway: `127.0.0.1:4001` is where the venue ibkr takes orders, which no plugin reaches"
                    )
                ),
                (json!("ibkr"), json!(true), Value::Null),
                (
                    json!("signs"),
                    json!(false),
                    json!(
                        "plugin signs: `[::1]:4002` is where the venue ibkr takes orders, which no plugin reaches"
                    )
                ),
            ]
        );
    }

    /// A dev plugin reaches a loopback or private literal; the same package
    /// loaded as an install loads it does not.
    #[test]
    fn a_loopback_or_private_literal_is_a_dev_plugins_alone() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let literals = [
            ("loop", "127.0.0.1:5555"),
            ("lan", "10.0.0.5:5555"),
            ("six", "[::1]:5555"),
        ];
        for (id, host) in literals {
            hosting(
                plugins.path(),
                id,
                &format!("\n[grants]\nnet.hosts = [\"{host}\"]\n"),
            );
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let admitted = |id: &str| (json!(id), json!(true), Value::Null);
        assert_eq!(
            said(&registry),
            [admitted("lan"), admitted("loop"), admitted("six")]
        );
        for (id, host) in literals {
            assert_eq!(
                hosted(&plugins.path().join(id), state.path()).err(),
                Some(format!(
                    "net.hosts under [grants] in taji-plugin.toml: \"{host}\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches"
                )),
                "{id}"
            );
        }
    }

    /// A package shipped with the build is held to an installed one's hosts:
    /// a loopback or private literal refuses its row with the same sentence.
    #[test]
    fn a_bundled_plugins_literal_is_refused_as_an_installed_ones_is() {
        let (bundled, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(
            bundled.path(),
            "lan",
            "\n[grants]\nnet.hosts = [\"10.0.0.5:5555\"]\n",
        );
        let installed = hosted(&bundled.path().join("lan"), state.path()).err();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.bundle(
            bundled.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(
            said(&registry),
            [(
                json!("lan"),
                json!(false),
                json!(installed.expect("an install refuses it"))
            )]
        );
    }

    /// A dev plugin signs in at a loopback literal; the same package loaded
    /// as an install loads it does not.
    #[test]
    fn a_loopback_sign_in_literal_is_a_dev_plugins_alone() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(
            plugins.path(),
            "loopsigns",
            "\n[[sources]]\nid = \"loopsigns\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"127.0.0.1:5555\"]\n",
        );
        let dir = plugins.path().join("loopsigns");
        let load = |kind| {
            taji_host::load(
                &dir,
                state.path(),
                &Err(String::new()),
                &crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
                kind,
                taji_host::proxy::system,
                |_| Ok(taji_host::Backend::Unsandboxed),
            )
            .map(drop)
            .map_err(|(_, why)| why)
        };
        assert_eq!(load(taji_host::Kind::Dev), Ok(()));
        assert_eq!(
            load(taji_host::Kind::Installed),
            Err("hosts under [sign_in] in taji-plugin.toml: \"127.0.0.1:5555\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches".into())
        );
    }

    #[test]
    fn a_process_plugin_is_granted_only_data_products() {
        let granting = |read: &str| {
            Manifest::try_parse(&format!(
                r#"id = "granted"
name = "Granted"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[grants]
reads = ["{read}"]
"#
            ))
            .unwrap()
        };
        for read in ["bars", "tide.daily", "calc"] {
            assert_eq!(process_admits(&granting(read)), Ok(()), "{read}");
        }
        assert_eq!(
            process_admits(&granting("positions")),
            Err("grants: reads `positions` is no data product: a core product's word or a plugin's `<id>.<name>`".into())
        );
    }

    /// A process plugin `needy` granting `reads` (each quoted), `tables` after.
    fn needy(reads: &str, tables: &str) -> Manifest {
        Manifest::try_parse(&format!(
            "id = \"needy\"\nname = \"Needy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[grants]\nreads = [{reads}]\n{tables}"
        ))
        .unwrap()
    }

    /// `needy.levels`, read by its own source, its `[[products]]` row left open for `needs`.
    const LEVELS: &str = "\n[[sources]]\nid = \"needy\"\nreads = [{ class = \"equity\", product = \"needy.levels\", span = \"history\" }]\n\n[[products]]\nname = \"levels\"\ndescription = \"Levels.\"\nshape = \"values\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\", unit = \"price\" }]\n";

    /// Data5: `[grants] reads` of a manifest that could state a need names
    /// only what one does, so its grant never reaches past its statement.
    #[test]
    fn a_grant_no_need_names_is_refused_at_admission() {
        let chains = format!("{LEVELS}needs = [{{ product = \"chains\", span = \"history\" }}]\n");
        assert_eq!(
            process_admits(&needy("\"chains\", \"bars\"", &chains)),
            Err("grants: reads `bars`, which no need names: state a need for it, a `needs` row of the [[products]] or [[kernel.indicators]] row that reads it, a [[ui.panes]] `reads` route `/get/bars` or a [[ui.layers]] `product`, or drop it from [grants] reads".into())
        );
        assert_eq!(process_admits(&needy("\"chains\"", &chains)), Ok(()));
        let indicator = "\n[[kernel.indicators]]\nname = \"needy_bars\"\nsource = \"indicators/needy_bars.rs\"\nneeds = [{ product = \"bars\", span = \"history\" }]\n";
        assert_eq!(
            process_admits(&needy(
                "\"chains\", \"bars\"",
                &format!("{chains}{indicator}")
            )),
            Ok(()),
            "an indicator's need names it"
        );
        assert_eq!(
            process_admits(&needy("\"needy.levels\"", LEVELS)),
            Ok(()),
            "its own source's product needs no need"
        );
        assert!(
            process_admits(&needy(
                "\"bar\"",
                &format!("{LEVELS}needs = [{{ product = \"bars\", span = \"history\" }}]\n")
            ))
            .is_err(),
            "a word matches whole"
        );
    }

    /// A pane's `/get/<product>` route and a layer's `product` are needs too.
    #[test]
    fn a_panes_route_and_a_layers_product_each_state_a_need() {
        let pane = |route: &str| {
            format!(
                "\n[[ui.panes]]\nkind = \"needy.board\"\nlabel = \"Board\"\nreads = [\"{route}\"]\n"
            )
        };
        assert_eq!(
            process_admits(&needy("\"constituents\"", &pane("/get/constituents"))),
            Ok(())
        );
        for route in ["/get/constituents_x", "/read/constituents"] {
            assert!(
                (process_admits(&needy("\"constituents\"", &pane(route)))).is_err_and(
                    |why| why.starts_with("grants: reads `constituents`, which no need names")
                ),
                "{route}"
            );
        }
        let product = "\n[[products]]\nname = \"heat\"\ndescription = \"Heat.\"\nshape = \"values\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\", unit = \"price\" }]\n";
        let layer = "\n[[ui.layers]]\nid = \"needy.heat\"\nlabel = \"Heat\"\nproduct = \"needy.heat\"\nrenderer = \"taji.levels\"\n";
        assert_eq!(
            process_admits(&needy("\"needy.heat\"", &format!("{product}{layer}"))),
            Ok(())
        );
        assert!(
            process_admits(&needy("\"needy.heat\"", product)).is_err(),
            "its product alone states nothing"
        );
    }

    /// A manifest with no table that could carry a need (no `[[products]]`,
    /// `[[kernel.indicators]]`, `[[ui.panes]]` or `[[ui.layers]]`): its grant
    /// is its statement.
    #[test]
    fn a_verb_only_plugins_grant_is_its_statement() {
        let verb = "\n[[kernel.verbs]]\nroute = \"needy/range\"\nname = \"needy_range\"\ndescription = \"A symbol's range.\"\nschema = { type = \"object\" }\nscopes = [\"local\", \"agent\"]\n";
        assert_eq!(process_admits(&needy("\"bars\"", verb)), Ok(()));
        assert_eq!(process_admits(&needy("\"bars\", \"chains\"", "")), Ok(()));
        let pane = Manifest::try_parse("id = \"needy\"\nname = \"Needy\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[grants]\nreads = [\"quotes\"]\n\n[[ui.panes]]\nkind = \"needy.board\"\nlabel = \"Board\"\n").unwrap();
        assert_eq!(
            process_admits(&pane),
            Ok(()),
            "a pane alone has no process to read"
        );
    }

    /// Every bundled process plugin under `plugins/` passes [`process_admits`],
    /// Data5's need rule among its rules.
    #[test]
    fn every_bundled_process_plugin_is_admitted() {
        let root = Path::new(env!("TAJI_CHECKOUT")).join("plugins");
        let mut admitted = Vec::new();
        for dir in std::fs::read_dir(&root).expect("plugins/").flatten() {
            let Ok(text) = std::fs::read_to_string(dir.path().join("taji-plugin.toml")) else {
                continue;
            };
            let m = Manifest::try_parse(&text).unwrap_or_else(|e| panic!("{e}"));
            if m.process.is_some() {
                assert_eq!(process_admits(&m), Ok(()), "{}", m.id);
                admitted.push(m.id);
            }
        }
        assert!(admitted.contains(&"taji-gex".to_owned()), "{admitted:?}");
    }

    #[test]
    fn a_process_step_opens_https_only() {
        let opening = |to: &str| {
            Manifest::try_parse(&format!(
                r#"id = "opener"
name = "Opener"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[link]]
form = "opener"
kind = "start"
group = "Data"
title = "Opener"
lede = "Link it."
next = "Link it"
risk = "Reads data."
act = "Link"
brief = {{ why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }}
steps = [{{ id = "allow", title = "Allow", say = "Allow it.", open = "{to}" }}]
"#
            ))
            .unwrap()
        };
        assert_eq!(process_admits(&opening("https://opener.example")), Ok(()));
        assert_eq!(
            process_admits(&opening("settings:full-disk-access")),
            Err("[[link]] `opener`: step `allow` opens `settings:full-disk-access`; a process plugin's step opens https:// only".into())
        );
    }

    #[test]
    fn a_process_source_may_not_take_a_first_party_id() {
        for id in ["synthetic", "composite"] {
            let manifest = Manifest::try_parse(&format!(
                r#"id = "{id}"
name = "Taken"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "{id}"
reads = [{{ class = "index", product = "quotes", span = "live", delay_s = 0 }}]
"#
            ))
            .unwrap();
            assert_eq!(
                process_admits(&manifest),
                Err(format!(
                    "source {id}: a process source may not take a first-party provider's id"
                ))
            );
        }
    }

    #[test]
    fn a_source_id_is_its_plugins() {
        let source = |id: &str| {
            Manifest::try_parse(&format!(
                r#"id = "owner"
name = "Owner"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "{id}"
reads = [{{ class = "index", product = "owner.daily", span = "history" }}]
"#
            ))
            .unwrap()
        };
        for id in ["owner", "owner-two", "owner-a-b"] {
            assert_eq!(process_admits(&source(id)), Ok(()), "{id}");
        }
        for id in ["other", "ownert", "owner-", "own", "other-owner"] {
            assert_eq!(
                process_admits(&source(id)),
                Err(format!(
                    "source {id}: a source id is its plugin's id, `owner`, or `owner-<word>`"
                )),
                "{id}"
            );
        }
    }

    #[test]
    fn a_shut_gate_refuses_every_process_row_with_its_sentence_and_spawns_nothing() {
        let (plugins, state) = (plugins_dir(), tempfile::tempdir().unwrap());
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        let shut = "no sandbox: the canary was not refused `tcp 1.1.1.1:443`";
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Err(shut.into()),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let said: Vec<(&str, bool, &str)> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["id"].as_str().unwrap(),
                    r["enabled"].as_bool().unwrap(),
                    r["reason"].as_str().unwrap(),
                )
            })
            .collect();
        let (unread, shut_out) = said.split_last().unwrap();
        assert_eq!(
            shut_out,
            ["echo", "echo_clash", "echo_native", "echo_range"].map(|id| (id, false, shut))
        );
        assert_eq!((unread.0, unread.1), ("unread", false));
        assert_eq!(registry.line(), "5 plugins, 0 enabled, 0 verbs");
        assert!(!state.path().join("plugins").exists(), "no child spawned");
    }

    /// A registry whose `host` the gate shut on `refused-feed`, and that source's provider.
    pub(crate) fn refused_feed(shut: &'static str, state: &Path) -> (Registry, ProviderId) {
        let plugins = tempfile::tempdir().unwrap();
        let dir = plugins.path().join("refused-feed");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        std::fs::write(
            dir.join("taji-plugin.toml"),
            r#"id = "refused-feed"
name = "Refused feed"
version = "0.1.0"
taji = ">=0.2, <0.3"

[process]
run = ["bin"]

[[sources]]
id = "refused-feed"
reads = [{ class = "index", product = "quotes", span = "now" }]
"#,
        )
        .unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state,
            &Err(String::new()),
            &wake,
            |_| Err(shut.into()),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let p = ProviderId::from_wire("refused-feed").expect("its id registered");
        (registry, p)
    }

    /// A hub booted on `registry`'s vendors, as the kernel boots one after
    /// hosting its plugins, and the runtime it runs on.
    fn booted(
        registry: &Registry,
        state: &Path,
    ) -> (tokio::runtime::Runtime, Arc<taji_trading::hub::Hub>) {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let config = crate::trading::config::for_accounts(&[], state.to_path_buf(), None);
        let hub = taji_trading::hub::Hub::boot(&config, rt.handle().clone(), registry.vendors());
        (rt, hub)
    }

    /// `index:SPX`'s bars read pinned to `p` through `hub`, as a watch reads.
    fn pinned_read(hub: &taji_trading::hub::Hub, p: ProviderId) -> crate::watches::Unread {
        let g = taji_brokerage::Get {
            timeframe: Some(taji_types::Timeframe::Daily),
            ..taji_brokerage::Get::new(
                taji_brokerage::DataProduct::Bars,
                vec![crate::it("index:SPX")],
                1_800_000_000,
            )
        };
        crate::watches::read_span(
            &g,
            (Some(p), taji_brokerage::read::Lane::Interactive),
            0,
            hub,
            1_800_000_000,
        )
        .expect_err("an unseated source reads nothing")
    }

    /// A watch's bars read pinned to a refused plugin's source answers that
    /// plugin's refusal, as the hub answers any unseated source: never
    /// `not_linked; run taji-link`.
    #[test]
    fn a_watch_pinned_to_a_refused_plugins_source_answers_its_refusal() {
        let state = tempfile::tempdir().unwrap();
        let shut = "no sandbox: the canary gave no answer in 60 s";
        let (registry, p) = refused_feed(shut, state.path());
        let (_rt, hub) = booted(&registry, state.path());
        let unread = pinned_read(&hub, p);
        assert_eq!(
            unread.why,
            format!("not_served: refused-feed is not running: {shut}"),
            "{unread:?}"
        );
    }

    /// The wire's read pinned to a refused plugin's source is the hub's
    /// unseated answer: 501 `not_served`, in the refusal's words.
    #[test]
    fn a_wire_read_pinned_to_a_refused_plugins_source_is_not_served() {
        let state = tempfile::tempdir().unwrap();
        let shut = "no sandbox: the canary gave no answer in 60 s";
        let (registry, _) = refused_feed(shut, state.path());
        let (_rt, hub) = booted(&registry, state.path());
        let query = "symbols=index:SPX&timeframe=D&from=0&to=1800000000&provider=refused-feed";
        let refused =
            crate::wire::data::bars(query, hub.as_ref(), 1_800_000_000).expect_err("a refusal");
        let said: Value = serde_json::from_slice(&refused.body).expect("JSON");
        assert_eq!(
            (refused.status, &said["error"], &said["reason"]),
            (
                501,
                &json!("not_served"),
                &json!(format!("refused-feed is not running: {shut}"))
            ),
            "{said}"
        );
    }

    /// A refusal belongs to the registry that listed it: a hub booted on
    /// another registry's vendors reads the same provider as not linked.
    #[test]
    fn two_registries_do_not_see_each_others_refusals() {
        let state = tempfile::tempdir().unwrap();
        let (_refusing, p) = refused_feed("no sandbox", state.path());
        let (_rt, hub) = booted(&Registry::default(), state.path());
        assert_eq!(hub.unseated(), Vec::new());
        let unread = pinned_read(&hub, p);
        assert_eq!(
            unread.why, "not_linked: refused-feed is not linked; run taji-link",
            "{unread:?}"
        );
    }

    #[test]
    fn admit_refuses_what_add_would_panic_on_and_registers_nothing() {
        let (mut registry, _, _) = registry(false);
        let (wake, _) = crate::data::wake_lanes();
        assert_eq!(
            registry.admit(squat("hello"), &wake, Default::default()),
            Err("plugin squatter: claims `hello`, which plugin hello holds".into())
        );
        assert_eq!(
            registry.admit(Arc::new(Mute), &wake, Default::default()),
            Err("plugin `mute` declares `mute/wave` under [[kernel.verbs]] in its taji-plugin.toml, but registers no handler for it with Build::verb".into())
        );
        assert_eq!(registry.line(), "1 plugins, 1 enabled, 1 verbs");
    }

    /// A source that declares only its id.
    struct Bare;

    static BARE: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "synthetic",
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait]
    impl taji_plugin::vendor::Source for Bare {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &BARE
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("bare".into()))
        }
    }

    /// A process plugin whose `feedy` source reads equity `.0` (`bars`,
    /// `quotes`), in a test process-less.
    pub(crate) struct Feedy(pub(crate) &'static str);

    struct FeedySource;

    static FEEDY: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "feedy",
        ..taji_plugin::vendor::Facts::NONE
    };

    #[async_trait]
    impl taji_plugin::vendor::Source for FeedySource {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &FEEDY
        }

        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            None
        }

        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::NoSource("feedy".into()))
        }
    }

    impl Plugin for Feedy {
        fn manifest(&self) -> Manifest {
            let (span, bars) = match self.0 {
                "bars" => ("span = \"history\"", "bars = { timeframes = [\"1m\"] }\n"),
                _ => ("span = \"live\", delay_s = 0", ""),
            };
            Manifest::parse(&format!(
                "id = \"feedy\"\nname = \"F\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[[sources]]\nid = \"feedy\"\nreads = [{{ class = \"equity\", product = \"{}\", {span} }}]\n{bars}",
                self.0
            ))
        }
        fn build(&self, b: &mut Build) {
            b.source(|| FeedySource);
        }
    }

    /// Registers [`Bare`] twice.
    struct Twice;
    impl Plugin for Twice {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"twice\"\nname = \"Twice\"\nversion = \"0.1.0\"\n[[sources]]\nid = \"synthetic\"\n",
            )
        }
        fn build(&self, b: &mut Build) {
            b.source(|| Bare);
            b.source(|| Bare);
        }
    }

    /// A plugin refused at its second source admits nothing of its first:
    /// the process's facts table is as it was.
    #[test]
    fn a_plugin_refused_at_a_later_source_admits_none_of_its_facts() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        assert_eq!(
            registry.admit(Arc::new(Twice), &wake, Default::default()),
            Err("plugin twice: source synthetic: registered twice".into())
        );
        let synthetic = taji_trading::hub::fake::facts(taji_brokerage::ProviderId::SYNTHETIC);
        assert!(synthetic.is_none());
        assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
    }

    struct Mute;
    impl Plugin for Mute {
        fn manifest(&self) -> Manifest {
            Manifest::parse(HELLO.replace("\"hello", "\"mute").as_str())
        }
        fn build(&self, _: &mut Build) {}
    }

    #[test]
    #[should_panic(
        expected = "plugin `mute` declares `mute/wave` under [[kernel.verbs]] in its taji-plugin.toml, but registers no handler for it with Build::verb"
    )]
    fn a_plugin_that_disagrees_with_its_manifest_is_a_boot_error() {
        let (wake, _) = crate::data::wake_lanes();
        Registry::default().add(Arc::new(Mute), &wake, None);
    }

    /// A compiled-in plugin of the one `[[sidecars]]` row `helper`, whose
    /// program is `run`, keeping the `Sidecar` its build is handed.
    struct Helper {
        /// The manifest's `run` array, as TOML items.
        run: String,
        sidecar: Arc<Mutex<Option<taji_plugin::launch::Sidecar>>>,
    }
    impl Plugin for Helper {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"helper\"\nname = \"Helper\"\nversion = \"0.1.0\"\n\n[[sidecars]]\nname = \"helper\"\nrun = [{}]\n",
                self.run
            ))
        }
        fn build(&self, k: &mut Build) {
            *self.sidecar.lock().unwrap() = Some(k.sidecar("helper"));
        }
    }

    /// A link to the system's `sh` beside this test's binary, gone at drop.
    #[cfg(unix)]
    struct Beside(std::path::PathBuf);
    #[cfg(unix)]
    impl Drop for Beside {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// The registry hands a compiled-in plugin the kernel's launcher: its
    /// row runs the program beside the kernel's binary, here a link to `sh`
    /// echoing its argument (this binary itself is too large to load again in
    /// good time on macOS; Ubuntu's `echo` answers to its own name alone), its
    /// log under the registry's state dir.
    #[cfg(unix)]
    #[test]
    fn a_compiled_in_plugins_sidecar_row_reaches_its_launcher() {
        let name = format!("taji-test-{}", std::process::id());
        let link = Beside(taji_bun::exe().with_file_name(&name));
        let _ = std::fs::remove_file(&link.0);
        std::os::unix::fs::symlink("/bin/sh", &link.0).unwrap();
        let run = format!("\"{name}\", \"-c\", 'echo \"$0\"'");
        let (wake, _) = crate::data::wake_lanes();
        let state = tempfile::tempdir().unwrap();
        let mut registry = Registry::new(&wake, Some(state.path()));
        let sidecar = Arc::default();
        let helper = Helper {
            run,
            sidecar: Arc::clone(&sidecar),
        };
        registry.add(Arc::new(helper), &wake, None);
        let sidecar = sidecar.lock().unwrap().take().expect("built");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let ran = runtime.block_on(async {
            let run = async {
                let mut run = sidecar
                    .start(["launched".to_owned()])
                    .await
                    .expect("started");
                (run.line().await, run.exited().await)
            };
            tokio::time::timeout(std::time::Duration::from_secs(60), run).await
        });
        let (line, ended) = ran.expect("the helper ran within a minute");
        assert_eq!(line.as_deref(), Some("launched"));
        assert_eq!(ended.status, Some(0));
        let log = state.path().join("plugins/helper/run/sidecar-helper.log");
        let log = std::fs::read_to_string(log).unwrap();
        assert!(log.contains("started pid"), "{log}");
    }

    /// A registry made with no state dir hands a compiled-in plugin no
    /// launcher, so its row starts nothing under the test's own directory.
    #[test]
    fn a_registry_with_no_state_dir_hands_no_launcher() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        let sidecar = Arc::default();
        let helper = Helper {
            run: "\"absent\"".into(),
            sidecar: Arc::clone(&sidecar),
        };
        registry.add(Arc::new(helper), &wake, None);
        let sidecar = sidecar.lock().unwrap().take().expect("built");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let refused = runtime.block_on(sidecar.start([])).err();
        let unlaunched = "the sidecar `helper` has no launcher: the kernel hands a compiled-in plugin one (Build::with_launch)";
        assert_eq!(
            refused,
            Some(taji_plugin::launch::Refused::Missing(unlaunched.into()))
        );
    }

    /// A plugin of one verb at `route`, claiming `claim`.
    struct Binding(&'static str, &'static str);
    impl Plugin for Binding {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"binding\"\nname = \"Binding\"\nversion = \"0.1.0\"\nclaims = [\"{}\"]\n\n[[kernel.verbs]]\nroute = \"{}\"\ndescription = \"Binds.\"\nschema = {{ type = \"object\" }}\n",
                self.0, self.1
            ))
        }
        fn build(&self, k: &mut Build) {
            k.verb(self.1, Hush);
        }
    }

    /// Registration refuses a plugin verb whose route can bind a core row,
    /// before any claim is weighed: a core row wins `admits`, so the verb
    /// could never be called, nor widen the row.
    #[test]
    fn no_plugin_route_binds_a_core_row() {
        for (claim, route, core) in [
            ("link/venue", "link/venue/{verb}", "link/venue/link"),
            (
                "trading",
                "trading/{account}/draft/place",
                "trading/orders/{class}/place",
            ),
            ("ui", "ui/sheet", "ui/sheet"),
            (
                "strategies",
                "strategies/{desk}/{id}/{name}/arm",
                crate::wire::routes::ARM,
            ),
        ] {
            let (wake, _) = crate::data::wake_lanes();
            let mut registry = Registry::default();
            let refused =
                registry.admit(Arc::new(Binding(claim, route)), &wake, Default::default());
            assert_eq!(
                refused,
                Err(format!(
                    "plugin binding: route `{route}` can bind the core verb `{core}`"
                ))
            );
            assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
        }
        // Five bindings bind an arm too, whichever five-segment core row is met first.
        let (wake, _) = crate::data::wake_lanes();
        let shadow = Binding("shadow", "{a}/{b}/{c}/{d}/{e}");
        let refused = Registry::default().admit(Arc::new(shadow), &wake, Default::default());
        let refused = refused.expect_err("refused");
        assert!(refused.contains("can bind the core verb"), "{refused}");
        assert!(overlap("{a}/{b}/{c}/{d}/{e}", crate::wire::routes::ARM));
    }

    /// A process held off with `label` as its sentence, spawning nothing:
    /// `sandbox()` names it back.
    fn process(label: &str) -> taji_host::Process {
        let spec = taji_host::Spec {
            id: label.into(),
            argv: Vec::new(),
            code: std::path::PathBuf::new(),
            home: std::path::PathBuf::new(),
            state: std::path::PathBuf::new(),
            call_timeout: std::time::Duration::from_secs(1),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: taji_host::proxy::system,
        };
        taji_host::Process::new(spec, &Err(label.into()))
    }

    /// Whether the loop was told the plugins moved, nothing else posted.
    fn moved(events: &std::sync::mpsc::Receiver<UserEvent>) -> bool {
        let posted: Vec<UserEvent> = events.try_iter().collect();
        match posted.as_slice() {
            [] => false,
            [UserEvent::PluginsMoved { .. }] => true,
            other => panic!("posted {other:?}"),
        }
    }

    struct Says(String);
    #[async_trait]
    impl taji_plugin::Verb for Says {
        async fn call(&self, _: Call, _: &Cx) -> Result<Value, Refusal> {
            Ok(json!({"from": self.0}))
        }
    }

    /// The plugin `toml` declares: each verb answers `{"from": <version>}`,
    /// each node reads its version; none at all with `handlers` false.
    pub(crate) struct Of {
        toml: String,
        handlers: bool,
        off: std::sync::atomic::AtomicBool,
    }

    impl Of {
        /// Switches `enabled()` off, or on again.
        pub(crate) fn off(&self, off: bool) {
            self.off.store(off, Ordering::Relaxed);
        }
    }

    pub(crate) fn of(toml: &str) -> Arc<Of> {
        Arc::new(Of {
            toml: toml.into(),
            handlers: true,
            off: false.into(),
        })
    }

    impl Plugin for Of {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&self.toml)
        }
        fn enabled(&self) -> Result<(), String> {
            match self.off.load(Ordering::Relaxed) {
                true => Err("switched off".into()),
                false => Ok(()),
            }
        }
        fn build(&self, k: &mut Build) {
            let m = self.manifest();
            if !self.handlers {
                return;
            }
            for v in &m.verbs {
                k.verb(&v.route, Says(m.version.clone()));
            }
            for n in &m.nodes {
                let version = m.version.clone();
                k.node(&n.path, move |_| Some(Ok(json!(version))));
            }
            if let Some(mark) = &m.mark {
                k.mark(mark.file.clone().into_bytes());
            }
        }
    }

    /// `quiet` at `version`, with one verb at `quiet/<verb>`, the node
    /// `quiet` and a link form.
    fn quiet(version: &str, verb: &str) -> String {
        format!(
            r#"id = "quiet"
name = "Quiet"
version = "{version}"

[[kernel.verbs]]
route = "quiet/{verb}"
scopes = ["local"]
description = "Hushes."
schema = {{ type = "object" }}

[[kernel.nodes]]
path = "quiet"
description = "its version"

[[link]]
form = "quiet-paper"
env = "paper"
kind = "fields"
group = "Brokerages"
title = "Quiet"
lede = "Paste the pair."
next = "Paste the pair"
risk = "No real money."
act = "Link paper"
sources = [["Docs", "https://quiet.example/docs"]]
brief = {{ why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }}
fields = [{{ name = "key", label = "API key", kind = "secret" }}]
"#
        )
    }

    fn ids(registry: &Registry) -> Vec<String> {
        (rows_of(registry).as_array().unwrap().iter())
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_plugin_seated_after_boot_answers_and_unseated_is_no_route() {
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(Hello::default()), &wake, None);
        assert!(call(&registry, "quiet/hush", b"{}").is_none());
        let replaced = registry.seat(
            of(&quiet("0.1.0", "hush")),
            Some(process("one")),
            None,
            Default::default(),
        );
        assert!(matches!(replaced, Ok(None)), "nothing replaced");
        assert!(moved(&lanes.events));
        let reply = call(&registry, "quiet/hush", b"{}").expect("seated");
        assert_eq!(
            (reply.status, body(&reply)),
            (200, json!({"from": "0.1.0"}))
        );
        registry
            .admits("quiet/hush", Scope::Local)
            .expect("its scope");
        assert_eq!(value(&registry, "quiet"), Some(json!("0.1.0")));
        assert_eq!(ids(&registry), ["hello", "quiet"]);
        assert_eq!(registry.line(), "2 plugins, 2 enabled, 2 verbs");
        let forms = crate::entitlements::forms::forms(&registry);
        assert!(forms.iter().any(|f| f.decl.form == "quiet-paper"));

        let gone = registry.unseat("quiet").expect("its process");
        assert_eq!(gone.sandbox(), "one");
        assert!(moved(&lanes.events));
        assert!(call(&registry, "quiet/hush", b"{}").is_none());
        assert_eq!(
            refused(&registry, "quiet/hush", Scope::Local),
            (
                404,
                json!("unknown_route"),
                json!("no route answers `quiet/hush`")
            )
        );
        assert_eq!(value(&registry, "quiet"), None);
        assert_eq!(ids(&registry), ["hello"]);
        assert_eq!(registry.line(), "1 plugins, 1 enabled, 1 verbs");
        let forms = crate::entitlements::forms::forms(&registry);
        assert!(!forms.iter().any(|f| f.decl.form == "quiet-paper"));
        assert!(registry.unseat("quiet").is_none());
        assert!(!moved(&lanes.events), "nothing to unseat, nothing moved");
        assert_eq!(
            call(&registry, "hello/wave", b"{}").expect("hello").status,
            200
        );
    }

    #[test]
    fn a_refused_seat_changes_nothing() {
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(Hello::default()), &wake, None);
        registry
            .seat(
                of(&quiet("0.1.0", "hush")),
                Some(process("one")),
                None,
                Default::default(),
            )
            .expect("seated");
        assert!(moved(&lanes.events));
        let before = (rows_of(&registry), registry.references(), registry.line());
        let claims_hello = quiet("0.2.0", "hush").replace(
            "version = \"0.2.0\"",
            "version = \"0.2.0\"\nclaims = [\"quiet\", \"hello\"]",
        );
        let refusals = [
            (
                of(&claims_hello),
                "plugin quiet: claims `hello`, which plugin hello holds",
            ),
            (
                Arc::new(Of {
                    toml: quiet("0.2.0", "hush"),
                    handlers: false,
                    off: false.into(),
                }),
                "plugin `quiet` declares `quiet/hush` under [[kernel.verbs]] in its taji-plugin.toml, but registers no handler for it with Build::verb",
            ),
            (
                of(&quiet("0.2.0", "wave").replace("quiet/wave", "link/venue/link")),
                "plugin quiet: route `link/venue/link` can bind the core verb `link/venue/link`",
            ),
        ];
        for (plugin, why) in refusals {
            let refused = registry.seat(plugin, Some(process("two")), None, Default::default());
            assert_eq!(refused.map(|_| ()), Err(why.to_string()));
            assert!(!moved(&lanes.events), "{why}");
            assert_eq!(
                (rows_of(&registry), registry.references(), registry.line()),
                before
            );
            let reply = call(&registry, "quiet/hush", b"{}").expect("still seated");
            assert_eq!(body(&reply), json!({"from": "0.1.0"}));
        }
        assert_eq!(
            registry.unseat("quiet").expect("its process").sandbox(),
            "one"
        );
    }

    #[test]
    fn a_seat_replaces_the_plugin_holding_its_id() {
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(Hello::default()), &wake, None);
        registry
            .seat(
                of(&quiet("0.1.0", "hush")),
                Some(process("one")),
                None,
                Default::default(),
            )
            .expect("seated");
        assert!(moved(&lanes.events));
        // The same claim, node and form as the plugin it replaces: weighed without it.
        let replaced = registry
            .seat(
                of(&quiet("0.2.0", "speak")),
                Some(process("two")),
                None,
                Default::default(),
            )
            .expect("replaced");
        assert_eq!(replaced.expect("the old process").sandbox(), "one");
        assert!(moved(&lanes.events));
        assert!(call(&registry, "quiet/hush", b"{}").is_none());
        let reply = call(&registry, "quiet/speak", b"{}").expect("the new verb");
        assert_eq!(body(&reply), json!({"from": "0.2.0"}));
        assert_eq!(value(&registry, "quiet"), Some(json!("0.2.0")));
        assert_eq!(ids(&registry), ["hello", "quiet"]);
        assert_eq!(rows_of(&registry)[1]["version"], "0.2.0");
        assert_eq!(registry.line(), "2 plugins, 2 enabled, 2 verbs");
        let forms = crate::entitlements::forms::forms(&registry);
        assert_eq!(
            forms
                .iter()
                .filter(|f| f.decl.form == "quiet-paper")
                .count(),
            1
        );
        assert_eq!(
            registry.unseat("quiet").expect("its process").sandbox(),
            "two"
        );
    }

    #[test]
    fn a_compiled_in_id_is_never_replaced() {
        let (plugins, state) = (plugins_dir(), tempfile::tempdir().unwrap());
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.add(Arc::new(Hello::default()), &wake, None);
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let before = (rows_of(&registry), registry.line());
        let hello = HELLO.replace("version = \"0.1.0\"", "version = \"0.2.0\"");
        let echo = quiet("0.2.0", "hush").replace("quiet", "echo");
        for (id, toml) in [("hello", hello), ("echo", echo)] {
            assert_eq!(
                registry
                    .seat(of(&toml), None, None, Default::default())
                    .map(|_| ()),
                Err(format!("plugin {id}: added twice"))
            );
            assert!(registry.unseat(id).is_none(), "{id}");
        }
        assert!(!moved(&lanes.events));
        assert_eq!((rows_of(&registry), registry.line()), before);
        assert_eq!(
            call(&registry, "hello/wave", b"{}").expect("hello").status,
            200
        );
    }

    /// Two directories holding one id: the second's row names both.
    #[test]
    #[cfg(debug_assertions)]
    fn a_plugin_added_twice_names_both_directories() {
        let (plugins, state) = (plugins_dir(), tempfile::tempdir().unwrap());
        let root = dunce::canonicalize(plugins.path()).unwrap();
        let (first, again) = (root.join("echo"), root.join("echo_again"));
        std::fs::create_dir(&again).unwrap();
        for file in ["taji-plugin.toml", "bin"] {
            std::fs::copy(first.join(file), again.join(file)).unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let reasons: Vec<&Value> = (rows.as_array().unwrap().iter())
            .filter(|row| row["id"] == "echo")
            .map(|row| &row["reason"])
            .collect();
        assert_eq!(
            reasons,
            [
                &Value::Null,
                &json!(format!(
                    "plugin echo: added twice, by {} and {}",
                    first.display(),
                    again.display()
                ))
            ]
        );
    }

    /// The built-ins' `sma`, under its own id.
    struct Sma;
    impl Plugin for Sma {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"sma\"\nname = \"Sma\"\nversion = \"0.1.0\"\n[[kernel.indicators]]\nname = \"sma\"\n",
            )
        }
        fn build(&self, b: &mut Build) {
            b.indicator(taji_plugin::indicators::defs::by_name("sma").expect("a built-in"));
        }
    }

    #[test]
    fn an_indicator_two_plugins_register_is_refused() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(::indicators::Indicators), &wake, None);
        assert_eq!(
            registry.admit(Arc::new(Sma), &wake, Default::default()),
            Err("plugin sma: indicator sma is registered twice".into())
        );
        assert_eq!(registry.indicators().defs().count(), 110);
    }

    /// A compiled-in plugin `id`, claiming `id`, adding `keys` (node, key).
    struct Keyed(&'static str, &'static [(&'static str, &'static str)]);
    impl Plugin for Keyed {
        fn manifest(&self) -> Manifest {
            let fields: String = (self.1.iter())
                .map(|(node, key)| {
                    format!("[[kernel.fields]]\nnode = \"{node}\"\nkey = \"{key}\"\n")
                })
                .collect();
            Manifest::parse(&format!(
                "id = \"{0}\"\nname = \"Keyed\"\nversion = \"0.1.0\"\n{fields}",
                self.0
            ))
        }
        fn build(&self, b: &mut Build) {
            let id = self.0;
            for (node, key) in self.1 {
                b.field(node, key, move |_| Some(json!(id)));
            }
        }
    }

    /// P9: no field key is read by registration order, so the root and a
    /// Desk's summary cannot answer two plugins' values under one key.
    #[test]
    fn a_field_key_another_plugin_adds_to_its_node_is_refused() {
        const DUP: Keyed = Keyed("dup", &[("", "dup_k"), ("desk/{desk}", "dup_k")]);
        const DUP_K: Keyed = Keyed("dup_k", &[("", "dup_k")]);
        for (first, second) in [(DUP, DUP_K), (DUP_K, DUP)] {
            let (wake, _lanes) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            let (first_id, second_id) = (first.0, second.0);
            registry
                .admit(Arc::new(first), &wake, Default::default())
                .expect(first_id);
            assert_eq!(
                registry.admit(Arc::new(second), &wake, Default::default()),
                Err(format!(
                    "plugin {second_id}: field key `dup_k` of node `` is registered twice"
                ))
            );
            assert_eq!(registry.fields(""), [("dup_k", json!(first_id))]);
        }
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        let twice = Keyed("twice", &[("", "twice"), ("", "twice")]);
        assert_eq!(
            registry.admit(Arc::new(twice), &wake, Default::default()),
            Err("plugin twice: field key `twice` of node `` is registered twice".into())
        );
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        for keyed in [
            Keyed("one", &[("", "one_k")]),
            Keyed("one_k", &[("desk/{desk}", "one_k")]),
        ] {
            registry
                .admit(Arc::new(keyed), &wake, Default::default())
                .expect("another node");
        }
    }

    /// A field joins the root or a Desk's summary, the only nodes it is read
    /// on, so the desk check of a pushed value always has a `{desk}` to read.
    #[test]
    fn a_field_on_another_node_is_refused() {
        for keyed in [
            Keyed("deskd", &[("desk/{d}", "deskd")]),
            Keyed("charted", &[("desk/{desk}/chart", "charted")]),
        ] {
            let (id, node) = (keyed.0, keyed.1[0].0);
            let (wake, _lanes) = crate::data::wake_lanes();
            let mut registry = Registry::new(&wake, None);
            assert_eq!(
                registry.admit(Arc::new(keyed), &wake, Default::default()),
                Err(format!(
                    "plugin {id}: field node `{node}` is neither \"\" (the root) nor `desk/{{desk}}` (a Desk's summary)"
                ))
            );
        }
    }

    /// P9: a field key sits under its plugin's claims, whether the plugin is
    /// compiled in or a process.
    #[test]
    fn a_field_key_outside_the_claims_is_refused() {
        let why = "plugin outside: field key `zeta` is neither a claim of its plugin ([\"outside\"]) nor `<claim>_<word>`";
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        assert_eq!(
            registry.admit(
                Arc::new(Keyed("outside", &[("", "zeta")])),
                &wake,
                Default::default()
            ),
            Err(why.into())
        );
        assert_eq!(registry.fields(""), []);
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(
            plugins.path(),
            "outside",
            "\n[[kernel.fields]]\nnode = \"desk/{desk}\"\nkey = \"zeta\"\n",
        );
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(
            said(&registry),
            [(json!("outside"), json!(false), json!(why))]
        );
    }

    /// `root/<id>`, a process plugin shipping the script indicator `row`
    /// (its `[[kernel.indicators]]` keys), and `files`.
    fn scripted(root: &Path, id: &str, row: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let toml = format!(
            "id = \"{id}\"\nname = \"Scripted\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n[process]\nrun = [\"bin\"]\n[[kernel.indicators]]\n{row}\n"
        );
        std::fs::write(dir.join("taji-plugin.toml"), toml).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        dir
    }

    const RSI: &str = include_str!("../../../../plugins/hello/indicators/hello_rsi.rs");

    /// `dir`'s process plugin, loaded idle as an install seats it.
    fn hosted(dir: &Path, state: &Path) -> Result<taji_host::Hosted, String> {
        taji_host::load(
            dir,
            state,
            &Err(String::new()),
            &crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
            taji_host::Kind::Installed,
            taji_host::proxy::system,
            |_| Ok(taji_host::Backend::Unsandboxed),
        )
        .map_err(|(_, why)| why)
    }

    #[test]
    fn heavy_a_process_plugins_script_seats_into_the_catalog_and_leaves_with_it() {
        use crate::indicators::tests::{engine, ohlcv, seat_as};
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let row = "name = \"outside_rsi\"\nsource = \"rsi.rs\"";
        let dir = scripted(root.path(), "outside", row, &[("rsi.rs", RSI)]);
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.add(Arc::new(::indicators::Indicators), &wake, None);
        let host = registry.indicators();
        assert!(host.script("outside_rsi").is_none());

        let plugin = hosted(&dir, state.path()).expect("loaded");
        let process = plugin.process().clone();
        (registry.seat(
            Arc::new(plugin),
            Some(process),
            Some(&dir),
            Default::default(),
        ))
        .expect("seated");
        assert!(moved(&lanes.events));
        host.replug(registry.scripts(), registry.layers());
        let (version, owner) = host.script("outside_rsi").expect("in the catalog");
        assert_eq!((&*version.source, &*owner), (RSI, "outside"));
        assert!(registry.indicators().script("outside_rsi").is_some());

        let (mut engine, _) = engine(&ohlcv(300), &[]);
        let id = seat_as(
            &mut engine,
            taji_chart_objects::ObjectId::new(),
            "outside_rsi",
            json!({}),
        );
        let mut store = crate::indicators::Store::new(host.clone());
        let (column, fault) = computed(&mut store, &engine, id);
        assert_eq!((column.len(), fault), (300, None));

        registry.unseat("outside").expect("its process");
        assert!(moved(&lanes.events));
        host.replug(registry.scripts(), registry.layers());
        assert!(host.script("outside_rsi").is_none());
        assert!(registry.indicators().script("outside_rsi").is_none());
        let (column, fault) = computed(&mut store, &engine, id);
        let why = "no indicator outside_rsi";
        assert_eq!((column.len(), fault.as_deref()), (0, Some(why)));

        let boot = tempfile::tempdir().unwrap();
        scripted(boot.path(), "outside", row, &[("rsi.rs", RSI)]);
        let mut registry = Registry::new(&wake, None);
        registry.host(
            boot.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert_eq!(rows_of(&registry)[0]["indicators"], json!(["outside_rsi"]));
        assert!(registry.indicators().script("outside_rsi").is_some());
    }

    /// The process plugin `id` in `root`, `start` its `[process]` table's
    /// last line: its program adds a line to `starts` in its `HOME` at each
    /// start and says its hello; then, where `exits`, it exits 3 once it
    /// reads the hello's answer, else answers every call `ok`.
    #[cfg(unix)]
    fn starter(root: &Path, id: &str, start: &str, exits: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = root.join(id);
        std::fs::create_dir(&dir).unwrap();
        let manifest = format!(
            "id = \"{id}\"\nname = \"Starter\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n{start}\n"
        );
        std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
        let exit = if exits { "exit 3" } else { "" };
        let program = format!(
            r#"#!/bin/sh
echo >> "$HOME/starts"
printf '%s\n' '{{"hello":"taji-plugin/1","id":"{id}"}}'
IFS= read -r hello
{exit}
while IFS= read -r line; do
  case $line in
    *'"id":'*) n=${{line#*\"id\":}}; n=${{n%%[,\}}]*}}; printf '{{"id":%s,"ok":null}}\n' "$n" ;;
  esac
done
"#
        );
        let bin = dir.join("bin");
        std::fs::write(&bin, program).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    /// How many times `id`'s program has started, by its `starts` file.
    #[cfg(unix)]
    fn starts(state: &Path, id: &str) -> usize {
        let file = state.join("plugins").join(id).join("data").join("starts");
        std::fs::read_to_string(file).map_or(0, |text| text.lines().count())
    }

    #[test]
    #[cfg(unix)]
    fn heavy_a_boot_plugin_runs_with_no_call() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        starter(plugins.path(), "early", "start = \"boot\"", false);
        starter(plugins.path(), "late", "", false);
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let (early, late) = (registry.process("early"), registry.process("late"));
        let (early, late) = (early.expect("admitted"), late.expect("admitted"));
        assert!(!early.up(), "admitted, it waits for the kernel to run");
        let rt = tokio::runtime::Runtime::new().unwrap();
        registry.run(rt.handle());
        assert_eq!(
            read(&registry.tables).holds.keys().collect::<Vec<_>>(),
            ["early"],
            "only a start = \"boot\" plugin is held"
        );
        taji_types::testing::until("early started with no call", || early.up());
        assert_eq!(starts(state.path(), "early"), 1);
        assert!(
            !late.up(),
            "a plugin without start = \"boot\" waits for its first call"
        );
        rt.block_on(registry.stop());
    }

    /// A bundled plugin that runs from boot waits for your consent: nothing
    /// of it is admitted, so the kernel's run starts none, and its row says
    /// why and what you would consent to.
    #[test]
    #[cfg(unix)]
    fn a_bundled_boot_plugin_waits_for_consent() {
        let (bundled, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        starter(bundled.path(), "early", "start = \"boot\"", false);
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.bundle(
            bundled.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        assert!(registry.process("early").is_none(), "nothing admitted");
        let rt = tokio::runtime::Runtime::new().unwrap();
        registry.run(rt.handle());
        assert!(read(&registry.tables).holds.is_empty(), "nothing held");
        assert_eq!(starts(state.path(), "early"), 0);
        let row = rows_of(&registry)[0].clone();
        assert_eq!(
            (&row["id"], &row["enabled"], &row["reason"]),
            (&json!("early"), &json!(false), &json!("consent")),
            "{row}"
        );
        assert!(row["consent"]["digest"].is_string(), "{row}");
        rt.block_on(registry.stop());
    }

    #[test]
    #[cfg(unix)]
    fn heavy_a_boot_plugin_is_restarted_without_a_call() {
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = starter(root.path(), "again", "start = \"boot\"", true);
        let (wake, _lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        let rt = tokio::runtime::Runtime::new().unwrap();
        registry.run(rt.handle());
        let plugin = hosted(&dir, state.path()).expect("loaded");
        let process = plugin.process().clone();
        let row = Origin {
            source: PluginSource::Installed,
            ..Origin::default()
        };
        (registry.seat(Arc::new(plugin), Some(process), Some(&dir), row)).expect("seated");
        taji_types::testing::until("started at its seat, then again after its exit", || {
            starts(state.path(), "again") >= 2
        });
        let gone = registry.unseat("again").expect("its process");
        assert!(
            read(&registry.tables).holds.is_empty(),
            "unseated, nothing restarts it"
        );
        rt.block_on(gone.stop());
    }

    /// Decision 11: a seated process plugin's fifth exit in ten minutes turns
    /// its process off, and its seat tells the loop the plugins moved, so its
    /// process rows are held `plugin_off` (its current reads it down).
    #[test]
    #[cfg(unix)]
    fn heavy_a_process_turned_off_tells_the_loop_its_rows_are_down() {
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = starter(root.path(), "turns", "", true);
        let record = crate::install::Record {
            version: "0.1.0".into(),
            publisher: "test".into(),
            sha256: "digest".into(),
            lines: Vec::new(),
            enabled: true,
            written: None,
            bundled: false,
        };
        let records = std::collections::BTreeMap::from([("turns", record)]);
        std::fs::write(
            state.path().join("plugins.json"),
            serde_json::to_vec(&records).unwrap(),
        )
        .unwrap();
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Arc::new(Registry::new(&wake, None));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        registry.run(rt.handle());
        let plugin = hosted(&dir, state.path()).expect("loaded");
        let process = plugin.process().clone();
        let row = Origin {
            source: PluginSource::Installed,
            ..Origin::default()
        };
        (registry.seat(Arc::new(plugin), Some(process.clone()), Some(&dir), row)).expect("seated");
        let moved = || {
            (lanes.events.try_iter())
                .filter(|e| matches!(e, UserEvent::PluginsMoved { .. }))
                .count()
        };
        moved();
        let current = crate::strategies::running(state.path(), Arc::downgrade(&registry));
        assert!(!current("turns").expect("recorded").down);

        rt.block_on(async {
            for backoff in [1, 2, 4, 8, 0] {
                let call = json!({ "route": "turns/say", "bindings": {}, "args": {} });
                assert!(process.call("verb", call).await.is_err());
                tokio::time::pause();
                tokio::time::advance(std::time::Duration::from_secs(backoff)).await;
                tokio::time::resume();
            }
        });
        assert!(process.status().is_err(), "its fifth exit turned it off");
        assert_eq!(moved(), 1, "its turn off told the loop once");
        let now = current("turns").expect("recorded");
        assert!(now.down && !now.off, "{now:?}");
        rt.block_on(process.stop());
    }

    #[test]
    fn heavy_a_process_plugins_script_outside_its_folder_missing_native_or_broken_refuses_the_seat()
    {
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(root.path().join("x.rs"), RSI).unwrap();
        let dir = scripted(
            root.path(),
            "climbs",
            "name = \"x\"\nsource = \"../x.rs\"",
            &[],
        );
        assert_eq!(
            hosted(&dir, state.path()).map(drop),
            Err("[[kernel.indicators]] x `source` `../x.rs` is outside its directory".into())
        );
        let dir = scripted(root.path(), "gone", "name = \"x\"\nsource = \"x.rs\"", &[]);
        let why = hosted(&dir, state.path()).map(drop).unwrap_err();
        assert!(
            why.starts_with("[[kernel.indicators]] x `source` `x.rs`: "),
            "{why}"
        );

        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, Some(state.path()));
        let dir = scripted(root.path(), "native", "name = \"sma\"", &[]);
        let plugin = hosted(&dir, state.path()).expect("nothing to read");
        assert_eq!(
            registry.seat(Arc::new(plugin), None, Some(&dir), Default::default()).map(drop),
            Err("unsupported in a process plugin: the native indicator `sma`: a process plugin's [[kernel.indicators]] row ships a script as `source`".into())
        );
        let row = "name = \"x\"\nsource = \"x.rs\"";
        let dir = scripted(root.path(), "broken", row, &[("x.rs", "pub struct")]);
        let plugin = hosted(&dir, state.path()).expect("loaded");
        let why = (registry.seat(Arc::new(plugin), None, Some(&dir), Default::default()))
            .map(drop)
            .unwrap_err();
        assert!(
            why.starts_with("plugin broken: indicator x does not compile: "),
            "{why}"
        );
        assert!(!moved(&lanes.events));
        assert!(registry.scripts().is_empty());
    }

    /// In a package with no compiler a plugin's script is held on that
    /// sentence and refuses nothing: its plugin seats.
    #[test]
    fn a_script_in_a_package_with_no_compiler_is_held_and_refuses_no_seat() {
        let script = taji_plugin::Script {
            name: "x".into(),
            source: "not Rust".into(),
        };
        let why = "no Rust compiler at bin/taji-rustc/bin/rustc: Taji's install is incomplete";
        let held = compiled("gex", script, Err(why.into())).expect("held, not refused");
        assert_eq!(
            (
                held.definition(),
                held.manifest.is_none(),
                held.held.as_deref()
            ),
            ("x@1".to_owned(), true, Some(why))
        );
    }

    /// A process plugin whose script is AssemblyScript is refused at its seat,
    /// naming the plugin and its script, before anything compiles it.
    #[test]
    fn a_process_plugins_assemblyscript_script_refuses_the_seat() {
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, Some(state.path()));
        let row = "name = \"x\"\nsource = \"x.ts\"";
        let source = "import { indicator } from \"taji\";\nindicator(\"X\", \"own\");\n";
        let dir = scripted(root.path(), "old", row, &[("x.ts", source)]);
        let plugin = hosted(&dir, state.path()).expect("loaded");
        assert_eq!(
            (registry.seat(Arc::new(plugin), None, Some(&dir), Default::default())).map(drop),
            Err("plugin old: indicator x is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)".into())
        );
        assert!(!moved(&lanes.events));
        assert!(registry.scripts().is_empty());
    }

    /// One script indicator, `name`, enabled while `on` holds.
    struct Scripted {
        name: &'static str,
        on: Arc<std::sync::atomic::AtomicBool>,
    }
    impl Plugin for Scripted {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"scripted\"\nname = \"Scripted\"\nversion = \"0.1.0\"\n[[kernel.indicators]]\nname = \"{}\"\nsource = \"x.rs\"\n",
                self.name
            ))
        }
        fn enabled(&self) -> Result<(), String> {
            match self.on.load(Ordering::Relaxed) {
                true => Ok(()),
                false => Err("switched off".into()),
            }
        }
        fn build(&self, b: &mut Build) {
            b.script(
                self.name,
                include_str!("../../../../plugins/hello/indicators/hello_rsi.rs"),
            );
        }
    }

    /// The built-ins and `plugin`, and the catalog they register.
    fn catalog(plugin: Arc<dyn Plugin>) -> taji_indicators_host::IndicatorHost {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(::indicators::Indicators), &wake, None);
        registry.add(plugin, &wake, None);
        registry.indicators()
    }

    /// `binding`'s first column after one pass over `engine`, and its fault.
    fn computed(
        store: &mut crate::indicators::Store,
        engine: &taji_chart::ChartEngine,
        binding: taji_chart_objects::ObjectId,
    ) -> (Vec<f64>, Option<String>) {
        crate::indicators::tests::pass(store, &[(1, engine)], std::time::Instant::now());
        let read = store.read(binding).expect("the binding is listed");
        let column = read.columns.first().map_or_else(Vec::new, |c| c.to_vec());
        (column, read.fault.map(|f| f.message))
    }

    #[test]
    fn heavy_a_script_registers_resolves_and_computes_the_built_ins_rsi() {
        use crate::indicators::tests::{engine, ohlcv, seat_as};
        let host = catalog(Arc::new(::hello::Hello::default()));
        assert_eq!(
            (host.scripts().iter())
                .filter(|(_, owner)| owner.plugin.to_string() == "hello")
                .map(|(v, owner)| (v.name.clone(), owner.plugin.to_string()))
                .collect::<Vec<_>>(),
            [("hello_rsi".to_string(), "hello".to_string())]
        );
        assert!(matches!(
            host.resolve(None, "hello_rsi@0.1.0"),
            Ok(taji_indicators_host::Found::Script(None, _))
        ));
        assert!(host.resolve(None, "hello_rsi@1").is_err(), "no integer pin");
        let defaults = (taji_plugin::indicators::defs::by_name("rsi")
            .unwrap()
            .defaults)();
        let (mut engine, ids) = engine(&ohlcv(300), &[("rsi", &defaults.to_string())]);
        let script = seat_as(
            &mut engine,
            taji_chart_objects::ObjectId::new(),
            "hello_rsi",
            json!({}),
        );
        let mut store = crate::indicators::Store::new(host);
        let (built_in, none) = computed(&mut store, &engine, ids[0]);
        let (scripted, fault) = computed(&mut store, &engine, script);
        assert_eq!((none, fault), (None, None));
        assert_eq!(scripted.len(), 300);
        for (i, (&w, &g)) in built_in.iter().zip(&scripted).enumerate() {
            assert_eq!(w.is_nan(), g.is_nan(), "row {i}: {g} vs {w}");
            if !w.is_nan() {
                assert!(
                    (g - w).abs() <= 1e-9 * w.abs().max(g.abs()),
                    "row {i}: {g} vs {w}"
                );
            }
        }
    }

    #[test]
    fn heavy_a_disabled_plugins_binding_is_kept_and_faults_with_the_reason() {
        use crate::indicators::tests::{engine, ohlcv, seat_as};
        use taji_chart_objects::IndicatorRegistry;
        let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let host = catalog(Arc::new(Scripted {
            name: "switched",
            on: on.clone(),
        }));
        let (mut engine, _) = engine(&ohlcv(300), &[]);
        let id = seat_as(
            &mut engine,
            taji_chart_objects::ObjectId::new(),
            "switched",
            json!({}),
        );
        let mut store = crate::indicators::Store::new(host.clone());
        assert_eq!(computed(&mut store, &engine, id).1, None);

        on.store(false, Ordering::Relaxed);
        let (column, fault) = computed(&mut store, &engine, id);
        let why = "scripted is disabled: switched off";
        assert_eq!((column.len(), fault.as_deref()), (0, Some(why)));
        let source = taji_chart_objects::ChartObjectSource {
            owner: taji_chart_objects::ObjectOwner::User,
            desk_id: taji_types::DeskId::new(),
            model: None,
            turn_id: None,
        };
        let refused = host.get_or_build(
            "switched",
            json!({}),
            taji_chart_objects::ObjectId::new(),
            source.clone(),
        );
        assert!(
            matches!(&refused, Err(taji_chart_objects::RegistryError::InvalidParams { message }) if message == why),
            "an add is refused with the reason"
        );
        let record = taji_pane_layout::persist::IndicatorRecord {
            id,
            snapshot: taji_chart_objects::IndicatorBindingSnapshot {
                definition: "switched".into(),
                params: json!({}),
            },
            z_index: 0,
            visible: true,
            locked: false,
        };
        let held = crate::kernel::rebind_indicator(&host, source.desk_id, &record)
            .expect("a restore keeps it");
        assert_eq!(held.id(), id);

        on.store(true, Ordering::Relaxed);
        let (column, fault) = computed(&mut store, &engine, id);
        assert_eq!((column.len(), fault), (300, None));
    }

    #[test]
    fn heavy_every_registered_script_passes_its_check() {
        let host = catalog(Arc::new(::hello::Hello::default()));
        assert!(!host.scripts().is_empty());
        for (version, owner) in host.scripts().iter() {
            let plugin = &owner.plugin;
            let answer = crate::wire::to_wire(crate::customs::check(&version.source, &[]));
            let what = format!("{plugin} {}: {answer}", version.name);
            assert_eq!(answer["errors"], json!([]), "{what}");
            let report = &answer["report"];
            assert!(report["fault"].is_null(), "{what}");
            let rows =
                ["invariants", "tests"].map(|k| report[k].as_array().cloned().unwrap_or_default());
            assert!(rows.iter().flatten().all(|row| row["ok"] == true), "{what}");
        }
    }

    #[test]
    #[should_panic(expected = "plugin scripted: indicator rsi is registered twice")]
    fn a_name_registered_twice_ends_the_boot() {
        catalog(Arc::new(Scripted {
            name: "rsi",
            on: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }));
    }

    /// Posts [`Waved`] from its verb.
    struct Poster;
    impl Plugin for Poster {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"poster\"\nname = \"Poster\"\nversion = \"0.1.0\"\n\n[[kernel.verbs]]\nroute = \"poster/post\"\ndescription = \"Posts.\"\nschema = { type = \"object\" }\n",
            )
        }
        fn build(&self, k: &mut Build) {
            k.verb("poster/post", Wave);
        }
    }

    /// The id the event `poster/post` posts carries.
    fn posted(registry: &Registry, events: &std::sync::mpsc::Receiver<UserEvent>) -> PluginId {
        assert_eq!(
            call(registry, "poster/post", b"{}").expect("seated").status,
            200
        );
        let posted: Vec<UserEvent> = events.try_iter().collect();
        match posted.as_slice() {
            [UserEvent::Plugin(id, _)] => *id,
            other => panic!("posted {other:?}"),
        }
    }

    #[test]
    fn an_event_for_an_unseated_plugin_is_dropped() {
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        registry
            .seat(Arc::new(Poster), None, None, Default::default())
            .expect("seated");
        assert!(moved(&lanes.events));
        let first = posted(&registry, &lanes.events);
        assert!(registry.plugin(first).is_some());
        registry.unseat("poster");
        assert!(moved(&lanes.events));
        assert!(
            registry.plugin(first).is_none(),
            "the loop finds no plugin for it"
        );
        registry
            .seat(Arc::new(Poster), None, None, Default::default())
            .expect("seated again");
        assert!(moved(&lanes.events));
        let second = posted(&registry, &lanes.events);
        assert_ne!(first, second, "a vacated slot is never reused");
        assert!(registry.plugin(first).is_none());
        assert!(registry.plugin(second).is_some());
    }

    /// Keeps the `Post` its `build` is handed, then disagrees with its
    /// manifest: refused after `build` ran.
    #[derive(Default)]
    struct Candidate(Arc<Mutex<Option<Post>>>);
    impl Plugin for Candidate {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"candidate\"\nname = \"Candidate\"\nversion = \"0.1.0\"\n\n[[kernel.verbs]]\nroute = \"candidate/go\"\ndescription = \"Goes.\"\nschema = { type = \"object\" }\n",
            )
        }
        fn build(&self, k: &mut Build) {
            *self.0.lock().unwrap() = Some(k.post.clone());
        }
    }

    #[test]
    fn a_refused_seat_burns_its_index() {
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        let candidate = Candidate::default();
        let kept = candidate.0.clone();
        let refused = registry.seat(Arc::new(candidate), None, None, Default::default());
        assert!(refused.is_err(), "it disagrees with its manifest");
        assert!(!moved(&lanes.events));
        registry
            .seat(Arc::new(Poster), None, None, Default::default())
            .expect("seated");
        assert!(moved(&lanes.events));
        let poster = posted(&registry, &lanes.events);
        kept.lock().unwrap().as_ref().expect("built").post(Waved);
        let posted: Vec<UserEvent> = lanes.events.try_iter().collect();
        let [UserEvent::Plugin(dead, _)] = posted.as_slice() else {
            panic!("posted {posted:?}")
        };
        assert_ne!(*dead, poster, "the newcomer never hears it");
        assert!(registry.plugin(*dead).is_none(), "the loop drops it");
    }

    /// Each closure records whether a writer took the registry's write lock
    /// while it ran: one run under the lock would wait out the writer.
    #[derive(Clone, Default)]
    struct Probe {
        registry: Arc<std::sync::OnceLock<std::sync::Weak<Registry>>>,
        ran: Arc<Mutex<Vec<(&'static str, bool)>>>,
    }

    impl Probe {
        fn probe(&self, at: &'static str) {
            let registry = (self.registry.get())
                .and_then(std::sync::Weak::upgrade)
                .expect("the registry");
            let (wrote, written) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                registry.unseat("nobody");
                let _ = wrote.send(());
            });
            let free = written
                .recv_timeout(std::time::Duration::from_secs(2))
                .is_ok();
            self.ran.lock().unwrap().push((at, free));
        }
    }

    impl Plugin for Probe {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "probe"
name = "Probe"
version = "0.1.0"

[[kernel.verbs]]
route = "probe/go"
description = "Goes."
schema = { type = "object" }

[[kernel.nodes]]
path = "probe"
description = "probes"

[[kernel.fields]]
node = ""
key = "probe_field"
description = "probes"
"#,
            )
        }
        fn enabled(&self) -> Result<(), String> {
            self.probe("enabled");
            Ok(())
        }
        fn build(&self, k: &mut Build) {
            self.probe("build");
            k.verb("probe/go", Hush);
            let probe = self.clone();
            k.node("probe", move |_| {
                probe.probe("read");
                Some(Ok(json!({})))
            });
            let probe = self.clone();
            k.line("probe", move |_| {
                probe.probe("line");
                Some("probes".into())
            });
            let probe = self.clone();
            k.field("", "probe_field", move |_| {
                probe.probe("field");
                Some(json!(1))
            });
        }
    }

    /// The re-entry risk: no plugin closure runs under the registry's lock,
    /// so none that reads the registry again waits behind a waiting writer.
    #[test]
    fn no_plugin_closure_runs_under_the_registrys_lock() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let registry = Arc::new(Registry::new(&wake, None));
        let probe = Probe::default();
        let _ = probe.registry.set(Arc::downgrade(&registry));
        registry
            .seat(Arc::new(probe.clone()), None, None, Default::default())
            .expect("seated");
        assert_eq!(
            call(&registry, "probe/go", b"{}").expect("seated").status,
            200
        );
        assert!(value(&registry, "probe").is_some());
        assert_eq!(registry.describe("probe").as_deref(), Some("probes"));
        assert_eq!(registry.fields(""), vec![("probe_field", json!(1))]);
        assert_eq!(rows_of(&registry)[0]["enabled"], true);
        assert_eq!(registry.line(), "1 plugins, 1 enabled, 1 verbs");
        let ran = probe.ran.lock().unwrap().clone();
        let mut at: Vec<&str> = ran.iter().map(|(at, _)| *at).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at, ["build", "enabled", "field", "line", "read"]);
        let held: Vec<_> = ran.iter().filter(|(_, free)| !free).collect();
        assert!(held.is_empty(), "ran under the lock: {held:?}");
    }

    /// `id`'s manifest with a `taji` range, `extra` (tables or keys before
    /// any table) and a `[ui]` of one pane, its icon `ui/levels.svg`.
    pub(crate) fn windowed(id: &str, extra: &str) -> String {
        format!(
            r#"id = "{id}"
name = "Framed"
version = "0.1.0"
taji = ">=0.4, <0.5"
{extra}
[[ui.panes]]
kind = "{id}.levels"
label = "Levels"
icon = "ui/levels.svg"
"#
        )
    }

    /// `root/<id>`, holding `manifest` and `files`, each its own path as its bytes.
    pub(crate) fn package(root: &Path, id: &str, manifest: &str, files: &[&str]) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
        for file in files {
            std::fs::write(dir.join(file), file).unwrap();
        }
        dir
    }

    /// The `ui` key [`windowed`]`(id, …)`'s row carries.
    fn ui_row(id: &str) -> Value {
        json!({
            "frame": format!("/plugin/{id}/frame"),
            "name": "Framed",
            "panes": [{"kind": format!("{id}.levels"), "label": "Levels", "icon": format!("/plugin/{id}/ui/levels.svg"), "props": null, "readiness": []}],
            "items": [],
            "reads": [],
            "trades": false,
        })
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_ui_without_its_bundle_or_an_icon_is_refused_on_host_and_on_seat() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let process = "\n[process]\nrun = [\"bin\"]\n";
        let mut missing = Vec::new();
        for (id, files, gone) in [
            ("framed", &["bin", "ui/index.js", "ui/levels.svg"][..], None),
            ("unpacked", &["bin", "ui/levels.svg"], Some("ui/index.js")),
            ("iconless", &["bin", "ui/index.js"], Some("ui/levels.svg")),
        ] {
            let dir = package(plugins.path(), id, &windowed(id, process), files);
            if let Some(file) = gone {
                let dir = dunce::canonicalize(dir).unwrap();
                missing.push((
                    id,
                    format!(
                        "its [ui] is declared and {file} is missing: bun run ui/pack.ts {}",
                        dir.display()
                    ),
                ));
            }
        }
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let row = |id: &str| {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(
            (
                row("framed")["enabled"].clone(),
                row("framed")["ui"].clone()
            ),
            (json!(true), ui_row("framed"))
        );
        for (id, why) in &missing {
            let row = row(id);
            assert_eq!(
                (row["enabled"].clone(), row["reason"].clone(), row.get("ui")),
                (json!(false), json!(why), None),
                "{id}"
            );
        }

        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        let solo = windowed("solo", "");
        let unpacked = package(plugins.path(), "solo", &solo, &["ui/levels.svg"]);
        let before = rows_of(&registry);
        assert_eq!(
            registry
                .seat(of(&solo), None, Some(&unpacked), Default::default())
                .map(|_| ()),
            Err(format!(
                "its [ui] is declared and ui/index.js is missing: bun run ui/pack.ts {}",
                unpacked.display()
            ))
        );
        assert!(!moved(&lanes.events));
        assert_eq!(rows_of(&registry), before);
        assert!(registry.ui("solo").is_none());
    }

    #[test]
    fn a_refused_bundled_plugins_row_is_this_builds() {
        let (bundled, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let process = "\n[process]\nrun = [\"bin\"]\n";
        let files = ["bin", "ui/index.js", "ui/levels.svg"];
        package(bundled.path(), "proc", &windowed("proc", process), &files);
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        let shut = "no sandbox: the canary was not refused `tcp 1.1.1.1:443`";
        registry.bundle(
            bundled.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Err(shut.into()),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let [row] = rows.as_array().unwrap().as_slice() else {
            panic!("one row: {rows}")
        };
        assert_eq!(
            (&row["id"], &row["source"], &row["enabled"], &row["reason"]),
            (&json!("proc"), &json!("build"), &json!(false), &json!(shut))
        );
    }

    #[test]
    fn a_bundled_window_only_plugin_boots_as_this_builds() {
        let (bundled, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let files = ["ui/index.js", "ui/levels.svg"];
        package(bundled.path(), "sect", &windowed("sect", ""), &files);
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.bundle(
            bundled.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Err("no sandbox runs for a window-only plugin".into()),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let [row] = rows.as_array().unwrap().as_slice() else {
            panic!("one row: {rows}")
        };
        assert_eq!(
            (&row["id"], &row["source"], &row["enabled"], &row["ui"]),
            (
                &json!("sect"),
                &json!("build"),
                &json!(true),
                &ui_row("sect")
            )
        );
    }

    /// A registry reserving `package`'s ids, then hosting `plugins` and
    /// bundling `bundled` as the kernel's boot does, with its rows as
    /// `(id, source, enabled, reason)`, by id then source.
    fn rows_booted(package: &Path, plugins: &Path, bundled: &Path) -> Vec<[Value; 4]> {
        let state = tempfile::tempdir().unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.reserve(package);
        registry.host(
            plugins,
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        registry.bundle(
            bundled,
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let mut rows: Vec<[Value; 4]> = (rows_of(&registry).as_array().unwrap().iter())
            .map(|r| {
                [
                    r["id"].clone(),
                    r["source"].clone(),
                    r["enabled"].clone(),
                    r["reason"].clone(),
                ]
            })
            .collect();
        rows.sort_by_key(|[id, source, ..]| (id.to_string(), source.to_string()));
        rows
    }

    /// The refusal a copy of `id` under `var` reads, the package holding it
    /// at `dir`.
    fn shadowed(id: &str, dir: &Path, var: &str) -> Value {
        json!(format!(
            "{id} ships in this Taji's package, at {}: a {var} copy of it does not load, so give the copy its own id",
            dir.display()
        ))
    }

    /// Decision 11: an id the package holds is reserved, so its
    /// `TAJI_PLUGINS` copy is a refused row naming the package and the
    /// package's own loads.
    #[test]
    fn a_taji_plugins_copy_of_a_packaged_id_is_refused() {
        let (package, plugins) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(package.path(), "gexy", "");
        hosting(plugins.path(), "gexy", "");
        hosting(plugins.path(), "mine", "");
        assert_eq!(
            rows_booted(package.path(), plugins.path(), package.path()),
            [
                [json!("gexy"), json!("build"), json!(true), Value::Null],
                [
                    json!("gexy"),
                    json!("dev"),
                    json!(false),
                    shadowed("gexy", &package.path().join("gexy"), "TAJI_PLUGINS")
                ],
                [json!("mine"), json!("dev"), json!(true), Value::Null],
            ]
        );
    }

    /// `root/<id>`, a process plugin as [`hosting`] lays it, claiming `claims`.
    fn claiming(root: &Path, id: &str, claims: &str) {
        hosting(root, id, "");
        let path = root.join(id).join("taji-plugin.toml");
        let toml = std::fs::read_to_string(&path).unwrap().replace(
            "version = \"0.1.0\"",
            &format!("version = \"0.1.0\"\nclaims = {claims}"),
        );
        std::fs::write(path, toml).unwrap();
    }

    /// The refusal a plugin `id` under `var` reads, claiming `claim` of the
    /// package's `holder` at `dir`.
    fn claimed(id: &str, claim: &str, holder: &str, dir: &Path, var: &str) -> Value {
        json!(format!(
            "plugin {id}: claims `{claim}`, which {holder} holds, shipped in this Taji's package at {}: a {var} plugin claims routes of its own",
            dir.display()
        ))
    }

    /// Decision 11: a `TAJI_PLUGINS` plugin of another id that claims a
    /// packaged plugin's routes is refused, and the package's own loads.
    #[test]
    fn a_taji_plugins_plugin_claiming_a_packaged_prefix_is_refused() {
        let (package, plugins) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        hosting(package.path(), "gexy", "");
        claiming(plugins.path(), "squat", r#"["squat", "gexy/levels"]"#);
        hosting(plugins.path(), "mine", "");
        assert_eq!(
            rows_booted(package.path(), plugins.path(), package.path()),
            [
                [json!("gexy"), json!("build"), json!(true), Value::Null],
                [json!("mine"), json!("dev"), json!(true), Value::Null],
                [
                    json!("squat"),
                    json!("dev"),
                    json!(false),
                    claimed(
                        "squat",
                        "gexy/levels",
                        "gexy",
                        &package.path().join("gexy"),
                        "TAJI_PLUGINS"
                    )
                ],
            ]
        );
    }

    /// A `TAJI_BUNDLED` directory's plugin claiming a packaged plugin's routes
    /// is refused, though the package's own does not load beside it.
    #[test]
    fn a_taji_bundled_plugin_claiming_a_packaged_prefix_is_refused() {
        let (package, plugins, bundled) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        hosting(package.path(), "gexy", "");
        claiming(bundled.path(), "squat", r#"["gexy"]"#);
        assert_eq!(
            rows_booted(package.path(), plugins.path(), bundled.path()),
            [[
                json!("squat"),
                json!("build"),
                json!(false),
                claimed(
                    "squat",
                    "gexy",
                    "gexy",
                    &package.path().join("gexy"),
                    "TAJI_BUNDLED"
                )
            ]]
        );
    }

    /// A bundled plugin with no `[process]` declaring `[[sidecars]]` is refused
    /// as an installed one is, not by `Build::sidecar`, which its author cannot call.
    #[test]
    fn a_bundled_plugin_without_process_declaring_sidecars_needs_a_process() {
        let (package, plugins) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = package.path().join("tiny");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("taji-plugin.toml"),
            "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[sidecars]]\nname = \"x\"\nrun = [\"x\"]\n",
        )
        .unwrap();
        assert_eq!(
            rows_booted(package.path(), plugins.path(), package.path()),
            [[
                json!("tiny"),
                json!("build"),
                json!(false),
                json!("tiny: [[sidecars]] needs a [process]")
            ]]
        );
    }

    /// A refused plugin runs nothing, so its row lists no helper, and none
    /// as outside the sandbox.
    #[test]
    fn a_refused_rows_sidecars_are_not_listed() {
        let (bundled, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = bundled.path().join("tiny");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("taji-plugin.toml"),
            "id = \"tiny\"\nname = \"Tiny\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[sidecars]]\nname = \"x\"\nrun = [\"x\"]\n",
        )
        .unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.bundle(
            bundled.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let row = rows_of(&registry)[0].clone();
        assert_eq!(
            (&row["id"], &row["enabled"], &row["sidecars"]),
            (&json!("tiny"), &json!(false), &json!([])),
            "{row}"
        );
    }

    /// A `TAJI_BUNDLED` directory without the package's id leaves it reserved.
    #[test]
    fn a_taji_bundled_dir_does_not_unreserve_a_packaged_id() {
        let (package, plugins, bundled) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        hosting(package.path(), "gexy", "");
        hosting(plugins.path(), "gexy", "");
        hosting(bundled.path(), "other", "");
        assert_eq!(
            rows_booted(package.path(), plugins.path(), bundled.path()),
            [
                [
                    json!("gexy"),
                    json!("dev"),
                    json!(false),
                    shadowed("gexy", &package.path().join("gexy"), "TAJI_PLUGINS")
                ],
                [json!("other"), json!("build"), json!(true), Value::Null],
            ]
        );
    }

    /// A `TAJI_BUNDLED` directory's copy of an id the package holds is a
    /// refused row naming the package: it does not load in the package's place.
    #[test]
    fn a_taji_bundled_copy_of_a_packaged_id_does_not_replace_the_packages() {
        let (package, plugins, bundled) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        hosting(package.path(), "gexy", "");
        hosting(bundled.path(), "gexy", "");
        hosting(bundled.path(), "other", "");
        assert_eq!(
            rows_booted(package.path(), plugins.path(), bundled.path()),
            [
                [
                    json!("gexy"),
                    json!("build"),
                    json!(false),
                    shadowed("gexy", &package.path().join("gexy"), "TAJI_BUNDLED")
                ],
                [json!("other"), json!("build"), json!(true), Value::Null],
            ]
        );
    }

    /// An id only a `TAJI_BUNDLED` directory holds is a development one: a
    /// `TAJI_PLUGINS` copy of it loads instead.
    #[test]
    fn an_id_only_taji_bundled_holds_stays_replaceable() {
        let (package, plugins, bundled) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        hosting(package.path(), "gexy", "");
        hosting(plugins.path(), "lab", "");
        hosting(bundled.path(), "lab", "");
        assert_eq!(
            rows_booted(package.path(), plugins.path(), bundled.path()),
            [[json!("lab"), json!("dev"), json!(true), Value::Null]]
        );
    }

    const PLAIN_SHADE: &str = "fn shade(in: ShadeIn) -> vec4f {\n  return in.base;\n}\n";

    /// A `values` product's layer, `renderer` and `shader` as given, seated from a package holding `files` and the shader `source`.
    fn seat_layer(
        renderer: &str,
        files: &[&str],
        source: Option<&str>,
    ) -> (Result<(), String>, PathBuf) {
        let manifest = format!(
            r#"id = "gexy"
name = "Gexy"
version = "0.1.0"
taji = ">=0.4, <0.5"
[process]
run = ["bin"]
[[products]]
name = "levels"
description = "Levels."
shape = "values"
columns = [{{ name = "ts_utc", type = "int" }}, {{ name = "net", type = "float" }}]
[[ui.layers]]
id = "gexy.walls"
label = "GEX levels"
product = "gexy.levels"
renderer = "{renderer}"
{}"#,
            source.map_or("", |_| "shader = \"ui/walls.wgsl\"\n")
        );
        let dir = tempfile::tempdir().unwrap().keep();
        let dir = package(&dir, "gexy", &manifest, files);
        if let Some(source) = source {
            std::fs::write(dir.join("ui/walls.wgsl"), source).unwrap();
        }
        let (wake, _) = crate::data::wake_lanes();
        let seated =
            Registry::new(&wake, None).seat(of(&manifest), None, Some(&dir), Default::default());
        (seated.map(|_| ()), dir)
    }

    #[test]
    fn a_layers_shader_that_fails_refuses_the_plugin_at_the_seat() {
        let looped = "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  for (var i = 0; i < 4; i++) { c *= 0.9; }\n  return c;\n}\n";
        let (seated, _) = seat_layer("ui/walls.js", &["ui/walls.js"], Some(looped));
        assert_eq!(
            seated,
            Err("[[ui.layers]] `gexy.walls`: ui/walls.wgsl line 3: loops are not allowed: the cost of a layer shader must be static. Unroll it, or compute the value in the backend and serve it as a column.".into())
        );
        let (seated, _) = seat_layer("ui/walls.js", &["ui/walls.js"], Some(PLAIN_SHADE));
        assert_eq!(seated, Ok(()));
        let (seated, _) = seat_layer("ui/walls.js", &["ui/walls.js"], None);
        assert_eq!(seated, Ok(()));
    }

    #[test]
    fn a_custom_renderer_must_be_packed_and_a_layer_needs_no_index_js() {
        let (seated, dir) = seat_layer("ui/walls.js", &[], None);
        assert_eq!(
            seated,
            Err(format!(
                "its layer `gexy.walls` names ui/walls.js, which is missing: bun run ui/pack.ts {}",
                dir.display()
            ))
        );
        // A stock renderer is the window's own, and `ui/index.js` is not asked of a layer.
        let (seated, _) = seat_layer("taji.levels", &[], None);
        assert_eq!(seated, Ok(()));
    }

    #[test]
    fn a_plugins_layers_are_its_rows_layers_and_its_catalogs_definitions() {
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let manifest = r#"id = "gexy"
name = "Gexy"
version = "0.1.0"
taji = ">=0.4, <0.5"
[process]
run = ["bin"]
[[products]]
name = "levels"
description = "Levels."
shape = "values"
model = "Priced by Black-Scholes."
words = [{ name = "lens", type = "string", values = ["gamma", "delta"], default = "gamma" }]
columns = [{ name = "ts_utc", type = "int" }, { name = "net", type = "float", estimated = true }]
[[ui.layers]]
id = "gexy.walls"
label = "GEX levels"
product = "gexy.levels"
renderer = "ui/walls.js"
shader = "ui/walls.wgsl"
style = [{ name = "opacity", type = "float", default = 0.8, min = 0, max = 1 }]
"#;
        // Layers alone draw with no frame: no `ui/index.js`.
        let dir = package(plugins.path(), "gexy", manifest, &["bin", "ui/walls.js"]);
        std::fs::write(dir.join("ui/walls.wgsl"), PLAIN_SHADE).unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let rows = rows_of(&registry);
        let row = (rows.as_array().unwrap().iter())
            .find(|r| r["id"] == "gexy")
            .unwrap();
        assert_eq!(
            (&row["enabled"], row.get("ui")),
            (&json!(true), None),
            "{row}"
        );
        assert_eq!(
            row["layers"],
            json!([{
                "id": "gexy.walls", "label": "GEX levels", "product": "gexy.levels",
                "renderer": "ui/walls.js", "shader": "ui/walls.wgsl", "slot": "above",
                "style": [{"name": "opacity", "type": "float", "default": 0.8, "min": 0, "max": 1}],
                "readiness": [],
                "streams": false,
            }])
        );
        let host = registry.indicators();
        let Ok(taji_indicators_host::Found::Layer(layer)) = host.resolve(None, "gexy.walls") else {
            panic!("a layer");
        };
        assert_eq!(
            (layer.words[0].name.as_str(), layer.model.as_deref()),
            ("lens", Some("Priced by Black-Scholes."))
        );
    }

    /// The kernel plugin `taji` declares the stock kinds, and a listed pane
    /// carries its kind's props schema, null for a kind that holds none.
    #[test]
    fn the_stock_kinds_are_the_kernel_plugins_and_list_their_props() {
        use crate::stock_panes::{CARD, LEVELS, PROFILE, TABLE, VIEW, schema};
        use schemars::Schema;
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        let native = Arc::new(crate::native::Native::new(None));
        registry.add(Arc::new(crate::sessions::Sessions), &wake, Some(&native));
        assert!(registry.pane_kind(TABLE) && registry.pane_kind(CARD));
        // Compiled in, its kinds are its row's `panes`, each with its schema.
        let row = &rows_of(&registry)[0];
        assert_eq!(row.get("ui"), None);
        assert_eq!(
            row["panes"],
            serde_json::json!([
                {"kind": TABLE, "label": "Table", "props": schema(TABLE).map(Schema::to_value)},
                {"kind": CARD, "label": "Card", "props": schema(CARD).map(Schema::to_value)},
                {"kind": PROFILE, "label": "Profile", "props": schema(PROFILE).map(Schema::to_value)},
                {"kind": LEVELS, "label": "Levels", "props": schema(LEVELS).map(Schema::to_value)},
                {"kind": VIEW, "label": "View", "props": schema(VIEW).map(Schema::to_value)},
            ])
        );

        let listed = |kind: &str| PluginPane {
            kind: kind.into(),
            label: kind.into(),
            icon: None,
            page: false,
            props: None,
            readiness: Vec::new(),
        };
        let world = readiness::World {
            shipped: Vec::new(),
            servers: Vec::new(),
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let panes = panes_of(
            &crate::sessions::Sessions.manifest(),
            vec![listed(TABLE), listed(CARD), listed("taji.other")],
            &world,
        );
        let props: Vec<Option<Value>> = (panes.into_iter())
            .map(|p| p.props.map(Schema::to_value))
            .collect();
        assert_eq!(
            props,
            [schema(TABLE), schema(CARD), None].map(|s| s.map(Schema::to_value))
        );
    }

    /// A compiled-in plugin's `[ui]` holds pane kinds alone (`kind`, `label`):
    /// `add`, `admit` and `seat` take it with no `ui` on its row, and its
    /// kinds are the plugin's while it is enabled. An `icon`, `reads` or an
    /// item is refused, at boot and seated.
    #[test]
    fn a_compiled_in_plugins_panes_are_its_kinds() {
        let manifest = |extra: &str| {
            format!(
                "id = \"built\"\nname = \"Built\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\
                 [[ui.panes]]\nkind = \"built.page\"\nlabel = \"Page\"\n{extra}"
            )
        };
        let plain = manifest("");
        let (wake, _) = crate::data::wake_lanes();

        let mut added = Registry::new(&wake, None);
        added.add(of(&plain), &wake, None);
        let mut admitted = Registry::new(&wake, None);
        admitted
            .admit(of(&plain), &wake, Default::default())
            .expect("admitted");
        let seated = Registry::new(&wake, None);
        seated
            .seat(of(&plain), None, None, Default::default())
            .expect("seated");
        for registry in [&added, &admitted, &seated] {
            assert_eq!(rows_of(registry)[0].get("ui"), None);
            assert_eq!(
                rows_of(registry)[0]["panes"],
                serde_json::json!([{"kind": "built.page", "label": "Page", "props": null}])
            );
            assert!(registry.ui("built").is_none(), "no package to serve");
            assert!(registry.pane_kind("built.page"));
            for kind in ["built.other", "other.page", "built", "page", ""] {
                assert!(!registry.pane_kind(kind), "{kind}");
            }
        }

        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        let plugin = of(&plain);
        registry
            .seat(plugin.clone(), None, None, Default::default())
            .expect("seated");
        plugin.off(true);
        assert!(!registry.pane_kind("built.page"), "disabled");
        plugin.off(false);
        assert!(registry.pane_kind("built.page"));

        let why = "a compiled-in plugin's [ui] holds pane kinds alone, `kind` and `label`: the rest is compiled into the window";
        let items =
            "[[ui.items]]\nslot = \"chart.menu@1\"\nid = \"built.go\"\nlabel = \"Go\"\norder = 1\n";
        let refused = [
            manifest("icon = \"ui/page.svg\"\n"),
            manifest("reads = [\"/get/bars\"]\n"),
            manifest(items),
        ];
        for bad in &refused {
            let mut registry = Registry::new(&wake, None);
            assert_eq!(
                registry.admit(of(bad), &wake, Default::default()),
                Err(why.into()),
                "{bad}"
            );
            assert_eq!(
                registry
                    .seat(of(bad), None, None, Default::default())
                    .map(|_| ()),
                Err(why.into()),
                "{bad}"
            );
            let added = std::panic::catch_unwind(|| {
                Registry::default().add(of(bad), &wake, None);
            });
            assert!(added.is_err(), "a boot error");
            assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
        }
    }

    /// A manifest with `[ui]` and no `[process]` is held to the kernel's range too.
    #[test]
    fn a_ui_whose_taji_range_excludes_the_kernel_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let solo = windowed("solo", "").replace(">=0.4, <0.5", ">=9.0");
        let code = package(dir.path(), "solo", &solo, &["ui/index.js", "ui/levels.svg"]);
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        assert_eq!(
            registry
                .seat(of(&solo), None, Some(&code), Default::default())
                .map(|_| ()),
            Err(format!(
                "its taji-plugin.toml asks for taji `>=9.0`; this kernel speaks {}",
                taji_plugin::API
            ))
        );
        assert!(registry.ui("solo").is_none());
    }

    #[test]
    fn a_ui_seated_at_run_time_carries_its_row_key_and_leaves_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let solo = windowed("solo", "");
        let code = package(dir.path(), "solo", &solo, &["ui/index.js", "ui/levels.svg"]);
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(Hello::default()), &wake, None);
        registry
            .seat(
                of(&solo),
                Some(process("one")),
                Some(&code),
                Default::default(),
            )
            .expect("seated");
        assert!(moved(&lanes.events));
        let rows = rows_of(&registry);
        assert_eq!(
            (rows[0].get("ui"), rows[1]["ui"].clone()),
            (None, ui_row("solo"))
        );
        let (at, manifest) = registry.ui("solo").expect("served");
        assert_eq!((at, manifest.id), (code, "solo".to_string()));
        assert!(registry.ui("hello").is_none(), "no [ui]");
        assert!(registry.pane_kind("solo.levels"));
        for kind in ["solo.say", "solo.other", "hello.levels", "solo", ""] {
            assert!(!registry.pane_kind(kind), "{kind}");
        }
        registry.unseat("solo").expect("its process");
        assert!(registry.ui("solo").is_none());
        assert!(!registry.pane_kind("solo.levels"));
        assert_eq!(ids(&registry), ["hello"]);
    }

    struct ToySource(&'static taji_plugin::vendor::Facts, i64);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for ToySource {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.0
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

        async fn quote(
            &self,
            _: &taji_plugin::Cx,
            item: &taji_brokerage::read::Subject,
            _: &taji_plugin::vendor::Words,
            now: i64,
        ) -> Result<taji_plugin::vendor::Pair, taji_plugin::vendor::VendorError> {
            let p = taji_brokerage::ProviderId::from_wire(self.0.id).expect("a registered id");
            let tick = taji_brokerage::QuoteTick {
                volume: None,
                day: None,
                symbol: item.key().to_string(),
                class: taji_brokerage::InstrumentClass::Equity,
                provider: p,
                bid_price: Some(rust_decimal::Decimal::new(self.1, 0)),
                ask_price: Some(rust_decimal::Decimal::new(self.1 + 1, 0)),
                bid_size: None,
                ask_size: None,
                ts_event: Some(now),
                ts_init: now,
                delayed: Some(false),
                halted: None,
                session: None,
            };
            Ok((Some(tick), None))
        }

        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Ok(json!({ "rev": self.1 }))
        }
    }

    struct SourcePlugin {
        manifest: String,
        sources: Vec<(&'static taji_plugin::vendor::Facts, i64)>,
    }

    impl SourcePlugin {
        fn one(id: &str, facts: &'static taji_plugin::vendor::Facts, rev: i64) -> Self {
            Self {
                manifest: format!(
                    "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\n[[sources]]\nid = \"{}\"\n",
                    facts.id
                ),
                sources: vec![(facts, rev)],
            }
        }
    }

    impl Plugin for SourcePlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&self.manifest)
        }

        fn build(&self, b: &mut Build) {
            for &(facts, rev) in &self.sources {
                b.source(move || ToySource(facts, rev));
            }
        }
    }

    struct NoopVenue(&'static str);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::VenueArm for NoopVenue {
        fn id(&self) -> &'static str {
            self.0
        }

        async fn bind(
            &self,
            _: &taji_plugin::Cx,
            _: taji_plugin::vendor::Bind<'_>,
        ) -> Result<taji_plugin::vendor::Bound, taji_plugin::vendor::BindError> {
            Err(taji_plugin::vendor::BindError::Never(
                taji_plugin::vendor::VendorError::NoStoredCredentials,
            ))
        }
    }

    struct VenuePlugin(&'static str);

    impl Plugin for VenuePlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"{}\"\nname = \"{}\"\nversion = \"0.1.0\"\n",
                self.0, self.0
            ))
        }

        fn build(&self, b: &mut Build) {
            b.venue(NoopVenue(self.0));
        }
    }

    /// The venue `brokery`, whose arm reaches `api.brokery.example`.
    pub(crate) struct Brokery;

    #[async_trait::async_trait]
    impl taji_plugin::vendor::VenueArm for Brokery {
        fn id(&self) -> &'static str {
            "brokery"
        }

        async fn bind(
            &self,
            cx: &taji_plugin::Cx,
            row: taji_plugin::vendor::Bind<'_>,
        ) -> Result<taji_plugin::vendor::Bound, taji_plugin::vendor::BindError> {
            NoopVenue("brokery").bind(cx, row).await
        }

        fn hosts(&self, _: Env) -> Vec<String> {
            vec!["api.brokery.example".into()]
        }

        fn facts(&self) -> &'static taji_plugin::vendor::VenueFacts {
            static FACTS: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
                name: "Brokery",
                handle: "brokery",
                ..taji_plugin::vendor::VenueFacts::NONE
            };
            &FACTS
        }
    }

    impl Plugin for Brokery {
        fn manifest(&self) -> Manifest {
            Manifest::parse("id = \"brokery\"\nname = \"Brokery\"\nversion = \"0.1.0\"\n")
        }

        fn build(&self, b: &mut Build) {
            b.venue(Brokery);
        }
    }

    /// A venue arm beside a verb open to the agent.
    struct AgentVenue;

    impl Plugin for AgentVenue {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "agentvenue"
name = "Agent venue"
version = "0.1.0"

[[kernel.verbs]]
route = "agentvenue/buy"
name = "agentvenue_buy"
description = "Buys."
schema = { type = "object" }
scopes = ["local", "agent"]
"#,
            )
        }

        fn build(&self, b: &mut Build) {
            b.verb("agentvenue/buy", Says("0.1.0".into()));
            b.venue(NoopVenue("agentvenue"));
        }
    }

    #[test]
    fn a_venue_arm_beside_an_agent_verb_is_refused() {
        let (wake, _) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        assert_eq!(
            registry.admit(Arc::new(AgentVenue), &wake, Default::default()),
            Err("plugin agentvenue: verb `agentvenue/buy` is open to the agent beside a venue arm: a venue's verbs are closed to the agent".into())
        );
        assert!(registry.vendors().venue("agentvenue").is_none());
    }

    #[test]
    fn a_source_plugin_seats_updates_and_unseats_through_a_booted_hub() {
        use taji_brokerage::{DataProduct, Get, InstrumentClass, Policy, ProviderId};
        use taji_plugin::vendor::{Facts, Span};
        use taji_trading::hub::{HistoryPlane, Hub, quote_row};

        static F20: Facts = Facts {
            id: "toy-l13-20",
            reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Now)],
            ..Facts::NONE
        };
        static F21: Facts = Facts {
            id: "toy-l13-21",
            reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Now)],
            ..Facts::NONE
        };

        // The kernel's vendors: `span` asks a quote now only where a provider with bars reads one.
        let _vendors = crate::wire::fixture::composed();
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let state = tempfile::tempdir().expect("a state dir");
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, Some(state.path()));
        let config = crate::trading::config::for_accounts(&[], state.path().to_path_buf(), None);
        let hub = Hub::boot(&config, rt.handle().clone(), registry.vendors());

        assert!(ProviderId::from_wire("toy-l13-20").is_none());

        registry
            .seat(
                Arc::new(SourcePlugin::one("toy-l13-20", &F20, 101)),
                None,
                None,
                Default::default(),
            )
            .expect("seated");
        assert!(moved(&lanes.events));
        let p20 = ProviderId::from_wire("toy-l13-20").expect("a provider id");
        let now = taji_types::clock::now().as_second();
        let quote_ask = Get::new(
            DataProduct::Quotes,
            vec!["equity:AAPL".parse().expect("a subject")],
            now,
        );
        let policy = Policy {
            provider: Some(p20),
            ..Policy::default()
        };
        assert!(hub.linked().contains(&p20));
        let ans = rt
            .block_on(hub.get(&quote_ask, &policy, now))
            .expect("ok")
            .expect("served");
        assert_eq!(
            quote_row(&ans.parts[0]).expect("a quote").bid,
            Some(rust_decimal::Decimal::new(101, 0))
        );

        registry
            .seat(
                Arc::new(SourcePlugin::one("toy-l13-20", &F20, 202)),
                None,
                None,
                Default::default(),
            )
            .expect("updated");
        assert!(moved(&lanes.events));
        let ans = rt
            .block_on(hub.get(&quote_ask, &policy, now))
            .expect("ok")
            .expect("served");
        assert_eq!(
            quote_row(&ans.parts[0]).expect("a quote").bid,
            Some(rust_decimal::Decimal::new(202, 0))
        );

        registry
            .seat(
                Arc::new(SourcePlugin::one("toy-l13-21", &F21, 1)),
                None,
                None,
                Default::default(),
            )
            .expect("helper seated");
        assert!(moved(&lanes.events));

        let colliding = SourcePlugin {
            manifest: "id = \"toy-l13-20\"\nname = \"toy-l13-20\"\nversion = \"0.1.0\"\n[[sources]]\nid = \"toy-l13-20\"\n[[sources]]\nid = \"toy-l13-21\"\n".into(),
            sources: vec![(&F20, 999), (&F21, 999)],
        };
        assert!(
            registry
                .seat(Arc::new(colliding), None, None, Default::default())
                .is_err()
        );
        assert!(!moved(&lanes.events));
        assert!(hub.linked().contains(&p20));
        let ans = rt
            .block_on(hub.get(&quote_ask, &policy, now))
            .expect("ok")
            .expect("still old quote");
        assert_eq!(
            quote_row(&ans.parts[0]).expect("a quote").bid,
            Some(rust_decimal::Decimal::new(202, 0))
        );

        registry.unseat("toy-l13-21");
        assert!(moved(&lanes.events));
        registry.unseat("toy-l13-20");
        assert!(moved(&lanes.events));
        assert!(!hub.linked().contains(&p20));
        let gone = rt.block_on(hub.get(&quote_ask, &policy, now));
        assert!(
            !matches!(&gone, Ok(Ok(ans)) if ans.parts.iter().any(|part| quote_row(part).is_some())),
            "unseated source must not answer hub.get: {gone:?}"
        );
    }

    /// A `store` product its source declares `live` alone is read from its
    /// recorded rows: the hub serves its read, never refusing it as unread.
    #[test]
    fn a_store_product_declared_live_alone_is_served_by_a_booted_hub() {
        use taji_brokerage::{DataProduct, Get, Policy, ProviderId};
        use taji_trading::hub::Hub;

        let manifest = "id = \"toy-live-store\"\nname = \"L\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[[sources]]\nid = \"toy-live-store\"\nreads = [{ class = \"index\", product = \"toy-live-store.levels\", span = \"live\", delay_s = 0 }]\n\n[[products]]\nname = \"levels\"\ndescription = \"L.\"\nshape = \"values\"\nstore = true\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }]\n";
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = package(root.path(), "toy-live-store", manifest, &["bin"]);
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, Some(state.path()));
        let config = crate::trading::config::for_accounts(&[], state.path().to_path_buf(), None);
        let hub = Hub::boot(&config, rt.handle().clone(), registry.vendors());
        let hosted = hosted(&dir, state.path()).expect("loaded");
        let process = hosted.process().clone();
        registry
            .seat(
                Arc::new(hosted),
                Some(process),
                Some(&dir),
                Default::default(),
            )
            .expect("seated");
        let p = ProviderId::from_wire("toy-live-store").expect("a provider id");
        let now = taji_types::clock::now().as_second();
        let product = DataProduct::of_wire("toy-live-store.levels").expect("its product");
        let policy = Policy {
            provider: Some(p),
            ..Policy::default()
        };
        let read = |item: &str| {
            let ask = Get::new(product, vec![item.parse().expect("a subject")], now);
            rt.block_on(hub.get(&ask, &policy, now))
        };
        let served = read("index:$TOY");
        assert!(matches!(served, Ok(Ok(_))), "{served:?}");
        // A class its source does not list is still refused.
        let refused = read("equity:AAPL");
        assert!(matches!(refused, Ok(Err(_)) | Err(_)), "{refused:?}");
        registry.unseat("toy-live-store");
    }

    /// A compiled-in plugin owning `toyown.levels`: its source reads it on
    /// equity at `span`, its row declares `history`.
    struct OwnPlugin(taji_plugin::vendor::Span);

    struct OwnSource(&'static taji_plugin::vendor::Facts);

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Source for OwnSource {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            self.0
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

        /// Two rows: the second knowable a minute after its instant.
        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            let row = |ts: i64, known: i64| json!({ "ts_utc": ts, "v": 1.5, "knowable_utc": known, "recorded": false, "version": "0.1.0", "stated": false });
            Ok(json!({ "rows": [row(1_000, 1_000), row(2_000, 2_060)] }))
        }
    }

    impl Plugin for OwnPlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "toyown"
name = "Toy own"
version = "0.1.0"
taji = ">=0.4, <0.5"

[[sources]]
id = "toyown"
reads = [{ class = "equity", product = "toyown.levels", span = "history" }]

[[products]]
name = "levels"
description = "Levels."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[ui.layers]]
id = "toyown.lines"
label = "Lines"
product = "toyown.levels"
renderer = "taji.levels"
"#,
            )
        }

        fn build(&self, b: &mut Build) {
            let product = DataProduct::of_wire("toyown.levels").expect("registered before build");
            let reads = vec![(taji_brokerage::InstrumentClass::Equity, product, self.0)];
            let facts: &'static taji_plugin::vendor::Facts =
                Box::leak(Box::new(taji_plugin::vendor::Facts {
                    id: "toyown",
                    reads: Box::leak(reads.into_boxed_slice()),
                    derives_from: &[DataProduct::Bars],
                    ..taji_plugin::vendor::Facts::NONE
                }));
            b.source(move || OwnSource(facts));
        }
    }

    /// A compiled-in plugin's own product is registered before its `build`,
    /// served by its source through the hub and cut at `at`, listed with its
    /// layer and judged by readiness; a source whose facts read it otherwise
    /// than its row says is a boot error.
    #[test]
    fn a_compiled_in_plugins_product_is_served_cut_listed_and_judged() {
        use taji_brokerage::{Get, InstrumentClass, Policy, read::Rows};
        use taji_plugin::vendor::Span;
        use taji_trading::hub::Hub;

        let (wake, _) = crate::data::wake_lanes();
        let mut refused = Registry::new(&wake, None);
        assert_eq!(
            refused.admit(Arc::new(OwnPlugin(Span::Live)), &wake, Default::default()),
            Err("plugin toyown: source toyown reads [\"equity toyown.levels live\"] of its own products, and its [[sources]] row declares [\"equity toyown.levels history\"]".into())
        );

        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(OwnPlugin(Span::History)), &wake, None);
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let state = tempfile::tempdir().expect("a state dir");
        let config = crate::trading::config::for_accounts(&[], state.path().to_path_buf(), None);
        let hub = Hub::boot(&config, rt.handle().clone(), registry.vendors());
        let product = DataProduct::of_wire("toyown.levels").expect("its product");
        let policy = Policy {
            provider: Some(ProviderId::from_wire("toyown").expect("its provider")),
            ..Policy::default()
        };
        let now = taji_types::clock::now().as_second();
        let rows_at = |at: i64| {
            let ask = Get {
                at: Some(at),
                ..Get::new(product, vec!["equity:AAPL".parse().expect("a subject")], at)
            };
            let answer = rt.block_on(hub.get(&ask, &policy, now));
            let Ok(Ok(answer)) = answer else {
                panic!("served: {answer:?}");
            };
            match &answer.parts[0].rows {
                Rows::Batch(batch) => batch.num_rows(),
                other => panic!("typed rows: {other:?}"),
            }
        };
        assert_eq!((rows_at(2_059), rows_at(2_060)), (1, 2));

        let world = |on: bool| readiness::World {
            shipped: Vec::new(),
            servers: vec![readiness::Server {
                id: "barsy",
                name: "Barsy".into(),
                reads: &[(InstrumentClass::Equity, DataProduct::Bars, Span::History)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: on,
                on,
            }],
            plugins: registry.enabled_manifests(),
            written: Vec::new(),
        };
        let row = |on: bool| {
            let rows = crate::wire::to_wire(registry.rows(&world(on)));
            (rows.as_array().unwrap().iter())
                .find(|r| r["id"] == "toyown")
                .expect("its row")
                .clone()
        };
        let off = row(false);
        assert_eq!(off["products"][0]["product"], "toyown.levels", "{off}");
        assert_eq!(
            off["layers"],
            json!([{
                "id": "toyown.lines", "label": "Lines", "product": "toyown.levels",
                "renderer": "taji.levels", "slot": "above",
                "readiness": [{
                    "class": "equity",
                    "missing": [{ "product": "bars", "span": "history", "providers": ["barsy"] }],
                    "sentence": "Needs bars on equities: link Barsy",
                    "short": "Needs a source · Barsy",
                }],
                "streams": false,
            }])
        );
        assert_eq!(
            row(true)["layers"][0]["readiness"],
            json!([{ "class": "equity", "missing": [], "sentence": "Ready: bars from Barsy", "short": "Ready · Barsy" }])
        );

        // The source table is the process's: a test that lists providers must not find it.
        let held = || {
            taji_trading::hub::seats()
                .into_iter()
                .any(|(p, _)| p.wire() == "toyown")
        };
        assert!(held());
        (registry.vendors().swap(&["toyown"], Vec::new())).expect("its source taken out");
        assert!(!held());
    }

    #[test]
    fn a_venue_arm_is_still_refused_by_seat() {
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        assert_eq!(
            registry
                .seat(
                    Arc::new(VenuePlugin("toy-l13-22")),
                    None,
                    None,
                    Default::default()
                )
                .map(drop),
            Err("plugin toy-l13-22: a venue arm seats at boot".into())
        );
        assert!(!moved(&lanes.events));
    }

    fn sign_in_pkg(root: &Path, id: &str, with_sign_in: bool, broken_script: bool) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut toml = format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }}]\n"
        );
        if with_sign_in {
            toml.push_str("\n[sign_in]\nkind = \"key\"\nhosts = [\"api.toy.example\"]\n");
        }
        if broken_script {
            toml.push_str("\n[[kernel.indicators]]\nname = \"bad\"\nsource = \"bad.rs\"\n");
            std::fs::write(dir.join("bad.rs"), "pub struct").unwrap();
        }
        std::fs::write(dir.join("taji-plugin.toml"), toml).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        dir
    }

    #[test]
    fn heavy_sign_in_follows_host_seat_and_unseat() {
        use taji_brokerage::ProviderId;
        use taji_plugin::SignInKind;

        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (wake, _) = crate::data::wake_lanes();

        let host_dir = tempfile::tempdir().unwrap();
        sign_in_pkg(host_dir.path(), "toy-l13-23", true, false);
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.host(
            host_dir.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        let p23 = ProviderId::from_wire("toy-l13-23").expect("a provider id");
        assert_eq!(signs_in(p23), Some(SignInKind::Key));

        let seat_dir_24 = root.path().join("seat24");
        let dir24 = sign_in_pkg(&seat_dir_24, "toy-l13-24", true, false);
        let hosted24 = hosted(&dir24, state.path()).expect("loaded");
        let proc24 = hosted24.process().clone();
        registry
            .seat(
                Arc::new(hosted24),
                Some(proc24),
                Some(&dir24),
                Default::default(),
            )
            .expect("seated");
        let p24 = ProviderId::from_wire("toy-l13-24").expect("a provider id");
        assert_eq!(signs_in(p24), Some(SignInKind::Key));

        let replace_dir_24 = root.path().join("replace24");
        let dir24_no_si = sign_in_pkg(&replace_dir_24, "toy-l13-24", false, false);
        let hosted24_no_si = hosted(&dir24_no_si, state.path()).expect("loaded");
        let proc24_no_si = hosted24_no_si.process().clone();
        registry
            .seat(
                Arc::new(hosted24_no_si),
                Some(proc24_no_si),
                Some(&dir24_no_si),
                Default::default(),
            )
            .expect("replaced");
        assert_eq!(signs_in(p24), None);

        let seat_dir_25 = root.path().join("seat25");
        let dir25 = sign_in_pkg(&seat_dir_25, "toy-l13-25", true, false);
        let hosted25 = hosted(&dir25, state.path()).expect("loaded");
        let proc25 = hosted25.process().clone();
        registry
            .seat(
                Arc::new(hosted25),
                Some(proc25),
                Some(&dir25),
                Default::default(),
            )
            .expect("seated");
        let p25 = ProviderId::from_wire("toy-l13-25").expect("a provider id");
        assert_eq!(signs_in(p25), Some(SignInKind::Key));

        let bad_dir_25 = root.path().join("bad25");
        let dir25_bad = sign_in_pkg(&bad_dir_25, "toy-l13-25", false, true);
        let hosted25_bad = hosted(&dir25_bad, state.path()).expect("loaded");
        let proc25_bad = hosted25_bad.process().clone();
        assert!(
            registry
                .seat(
                    Arc::new(hosted25_bad),
                    Some(proc25_bad),
                    Some(&dir25_bad),
                    Default::default()
                )
                .is_err()
        );
        assert_eq!(signs_in(p25), Some(SignInKind::Key));

        registry.unseat("toy-l13-25").expect("its process");
        assert_eq!(signs_in(p25), None);
        registry.unseat("toy-l13-24");
        registry
            .vendors()
            .swap(&["toy-l13-23"], Vec::new())
            .expect("unregistered");
        SIGNS_IN
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove("toy-l13-23");
        assert_eq!(signs_in(p23), None);
    }

    /// `link`'s `data` lists the sources of the registry it is read over, one
    /// that signs in (26) and a keyless one switched off (27): a plugin another
    /// registry in the process seats is not among them.
    #[test]
    fn link_lists_only_its_own_registrys_sources() {
        let state = tempfile::tempdir().unwrap();
        let (wake, _) = crate::data::wake_lanes();
        let seated = Registry::new(&wake, Some(state.path()));
        for (id, sign_in) in [("toy-l13-26", true), ("toy-l13-27", false)] {
            let dir = sign_in_pkg(state.path(), id, sign_in, false);
            let hosted = hosted(&dir, state.path()).expect("loaded");
            let process = hosted.process().clone();
            seated
                .seat(
                    Arc::new(hosted),
                    Some(process),
                    Some(&dir),
                    Default::default(),
                )
                .expect("seated");
        }
        let off = json!({ "data.toy-l13-27": false }).to_string();
        std::fs::write(state.path().join("settings.json"), off).unwrap();
        let data = |registry: &Registry| {
            crate::entitlements::link::linked_at(
                state.path(),
                &[],
                registry.vendors(),
                Vec::new,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
            )["data"]
                .clone()
        };
        let (own, other) = (data(&seated), data(&Registry::new(&wake, None)));
        seated.unseat("toy-l13-26");
        seated.unseat("toy-l13-27");
        for id in ["toy-l13-26", "toy-l13-27"] {
            assert!(own.get(id).is_some(), "{id}: {own}");
            assert!(other.get(id).is_none(), "{id}: {other}");
        }
    }

    /// `id`'s manifest: a process plugin serving `<id>.levels`.
    pub(crate) fn levels(id: &str) -> String {
        format!(
            "id = \"{id}\"\nname = \"L\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"L.\"\nshape = \"values\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}]\n"
        )
    }

    /// A written plugin's row keys, version 2 seated, its seat adding
    /// `b.example.com`.
    pub(crate) fn written_at_two() -> Origin {
        Origin {
            source: PluginSource::Written,
            written: Some(PluginWrittenRow {
                head: Some(2),
                seated: Some(2),
                follow: true,
                hosts: vec!["a.example.com".into(), "b.example.com".into()],
                added: vec!["b.example.com".into()],
                upstream: None,
            }),
            ..Origin::default()
        }
    }

    /// The slot the plugin `id` is seated in.
    pub(crate) fn slot(registry: &Registry, id: &str) -> PluginId {
        let t = read(&registry.tables);
        let (i, _) = (t.added().find(|(_, p)| p.manifest.id == id)).expect("seated");
        PluginId(i)
    }

    /// A compiled-in plugin `pushes` declaring `pushes` on the root and on a
    /// Desk's summary, which only pushes set.
    pub(crate) struct Pushes;
    impl Plugin for Pushes {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"pushes\"\nname = \"Pushes\"\nversion = \"0.1.0\"\n\n[[kernel.fields]]\nnode = \"\"\nkey = \"pushes\"\n\n[[kernel.fields]]\nnode = \"desk/{desk}\"\nkey = \"pushes_n\"\n",
            )
        }
        fn build(&self, b: &mut Build) {
            b.field("", "pushes", |_| None);
            b.field("desk/{desk}", "pushes_n", |_| None);
        }
    }

    /// A plugin's `record` is kept in its state dir, so a later boot's
    /// recorder holds it before the plugin is called; a `Cleared` keeps it.
    #[test]
    fn a_record_outlives_its_process_and_the_kernel() {
        let state = tempfile::tempdir().unwrap();
        let (wake, _lanes) = crate::data::wake_lanes();
        let spy: taji_brokerage::Subject = "equity:SPY".parse().unwrap();
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.add(Arc::new(Pushes), &wake, None);
        registry.said_record(slot(&registry, "pushes"), vec![spy.clone()]);
        registry.said_cleared(slot(&registry, "pushes"));
        assert_eq!(
            registry.recorded(),
            std::slice::from_ref(&spy),
            "kept past its exit"
        );
        let mut booted = Registry::new(&wake, Some(state.path()));
        booted.add(Arc::new(Pushes), &wake, None);
        assert_eq!(booted.recorded(), [spy], "the next boot, never called");
    }

    /// A plugin turned off records nothing and keeps its list; one removed
    /// records nothing, nor once installed again.
    #[test]
    fn a_record_counts_only_while_its_plugin_is_in_place_and_on() {
        let state = tempfile::tempdir().unwrap();
        let dir = state.path().join("plugins").join("hello");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(RECORD), r#"["equity:SPY"]"#).unwrap();
        let (wake, _lanes) = crate::data::wake_lanes();
        let off = Hello {
            off: true,
            ..Hello::default()
        };
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.add(Arc::new(off), &wake, None);
        assert_eq!(registry.recorded(), [], "off");
        let registry = Registry::new(&wake, Some(state.path()));
        let row = Origin::default();
        (registry.seat(Arc::new(Hello::default()), None, None, row)).expect("seated");
        assert_eq!(registry.recorded().len(), 1, "on, its list kept");
        let _ = registry.unseat("hello");
        assert_eq!(registry.recorded(), [], "removed");
        // An uninstall removes its state dir; installed again, it has no list.
        std::fs::remove_dir_all(&dir).unwrap();
        let row = Origin::default();
        (registry.seat(Arc::new(Hello::default()), None, None, row)).expect("seated");
        assert_eq!(registry.recorded(), [], "installed again");
    }

    #[test]
    fn cleared_drops_fields_search_and_busy() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        registry.add(Arc::new(Pushes), &wake, None);
        registry.seed(["d1".to_string()]);
        let id = slot(&registry, "pushes");
        let kept =
            |node: &str, key: &str| (read(&registry.tables).said.value(id.0, node, key)).cloned();
        registry.said_field(id, "", "pushes", json!(1));
        registry.said_field(id, "desk/d1", "pushes_n", json!(2));
        // Undeclared, on the wrong node, or of a Desk the list lacks: dropped.
        registry.said_field(id, "", "pushes_x", json!(3));
        registry.said_field(id, "", "pushes_n", json!(3));
        registry.said_field(id, "desk/d2", "pushes_n", json!(3));
        assert_eq!(kept("", "pushes_x"), None);
        assert_eq!(kept("", "pushes_n"), None);
        assert_eq!(kept("desk/d2", "pushes_n"), None);
        registry.said_search(id, "d1", vec!["gamma flip".into()], Some("flip".into()));
        registry.said_search(id, "d2", vec!["unheld".into()], None);
        assert!(registry.said_busy(id, vec!["backfill SPY".into()]));
        assert_eq!(registry.fields(""), [("pushes", json!(1))]);
        assert_eq!(registry.fields("desk/d1"), [("pushes_n", json!(2))]);
        assert_eq!(registry.fields("desk/d2"), []);
        assert_eq!(
            registry.searched("d1"),
            (
                vec!["gamma flip".into()],
                vec![("pushes".into(), "flip".into())]
            )
        );
        assert_eq!(registry.searched("d2"), (vec![], vec![]));
        assert_eq!(registry.busy(), ["pushes: backfill SPY"]);
        assert!(registry.said_cleared(id), "its busy items went");
        assert!(!registry.said_cleared(id), "none left");
        assert_eq!(registry.fields(""), []);
        assert_eq!(registry.fields("desk/d1"), []);
        assert_eq!(registry.searched("d1"), (vec![], vec![]));
        assert!(registry.busy().is_empty());
        // A deleted Desk's fields and search go with it; the root's stay.
        registry.said_field(id, "", "pushes", json!(1));
        registry.said_field(id, "desk/d1", "pushes_n", json!(2));
        registry.said_search(id, "d1", vec!["gamma".into()], None);
        let _ = registry.desk(&DeskMove::Deleted("d1".into()));
        let _ = registry.desk(&DeskMove::Made("d1".into()));
        assert_eq!(registry.fields(""), [("pushes", json!(1))]);
        assert_eq!(registry.fields("desk/d1"), []);
        assert_eq!(registry.searched("d1"), (vec![], vec![]));
        // A null removes the key.
        registry.said_field(id, "", "pushes", json!(null));
        assert_eq!(registry.fields(""), []);
    }

    /// A compiled-in plugin `levels` pulling `desk/{desk}/levels/at`: the
    /// Desk, the query's `n` and the count of pulls so far.
    pub(crate) struct Levels(pub(crate) Arc<AtomicUsize>);
    impl Plugin for Levels {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"levels\"\nname = \"Levels\"\nversion = \"0.1.0\"\n\n[[kernel.nodes]]\npath = \"desk/{desk}/levels/at\"\ndescription = \"levels\"\n",
            )
        }
        fn build(&self, b: &mut Build) {
            let pulls = self.0.clone();
            b.pull(
                "desk/{desk}/levels/at",
                Arc::new(move |ctx: NodeCtx| {
                    let pull = pulls.fetch_add(1, Ordering::SeqCst) + 1;
                    Box::pin(async move {
                        Ok(json!({"desk": ctx.desk(), "n": ctx.query.get("n"), "pull": pull}))
                    })
                }),
            );
        }
    }

    /// A registry seating [`Levels`] and [`Pushes`] over the Desks `d1` and
    /// `d2`, and the count of `levels`' pulls.
    fn pulling() -> (Registry, Arc<AtomicUsize>) {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, None);
        let pulls = Arc::new(AtomicUsize::new(0));
        registry.add(Arc::new(Levels(pulls.clone())), &wake, None);
        registry.add(Arc::new(Pushes), &wake, None);
        registry.seed(["d1".to_string(), "d2".to_string()]);
        (registry, pulls)
    }

    /// The count a read of `path` served, a pull awaited.
    pub(crate) fn pulled(registry: &Registry, path: &str) -> Value {
        let read = match registry.read(path).expect("a node") {
            NodeRead::Ready(read) => read,
            NodeRead::Pulled(pull) => block_on(pull),
        };
        read.expect("a value")["pull"].clone()
    }

    fn block_on<T>(work: impl Future<Output = T>) -> T {
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        runtime.expect("a runtime").block_on(work)
    }

    #[test]
    fn changed_clears_the_cached_read_under_its_path() {
        let (registry, _) = pulling();
        let (levels, pushes) = (slot(&registry, "levels"), slot(&registry, "pushes"));
        let pull = |desk: &str| pulled(&registry, &format!("desk/{desk}/levels/at"));
        assert_eq!(
            [pull("d1"), pull("d1"), pull("d2")],
            [1, 1, 2].map(|n| json!(n))
        );
        registry.changed(pushes, "desk/d1");
        registry.changed(levels, "desk/d1/levels/at/below");
        registry.changed(levels, "desk/d");
        assert_eq!(
            pull("d1"),
            json!(1),
            "another plugin's, below it, or no segment of it"
        );
        registry.changed(levels, "desk/d1");
        assert_eq!([pull("d1"), pull("d2")], [json!(3), json!(2)]);
        registry.changed(levels, "desk/d1/levels/at");
        assert_eq!(pull("d1"), json!(4));
        // `Cleared` drops every read.
        registry.said_cleared(levels);
        assert_eq!([pull("d1"), pull("d2")], [json!(5), json!(6)]);
    }

    /// A pull begun before a `changed` is kept unless that `changed`, or one
    /// of the last [`PULLED`] drops, covers its path.
    #[test]
    fn a_pull_begun_before_a_changed_off_its_path_is_kept() {
        let (registry, _) = pulling();
        let levels = slot(&registry, "levels");
        let pull = || pulled(&registry, "desk/d1/levels/at");
        let begun = || match registry.read("desk/d1/levels/at") {
            Some(NodeRead::Pulled(pull)) => pull,
            _ => panic!("a pull"),
        };
        let early = begun();
        registry.changed(levels, "desk/d2");
        registry.changed(levels, "desk/d1/levels/at/below");
        assert_eq!(block_on(early).expect("a value")["pull"], json!(1));
        assert_eq!(pull(), json!(1), "kept: no `changed` covers it");
        registry.changed(levels, "desk/d1");
        let early = begun();
        registry.changed(levels, "desk/d1");
        registry.changed(levels, "desk/d2");
        assert_eq!(block_on(early).expect("a value")["pull"], json!(2));
        assert_eq!(pull(), json!(3), "dropped: a `changed` covered it");
        registry.changed(levels, "desk/d1");
        let early = begun();
        for _ in 0..=PULLED {
            registry.changed(levels, "desk/d2");
        }
        assert_eq!(block_on(early).expect("a value")["pull"], json!(4));
        assert_eq!(pull(), json!(5), "dropped: more drops than are kept");
    }

    #[test]
    fn the_cache_drops_its_oldest_past_64() {
        let (registry, pulls) = pulling();
        let pull = |n: usize| pulled(&registry, &format!("desk/d1/levels/at?n={n}"));
        let firsts: Vec<Value> = (0..65).map(pull).collect();
        assert_eq!(firsts, (1..=65).map(|n| json!(n)).collect::<Vec<_>>());
        assert_eq!([pull(64), pull(1)], [json!(65), json!(2)], "kept");
        assert_eq!(pull(0), json!(66), "the oldest, dropped");
        assert_eq!(pull(1), json!(67), "dropped by the read of 0");
        assert_eq!(pulls.load(Ordering::SeqCst), 67);
    }

    #[test]
    fn a_written_plugins_busy_and_search_are_dropped() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        registry.seed(["d1".to_string()]);
        (registry.seat(of(&levels("mine")), None, None, written_at_two())).expect("seated");
        let installed = Origin {
            source: PluginSource::Installed,
            ..Origin::default()
        };
        (registry.seat(of(&levels("bought")), None, None, installed)).expect("seated");
        for id in ["mine", "bought"] {
            let slot = slot(&registry, id);
            assert_eq!(
                registry.said_busy(slot, vec![format!("{id} runs")]),
                id == "bought"
            );
            registry.said_search(slot, "d1", vec![format!("{id} words")], Some(id.into()));
        }
        assert_eq!(registry.busy(), ["bought: bought runs"]);
        assert_eq!(
            registry.searched("d1"),
            (
                vec!["bought words".into()],
                vec![("bought".into(), "bought".into())]
            )
        );
    }

    #[test]
    fn a_written_plugins_product_names_its_seated_version_and_hosts() {
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake, None);
        (registry.seat(of(&levels("mine")), None, None, written_at_two())).expect("seated");
        let installed = Origin {
            source: PluginSource::Installed,
            ..Origin::default()
        };
        (registry.seat(of(&levels("bought")), None, None, installed)).expect("seated");
        assert_eq!(
            registry.written("mine.levels"),
            Some((
                "mine@2".into(),
                vec!["a.example.com".into(), "b.example.com".into()],
                vec!["b.example.com".into()]
            ))
        );
        for product in ["mine.other", "bought.levels", "none.levels", "bars", "mine"] {
            assert_eq!(registry.written(product), None, "{product}");
        }
    }
}
