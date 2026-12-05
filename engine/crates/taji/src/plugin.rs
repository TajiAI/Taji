//! The plugin registry: every plugin's contributions, built at boot, changed
//! after it only by [`Registry::seat`] and [`Registry::unseat`], and read per
//! request, so the wire, the tree, `GET /read/plugins`, the bridge's
//! derived tools and the skill's laid fragments all read one table. A plugin
//! is a crate on the one seam, `taji_plugin`; a binary composes it,
//! `Kernel::new().add(Mine::default).run()`. The kernel never names a plugin.
//!
//! Entitlement is one check: a verb of a plugin whose `enabled()` is
//! `Err(reason)` answers `403 plugin_disabled {reason}`; its nodes still read.
//!
//! A process plugin (`taji_host`, tier 2) is one more row: `TAJI_PLUGINS`
//! names a directory of them, each admitted through the same checks as a
//! compiled-in plugin, plus its own ([`Registry::admit`]), or listed refused
//! with the sentence ([`Registry::refuse`]); never a boot error. One that
//! signs in links through the provider-named link sites by [`signs_in`].
//! Those shipped with this build ([`bundled_dir`]) boot after them
//! ([`Registry::bundle`]). One installed from the registry (`crate::install`) is seated.

use crate::wire::Code;
use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::JoinHandle;

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, ProviderId};
use taji_host::proxy::reaches;
use taji_plugin::{
    Answers, Build, Call, Cx, Manifest, MarkDecl, NodeCtx, Plugin, Post, Refusal, Scope, Shape,
    SignInDecl, SignInKind, VerbDecl,
};
use taji_trading::Env;
use taji_trading::fold::Fold;
use taji_trading::hub::Vendors;

use crate::data::{UserEvent, Wake};
use crate::wire::routes::{CORE, Gate, overlap};
use crate::wire::{Reply, Spawn, awaited};

pub mod listing;
pub mod readiness;
pub mod shader;
pub use listing::{
    Origin, Plugin as Listed, PluginKind, PluginLayer, PluginMark, PluginPane, PluginProduct,
    PluginSource, PluginUi, PluginVerb, Plugins,
};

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
        })
        .collect()
}

/// `panes`, `m`'s `[[ui.panes]]` as listed, each with its readiness against `world`.
pub(crate) fn panes_of(
    m: &Manifest,
    panes: Vec<PluginPane>,
    world: &readiness::World,
) -> Vec<PluginPane> {
    let decls = m.ui.iter().flat_map(|ui| &ui.panes);
    (panes.into_iter())
        .map(|pane| PluginPane {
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
    /// Its package directory, kept for a manifest with `[ui]`: what
    /// `GET /plugin/<id>/…` serves ([`Registry::ui`]).
    code: Option<PathBuf>,
    /// The bytes of its manifest's `mark` file: `GET /plugin/<id>/mark`.
    mark: Option<Cow<'static, [u8]>>,
}

type Read = Arc<dyn Fn(&NodeCtx) -> Option<Result<Value, Refusal>> + Send + Sync>;
type Line = Arc<dyn Fn(&NodeCtx) -> Option<String> + Send + Sync>;
type ReadKeys = Arc<dyn Fn(&NodeCtx) -> Option<serde_json::Map<String, Value>> + Send + Sync>;

struct Verb {
    plugin: usize,
    decl: VerbDecl,
    handler: Arc<dyn taji_plugin::Verb>,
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
    /// Every process plugin's process by its plugin's id, stopped at quit.
    processes: BTreeMap<String, taji_host::Process>,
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

/// Every plugin's contributions, built at boot and changed after it only by
/// [`Registry::seat`] and [`Registry::unseat`]; read per request.
pub struct Registry {
    tables: RwLock<Tables>,
    /// The sources' Python workers, stopped at quit.
    python: Option<Arc<crate::python::Workers>>,
    /// Held verbs dispatched whose [`UserEvent::HeldAnswered`] the loop has
    /// not served: one runs at a time.
    running: AtomicUsize,
    /// The loop's, which each held verb's [`Answered`] and every run-time
    /// [`UserEvent::PluginsMoved`] posts to.
    wake: Option<Wake>,
    /// The built-in sources and arms and every plugin's: what each hub the
    /// kernel boots holds.
    vendors: Vendors,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            tables: RwLock::default(),
            python: None,
            running: AtomicUsize::new(0),
            wake: None,
            vendors: Vendors::builtin(),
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
    "version",
    "update",
    "busy",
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

/// `route`'s segments against `path`'s: `{name}` binds one segment.
#[must_use]
pub fn bind(route: &str, path: &str) -> Option<HashMap<String, String>> {
    let (route, path): (Vec<&str>, Vec<&str>) =
        (route.split('/').collect(), path.split('/').collect());
    if route.len() != path.len() {
        return None;
    }
    let mut bindings = HashMap::new();
    for (want, got) in route.iter().zip(&path) {
        match want.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(name) if !got.is_empty() => {
                bindings.insert(name.to_string(), (*got).to_string());
            }
            Some(_) => return None,
            None if want == got => {}
            None => return None,
        }
    }
    Some(bindings)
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

/// A shape's fold and the columns declaring `fold = "sum"`.
type Folded = (Fold, Arc<[String]>);

/// Each seated plugin's products with a `shape` (`<id>.<name>`), stored or not, by how a
/// folded read folds them.
static FOLDS: RwLock<BTreeMap<String, Folded>> = RwLock::new(BTreeMap::new());

/// How a folded read folds `product`'s rows, and the columns it sums: a seated plugin's product
/// with a `shape`, else `None`.
pub(crate) fn fold_of(product: &str) -> Option<Folded> {
    let held = FOLDS.read().unwrap_or_else(PoisonError::into_inner);
    held.get(product).cloned()
}

/// Plugin `id`'s products' words and folds, `manifest`'s (`None`, none).
pub(crate) fn set_product_words(id: &str, manifest: Option<&Manifest>) {
    let mut held = PRODUCT_WORDS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let mut folds = FOLDS.write().unwrap_or_else(PoisonError::into_inner);
    let of_id = |product: &str| product.split_once('.').is_some_and(|(of, _)| of == id);
    held.retain(|product, _| !of_id(product));
    folds.retain(|product, _| !of_id(product));
    for p in manifest.iter().flat_map(|m| &m.products) {
        let product = format!("{id}.{}", p.name);
        if let Some(shape) = p.shape {
            let sum = (p.columns.iter())
                .filter(|c| c.fold == Some(taji_plugin::ColumnFold::Sum))
                .map(|c| c.name.clone())
                .collect();
            folds.insert(product.clone(), (fold_by(shape), sum));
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
    (FOLDS.write().unwrap_or_else(PoisonError::into_inner)).insert(product.into(), (fold, sum));
}

#[cfg(test)]
pub(crate) fn declare_product_words(product: &str, words: Vec<taji_plugin::Word>) {
    (PRODUCT_WORDS
        .write()
        .unwrap_or_else(PoisonError::into_inner))
    .insert(product.into(), words);
}

/// Whether `id` is a provider's the build names, or `synthetic`: no process
/// source takes it.
fn first_party_provider(id: &str) -> bool {
    taji_trading::hub::ties::build().names(id) || id == ProviderId::SYNTHETIC.wire()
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
/// ([`DataProduct::ALL`]) or a plugin's `<id>.<name>`, so no grant reaches an
/// account read such as `positions`.
pub(crate) fn granted(m: &Manifest) -> Result<(), String> {
    let product = |read: &str| {
        DataProduct::ALL.iter().any(|p| p.wire() == read)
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

/// What a process plugin's manifest must hold beyond a compiled-in one's.
pub(crate) fn process_admits(m: &Manifest) -> Result<(), String> {
    taken_source(m)?;
    granted(m)?;
    m.runs_on(taji_plugin::API)?;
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
    let desk = m
        .verbs
        .iter()
        .map(|v| &v.route)
        .find(|path| path.contains("{desk}"));
    // A node reads the one value its process last set, whatever it is bound to.
    let bound = m
        .nodes
        .iter()
        .map(|n| &n.path)
        .find(|path| path.contains('{'));
    let native = (m.indicators.iter()).find(|i| i.source.is_none());
    let unsupported = if let Some(i) = native {
        Some(format!(
            "the native indicator `{}`: a process plugin's [[kernel.indicators]] row ships a script as `source`",
            i.name
        ))
    } else if !m.fields.is_empty() {
        Some("[[kernel.fields]]".to_string())
    } else if !m.skill.is_empty() && m.skill != ["SKILL.md"] {
        Some("a `skill` other than [\"SKILL.md\"]".to_string())
    } else if let Some(path) = desk {
        Some(format!("the desk route `{path}`"))
    } else {
        bound.map(|path| format!("the bound node `{path}`"))
    };
    match unsupported {
        Some(what) => Err(format!("unsupported in a process plugin: {what}")),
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

    /// `register`'s checks of `manifest` against every plugin but the one
    /// `seat` put under its id, which a `seated` one replaces: that one's
    /// index.
    fn admits(&self, manifest: &Manifest, seated: bool) -> Result<Option<usize>, String> {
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
            Some(_) => return Err(format!("plugin {}: added twice", manifest.id)),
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
        self.processes.remove(&gone.manifest.id)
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
fn mark_row(m: &Manifest) -> Option<PluginMark> {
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
    m.runs_on(taji_plugin::API)?;
    layers(m, ui, code)?;
    if ui.panes.is_empty() && ui.items.is_empty() {
        return Ok(None);
    }
    if let Some(file) = std::iter::once("ui/index.js")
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
                readiness: Vec::new(),
            })
            .collect(),
        items: ui.items.clone(),
        reads: m.ui_reads(),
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
    /// At boot: the native door its `build` is handed and the vendors its
    /// sources and arms join.
    Boot(Option<&'a Arc<crate::native::Native>>, &'a mut Vendors),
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
    let ui = framed(&manifest, code)?;
    let code = manifest.ui.as_ref().and(code).map(Path::to_path_buf);
    let (native, boot_vendors, seat_vendors, process) = match entry {
        Entry::Boot(native, vendors) => (native, Some(vendors), None, None),
        Entry::Seat(process, vendors) => (None, None, Some(vendors), process),
    };
    let seated = boot_vendors.is_none();
    let weigh = |t: &Tables| t.admits(&manifest, seated);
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
    let mut build = match native {
        Some(native) => Build::with_native(post.clone(), native.clone()),
        None => Build::new(post.clone()),
    };
    plugin.build(&mut build);
    build.agrees(&manifest)?;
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
    let scripts = (scripts.into_iter())
        .map(|script| compiled(&manifest.id, script))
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
    for (path, read) in nodes {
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
            read: Read::from(read),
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
    });
    Ok(gone)
}

/// `script` compiled on the lane, which starts at the first one, as the
/// catalog holds it.
fn compiled(
    id: &str,
    script: taji_plugin::Script,
) -> Result<taji_indicators_host::customs::Version, String> {
    let compiled = taji_script::Lane::shared()
        .compile(&format!("{}.ts", script.name), &script.source)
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
        test: script.test.map(Into::into),
        manifest: compiled.manifest,
    })
}

impl Registry {
    /// An empty registry posting to `wake`, which [`Self::seat`] needs.
    #[must_use]
    pub fn new(wake: &Wake) -> Self {
        Self {
            wake: Some(wake.clone()),
            ..Self::default()
        }
    }

    /// Adds `plugin`, parsing its manifest once, and runs its `build`; a claim
    /// already taken, or one the core serves, and a handler that disagrees
    /// with the manifest, are boot errors (a panic naming it), since a route
    /// two plugins hold would answer for one of them by luck. `native` is
    /// the door its `build` is handed ([`taji_plugin::Build::native`]):
    /// a compiled-in plugin's, withheld (`None`) from any other.
    pub fn add(
        &mut self,
        plugin: Arc<dyn Plugin>,
        wake: &Wake,
        native: Option<&Arc<crate::native::Native>>,
    ) {
        let manifest = plugin.manifest();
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
        let entry = Entry::Boot(native, &mut self.vendors);
        register(&self.tables, plugin, manifest, wake, row, code, entry).map(drop)
    }

    /// Puts `plugin` in place of the plugin `seat` put under its id, if one
    /// is there. Every check `admit` runs is made against the registry
    /// without the plugin it replaces; then, under one write lock, the old
    /// plugin's rows, sources and process leave and the new one's enter.
    /// `Err` leaves the registry and vendors as they were. Refused: an id
    /// `add`, `admit` or `host` put there ("plugin <id>: added twice"), and a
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
        let entry = Entry::Seat(process, &self.vendors);
        let gone = register(&self.tables, plugin, manifest, wake, row, code, entry)?;
        self.moved();
        Ok(gone)
    }

    /// Every check [`Self::seat`] makes of `m` before its `build`, against
    /// the registry without the plugin `seat` put under `m.id`: a process
    /// plugin's own rules, its `taji` range among them, core overlap, claims,
    /// forms, an id `add`, `admit` or `host` holds.
    ///
    /// # Errors
    /// The sentence of the rule it breaks.
    pub fn weigh(&self, m: &Manifest) -> Result<(), String> {
        if m.process.is_some() {
            process_admits(m)?;
        }
        read(&self.tables).admits(m, true).map(drop)
    }

    /// Removes the plugin `seat` put under `id`, whole; its sources and
    /// process, if it had them. `None`, changing nothing, for any other id.
    pub fn unseat(&self, id: &str) -> Option<taji_host::Process> {
        let process = {
            let mut t = write(&self.tables);
            let (i, p) = t.added().find(|(_, p)| p.seated && p.manifest.id == id)?;
            let out: Vec<String> = p.manifest.sources.iter().map(|s| s.id.clone()).collect();
            let had_sign_in = p.manifest.sign_in.is_some();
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
            t.vacate(i)
        };
        self.moved();
        process
    }

    /// The loop lays the skill again and frames `plugins` and `link`: after
    /// every seat and unseat, and every installed record that moved.
    pub(crate) fn moved(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.send_event(UserEvent::PluginsMoved);
        }
    }

    /// A plugin of `source` listed `enabled: false` with `reason`,
    /// registering nothing.
    pub fn refuse(&mut self, manifest: Manifest, reason: String, source: PluginSource) {
        let tables = self
            .tables
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        tables.refused.push((manifest, reason, source));
    }

    /// Each hub's sources' Python workers made by `workers`, stopped at quit.
    pub fn workers(&mut self, workers: Arc<crate::python::Workers>) {
        let made = workers.clone();
        self.vendors
            .workers(Arc::new(move |id: &str, ask| made.worker(id, ask)));
        self.python = Some(workers);
    }

    /// `TAJI_PLUGINS`: admits each process plugin in `dir` with its
    /// `sandbox` row key, or refuses its row; `gate` runs only when `dir`
    /// holds one; a Python row runs on `python`; `asks` answers their asks.
    pub fn host(
        &mut self,
        dir: &Path,
        state_dir: &Path,
        python: &Result<taji_host::Runtime, String>,
        wake: &Wake,
        gate: impl FnOnce() -> taji_host::Gate,
        asks: taji_host::Asks,
    ) {
        for found in taji_host::discover(dir, state_dir, python, gate, asks) {
            let (manifest, why) = match found {
                Ok(hosted) => {
                    let manifest = hosted.manifest();
                    match self.admit_hosted(hosted, wake, PluginSource::Dev) {
                        Ok(()) => continue,
                        Err(why) => (manifest, why),
                    }
                }
                // A taken provider id is named before what building the source found wrong with it.
                Err((Some(manifest), why)) => {
                    let why = taken_source(&manifest).err().unwrap_or(why);
                    (*manifest, why)
                }
                Err((None, why)) => {
                    log::warn!("plugins: {why}");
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
    /// call; one without, a manifest-only plugin. An id [`Self::host`] holds
    /// is skipped, so a `TAJI_PLUGINS` copy wins.
    pub fn bundle(
        &mut self,
        dir: &Path,
        state_dir: &Path,
        python: &Result<taji_host::Runtime, String>,
        wake: &Wake,
        gate: impl Fn() -> taji_host::Gate,
        asks: taji_host::Asks,
    ) {
        let mut dirs: Vec<PathBuf> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
            .map(|entry| entry.path())
            .filter(|path| path.join("taji-plugin.toml").is_file())
            .collect();
        dirs.sort();
        for code in &dirs {
            let path = code.join("taji-plugin.toml");
            let m = match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| Manifest::try_parse(&text))
            {
                Ok(m) => m,
                Err(e) => {
                    log::warn!("plugins: {}: {e}", path.display());
                    continue;
                }
            };
            if self.boots(&m.id) {
                log::info!(
                    "plugin {}: bundled copy skipped: TAJI_PLUGINS holds it",
                    m.id
                );
                continue;
            }
            let (manifest, why) = if m.process.is_some() {
                match taji_host::load(code, state_dir, python, &asks, true, &gate) {
                    Ok(hosted) => match self.admit_hosted(hosted, wake, PluginSource::Build) {
                        Ok(()) => continue,
                        Err(why) => (m, why),
                    },
                    Err((manifest, why)) => (manifest.map_or(m, |m| *m), why),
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
        let forgets = id.clone();
        // The hub's table: a refused refresh forgets the login there.
        hosted.forget_with(move || {
            crate::entitlements::vault::egress().forget(&forgets, &forgets);
        });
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
        Ok(())
    }

    /// Stops every process plugin's process and every worker: the loop's quit.
    pub async fn stop(&self) {
        let processes: Vec<taji_host::Process> =
            read(&self.tables).processes.values().cloned().collect();
        for process in &processes {
            process.stop().await;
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

    /// Whether `id` is a plugin's that `add`, `admit` or `host` put here,
    /// listed or refused: one no seat replaces.
    #[must_use]
    pub fn boots(&self, id: &str) -> bool {
        let t = read(&self.tables);
        t.added().any(|(_, p)| !p.seated && p.manifest.id == id)
            || t.refused.iter().any(|(m, _, _)| m.id == id)
    }

    /// `true` once anything was added, seated or refused.
    #[must_use]
    pub fn any(&self) -> bool {
        let t = read(&self.tables);
        !t.plugins.is_empty() || !t.refused.is_empty()
    }

    /// `POST /verb/<target>`: the verb whose route binds `target`, refused
    /// `403 plugin_disabled {reason}` while its plugin's `enabled()` says so
    /// and `400 bad_args` for a body that is not an object, else run on
    /// `spawn` and answered once it has; `None` for a target no plugin holds.
    #[must_use]
    pub fn dispatch(&self, target: &str, body: &[u8], spawn: &Spawn<'_>) -> Option<Reply> {
        let (plugin, handler, cx, id, bindings, status, held) = {
            let t = read(&self.tables);
            let (verb, bindings) =
                (t.verbs.iter()).find_map(|v| bind(&v.decl.route, target).map(|b| (v, b)))?;
            let added = t.plugins.get(verb.plugin)?.as_ref()?;
            let status = match verb.decl.answers {
                Answers::Direct => 200,
                Answers::Changes => 202,
            };
            (
                added.plugin.clone(),
                verb.handler.clone(),
                added.cx.clone(),
                added.manifest.id.clone(),
                bindings,
                status,
                verb.decl.held,
            )
        };
        if let Err(reason) = plugin.enabled() {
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
            match handler.call(Call { bindings, args }, &cx).await {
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
            format_args!(
                "`{route}` answers {}, not {scope}",
                crate::wire::routes::who(scopes)
            ),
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
    /// `enabled()` says. A node's refusal is the reply a verb's would be.
    #[must_use]
    pub fn read(&self, path: &str) -> Option<Result<Value, Reply>> {
        let (read, ctx, id) = {
            let t = read(&self.tables);
            let (n, ctx) = t.node(path)?;
            let added = t.plugins.get(n.plugin)?.as_ref()?;
            (n.read.clone(), ctx, added.manifest.id.clone())
        };
        Some(read(&ctx)?.map_err(|r| refused(r, &id)))
    }

    /// `GET /describe/<path>` for a node a plugin holds: its line read now,
    /// else its manifest `description`.
    #[must_use]
    pub fn describe(&self, path: &str) -> Option<String> {
        let (line, describe, ctx) = {
            let t = read(&self.tables);
            let (n, ctx) = t.node(path)?;
            (n.line.clone(), n.describe.clone(), ctx)
        };
        match line {
            Some(line) => line(&ctx),
            None => Some(describe),
        }
    }

    /// The keys plugins add inside the core node at `path` (`""` the root).
    #[must_use]
    pub fn fields(&self, path: &str) -> Vec<(&'static str, Value)> {
        let reads: Vec<(ReadKeys, Vec<&'static str>, HashMap<String, String>)> =
            (read(&self.tables).fields.iter())
                .filter_map(|f| Some((f.read.clone(), f.keys.clone(), bind(&f.node, path)?)))
                .collect();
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
            .collect()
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

    /// Every plugin's `(id, about)` where its manifest declares one, in slot order.
    #[must_use]
    pub fn abouts(&self) -> Vec<(String, String)> {
        (read(&self.tables).added())
            .filter_map(|(_, p)| Some((p.manifest.id.clone(), p.manifest.about.clone()?)))
            .collect()
    }

    /// Every plugin's manifest whose `enabled()` is `Ok` now, in slot order.
    #[must_use]
    pub fn enabled_manifests(&self) -> Vec<Manifest> {
        let added: Vec<(Arc<dyn Plugin>, Manifest)> = (read(&self.tables).added())
            .map(|(_, p)| (p.plugin.clone(), p.manifest.clone()))
            .collect();
        (added.into_iter())
            .filter(|(plugin, _)| plugin.enabled().is_ok())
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
            let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
            (p.plugin.clone(), p.code.clone()?, p.manifest.clone())
        };
        plugin.enabled().ok()?;
        Some((code, manifest))
    }

    /// `id`'s declared mark: its file's bytes, and the decl. Any seated
    /// plugin's, enabled or not.
    #[must_use]
    pub fn mark(&self, id: &str) -> Option<(Cow<'static, [u8]>, MarkDecl)> {
        let t = read(&self.tables);
        let (_, p) = t.added().find(|(_, p)| p.manifest.id == id)?;
        Some((p.mark.clone()?, p.manifest.mark.clone()?))
    }

    /// Whether `kind`, `<plugin id>.<word>`, is a `[[ui.panes]]` row of the
    /// seated plugin `<plugin id>` while its `enabled()` is `Ok`, installed
    /// or compiled in.
    #[must_use]
    pub fn pane_kind(&self, kind: &str) -> bool {
        let Some((id, _)) = kind.split_once('.') else {
            return false;
        };
        let plugin = {
            let t = read(&self.tables);
            let Some((_, p)) = t.added().find(|(_, p)| p.manifest.id == id) else {
                return false;
            };
            let declared = (p.manifest.ui.iter()).any(|ui| ui.panes.iter().any(|p| p.kind == kind));
            if !declared {
                return false;
            }
            p.plugin.clone()
        };
        plugin.enabled().is_ok()
    }

    /// `GET /read/plugins`: one row per plugin, `enabled` read now, its
    /// layers' and panes' readiness judged against `world`, then one per
    /// refused plugin.
    #[must_use]
    pub fn rows(&self, world: &readiness::World) -> Vec<Listed> {
        let t = read(&self.tables);
        let added: Vec<(Arc<dyn Plugin>, Listed)> = (t.added())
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
                    source: p.row.source,
                    publisher: p.row.publisher.clone(),
                    sandbox: p.row.sandbox.clone(),
                    enabled: false,
                    reason: None,
                    claims: m.claims.clone(),
                    verbs: (t.verbs.iter())
                        .filter(|v| v.plugin == i)
                        .map(|v| PluginVerb::from(&v.decl))
                        .collect(),
                    nodes: (t.nodes.iter())
                        .filter(|n| n.plugin == i)
                        .map(|n| n.path.clone())
                        .collect(),
                    skill: m.skill.clone(),
                    indicators: m.indicators.iter().map(|i| i.name.clone()).collect(),
                    products: products(m),
                    layers: layers_of(m, world),
                    ui: p.ui.clone().map(|ui| PluginUi {
                        panes: panes_of(m, ui.panes, world),
                        ..ui
                    }),
                };
                (p.plugin.clone(), row)
            })
            .collect();
        let refused: Vec<Listed> = (t.refused.iter())
            .map(|(m, reason, source)| Listed {
                id: m.id.clone(),
                name: m.name.clone(),
                version: m.version.clone(),
                free: m.free,
                terms: m.terms.clone(),
                kind: PluginKind::Data,
                mark: None,
                source: *source,
                publisher: None,
                sandbox: None,
                enabled: false,
                reason: Some(reason.clone()),
                claims: m.claims.clone(),
                verbs: Vec::new(),
                nodes: Vec::new(),
                skill: Vec::new(),
                indicators: Vec::new(),
                products: Vec::new(),
                layers: Vec::new(),
                ui: None,
            })
            .collect();
        drop(t);
        let added = added.into_iter().map(|(plugin, mut row)| {
            match plugin.enabled() {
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
            let plugins: Vec<Arc<dyn Plugin>> = t.added().map(|(_, p)| p.plugin.clone()).collect();
            (plugins, t.refused.len(), t.verbs.len())
        };
        let on = plugins.iter().filter(|p| p.enabled().is_ok()).count();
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

    use taji_plugin::{Emit, async_trait};

    use super::*;

    /// `registry`'s `GET /read/plugins` rows as the wire prints them.
    pub(crate) fn rows_of(registry: &Registry) -> Value {
        crate::wire::to_wire(registry.rows(&readiness::World::now(registry)))
    }

    /// What a node read serves; a node that refuses panics.
    fn value(registry: &Registry, path: &str) -> Option<Value> {
        registry.read(path).map(|read| read.expect("a value"))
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
            Ok(json!({"node": "hello", "args": call.args}))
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
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let spawn = move |work| {
            handle.spawn(work);
        };
        registry.dispatch(target, body, &spawn).map(Reply::settled)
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
            scope("`quiet/hush` answers local or page, not agent")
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
taji = ">=0.1, <0.2"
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        let [Err((None, why))] = found.as_slice() else {
            panic!(
                "admitted or listed: {:?}",
                found.iter().map(Result::is_ok).collect::<Vec<_>>()
            )
        };
        assert!(why.ends_with(SHADOW_REFUSED), "{why}");
        let mut registry = Registry::default();
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        assert_eq!(registry.line(), "0 plugins, 0 enabled, 0 verbs");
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
taji = ">=0.1, <0.2"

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
        let fields = "\n[[kernel.fields]]\nnode = \"\"\nkey = \"echo_fields\"\n";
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
                    .replace(">=0.1, <0.2", ">=0.2")
                    .replace("echo/", "echo_range/")
                    .replace("echo_say", "echo_range_say")
                    .replace("path = \"echo\"", "path = \"echo_range\""),
            ),
            (
                "echo_fields",
                format!(
                    "{}{fields}",
                    echo.replace("id = \"echo\"", "id = \"echo_fields\"")
                        .replace("echo/", "echo_fields/")
                        .replace("echo_say", "echo_fields_say")
                        .replace("path = \"echo\"", "path = \"echo_fields\"")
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
                    "echo_fields".into(),
                    false,
                    json!("unsupported in a process plugin: [[kernel.fields]]")
                ),
                (
                    "echo_range".into(),
                    false,
                    json!("its taji-plugin.toml asks for taji `>=0.2`; this kernel speaks 0.1.0")
                ),
            ]
        );
        assert_eq!(rows[0]["sandbox"], "unsandboxed (dev)");
        assert_eq!(rows[0]["verbs"][0]["name"], "echo_say");
        assert_eq!(
            (rows[1]["verbs"].clone(), rows[1].get("sandbox")),
            (json!([]), None)
        );
        assert_eq!(registry.line(), "4 plugins, 1 enabled, 1 verbs");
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
taji = ">=0.1, <0.2"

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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\n[process]\nrun = [\"bin\"]\n{extra}"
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
    /// the plugins read never meets it.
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        assert_eq!(said(&registry), []);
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
        let load = |installed| {
            taji_host::load(
                &dir,
                state.path(),
                &Err(String::new()),
                &crate::wire::ws::process_asks(Arc::default()),
                installed,
                || Ok(taji_host::Backend::Unsandboxed),
            )
            .map(drop)
            .map_err(|(_, why)| why)
        };
        assert_eq!(load(false), Ok(()));
        assert_eq!(
            load(true),
            Err("hosts under [sign_in] in taji-plugin.toml: \"127.0.0.1:5555\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches".into())
        );
    }

    #[test]
    fn a_process_node_with_a_binding_is_unsupported() {
        let manifest = Manifest::try_parse(
            r#"id = "bound"
name = "Bound"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["bin"]

[[kernel.nodes]]
path = "bound/{name}"
description = "one per name"
"#,
        )
        .unwrap();
        assert_eq!(
            process_admits(&manifest),
            Err("unsupported in a process plugin: the bound node `bound/{name}`".into())
        );
    }

    #[test]
    fn a_process_plugin_is_granted_only_data_products() {
        let granting = |read: &str| {
            Manifest::try_parse(&format!(
                r#"id = "granted"
name = "Granted"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["bin"]

[grants]
reads = ["{read}"]
"#
            ))
            .unwrap()
        };
        for read in ["bars", "tide.daily"] {
            assert_eq!(process_admits(&granting(read)), Ok(()), "{read}");
        }
        assert_eq!(
            process_admits(&granting("positions")),
            Err("grants: reads `positions` is no data product: a core product's word or a plugin's `<id>.<name>`".into())
        );
    }

    #[test]
    fn a_process_step_opens_https_only() {
        let opening = |to: &str| {
            Manifest::try_parse(&format!(
                r#"id = "opener"
name = "Opener"
version = "0.1.0"
taji = ">=0.1, <0.2"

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
        let manifest = Manifest::try_parse(
            r#"id = "synthetic"
name = "Synthetic"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["bin"]

[[sources]]
id = "synthetic"
reads = [{ class = "index", product = "quotes", span = "live", delay_s = 0 }]
"#,
        )
        .unwrap();
        assert_eq!(
            process_admits(&manifest),
            Err(
                "source synthetic: a process source may not take a first-party provider's id"
                    .into()
            )
        );
    }

    #[test]
    fn a_source_id_is_its_plugins() {
        let source = |id: &str| {
            Manifest::try_parse(&format!(
                r#"id = "owner"
name = "Owner"
version = "0.1.0"
taji = ">=0.1, <0.2"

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
            || Err(shut.into()),
            crate::wire::ws::process_asks(Arc::default()),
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
        assert_eq!(
            said,
            ["echo", "echo_clash", "echo_fields", "echo_range"].map(|id| (id, false, shut))
        );
        assert_eq!(registry.line(), "4 plugins, 0 enabled, 0 verbs");
        assert!(!state.path().join("plugins").exists(), "no child spawned");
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
                "trading/{account}/draft/place",
            ),
            ("ui", "ui/sheet", "ui/sheet"),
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
    }

    /// A process held off with `label` as its sentence, spawning nothing:
    /// `sandbox()` names it back.
    fn process(label: &str) -> taji_host::Process {
        let spec = taji_host::Spec {
            id: label.into(),
            argv: Vec::new(),
            code: std::path::PathBuf::new(),
            home: std::path::PathBuf::new(),
            call_timeout: std::time::Duration::from_secs(1),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
        };
        taji_host::Process::new(spec, &Err(label.into()))
    }

    /// Whether the loop was told the plugins moved, nothing else posted.
    fn moved(events: &std::sync::mpsc::Receiver<UserEvent>) -> bool {
        let posted: Vec<UserEvent> = events.try_iter().collect();
        match posted.as_slice() {
            [] => false,
            [UserEvent::PluginsMoved] => true,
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
        let mut registry = Registry::new(&wake);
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
        let mut registry = Registry::new(&wake);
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
        let mut registry = Registry::new(&wake);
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
        let mut registry = Registry::new(&wake);
        registry.add(Arc::new(Hello::default()), &wake, None);
        registry.host(
            plugins.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
        let mut registry = Registry::new(&wake);
        registry.add(Arc::new(::indicators::Indicators), &wake, None);
        assert_eq!(
            registry.admit(Arc::new(Sma), &wake, Default::default()),
            Err("plugin sma: indicator sma is registered twice".into())
        );
        assert_eq!(registry.indicators().defs().count(), 106);
    }

    /// `root/<id>`, a process plugin shipping the script indicator `row`
    /// (its `[[kernel.indicators]]` keys), and `files`.
    fn scripted(root: &Path, id: &str, row: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let toml = format!(
            "id = \"{id}\"\nname = \"Scripted\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n[process]\nrun = [\"bin\"]\n[[kernel.indicators]]\n{row}\n"
        );
        std::fs::write(dir.join("taji-plugin.toml"), toml).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        dir
    }

    const RSI: &str = include_str!("../../../../plugins/hello/indicators/hello_rsi.ts");

    /// `dir`'s process plugin, loaded idle as an install seats it.
    fn hosted(dir: &Path, state: &Path) -> Result<taji_host::Hosted, String> {
        taji_host::load(
            dir,
            state,
            &Err(String::new()),
            &crate::wire::ws::process_asks(Arc::default()),
            true,
            || Ok(taji_host::Backend::Unsandboxed),
        )
        .map_err(|(_, why)| why)
    }

    #[test]
    fn a_process_plugins_script_seats_into_the_catalog_and_leaves_with_it() {
        use crate::indicators::tests::{engine, ohlcv, seat_as};
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let row = "name = \"outside_rsi\"\nsource = \"rsi.ts\"";
        let dir = scripted(root.path(), "outside", row, &[("rsi.ts", RSI)]);
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake);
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
        scripted(boot.path(), "outside", row, &[("rsi.ts", RSI)]);
        let mut registry = Registry::new(&wake);
        registry.host(
            boot.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
        );
        assert_eq!(rows_of(&registry)[0]["indicators"], json!(["outside_rsi"]));
        assert!(registry.indicators().script("outside_rsi").is_some());
    }

    #[test]
    fn a_process_plugins_script_outside_its_folder_missing_native_or_broken_refuses_the_seat() {
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(root.path().join("x.ts"), RSI).unwrap();
        let dir = scripted(
            root.path(),
            "climbs",
            "name = \"x\"\nsource = \"../x.ts\"",
            &[],
        );
        assert_eq!(
            hosted(&dir, state.path()).map(drop),
            Err("[[kernel.indicators]] x `source` `../x.ts` is outside its directory".into())
        );
        let dir = scripted(root.path(), "gone", "name = \"x\"\nsource = \"x.ts\"", &[]);
        let why = hosted(&dir, state.path()).map(drop).unwrap_err();
        assert!(
            why.starts_with("[[kernel.indicators]] x `source` `x.ts`: "),
            "{why}"
        );

        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake);
        let dir = scripted(root.path(), "native", "name = \"sma\"", &[]);
        let plugin = hosted(&dir, state.path()).expect("nothing to read");
        assert_eq!(
            registry.seat(Arc::new(plugin), None, Some(&dir), Default::default()).map(drop),
            Err("unsupported in a process plugin: the native indicator `sma`: a process plugin's [[kernel.indicators]] row ships a script as `source`".into())
        );
        let row = "name = \"x\"\nsource = \"x.ts\"";
        let dir = scripted(root.path(), "broken", row, &[("x.ts", "export default {")]);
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

    /// One script indicator, `name`, enabled while `on` holds.
    struct Scripted {
        name: &'static str,
        on: Arc<std::sync::atomic::AtomicBool>,
    }
    impl Plugin for Scripted {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                "id = \"scripted\"\nname = \"Scripted\"\nversion = \"0.1.0\"\n[[kernel.indicators]]\nname = \"{}\"\nsource = \"x.ts\"\n",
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
                include_str!("../../../../plugins/hello/indicators/hello_rsi.ts"),
                None,
            );
        }
    }

    /// The built-ins and `plugin`, and the catalog they register.
    fn catalog(plugin: Arc<dyn Plugin>) -> taji_indicators_host::IndicatorHost {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake);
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
    fn a_script_registers_resolves_and_computes_the_built_ins_rsi() {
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
    fn a_disabled_plugins_binding_is_kept_and_faults_with_the_reason() {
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
    fn every_registered_script_passes_its_check() {
        let host = catalog(Arc::new(::hello::Hello::default()));
        assert!(!host.scripts().is_empty());
        for (version, owner) in host.scripts().iter() {
            let plugin = &owner.plugin;
            let answer = crate::wire::to_wire(crate::customs::check(
                &version.source,
                version.test.as_deref(),
            ));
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
        let registry = Registry::new(&wake);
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
        let registry = Registry::new(&wake);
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
        let registry = Arc::new(Registry::new(&wake));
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
taji = ">=0.1, <0.2"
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
            "panes": [{"kind": format!("{id}.levels"), "label": "Levels", "icon": format!("/plugin/{id}/ui/levels.svg"), "readiness": []}],
            "items": [],
            "reads": [],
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
        let registry = Registry::new(&wake);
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
            || Err(shut.into()),
            crate::wire::ws::process_asks(Arc::default()),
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
            || Err("no sandbox runs for a window-only plugin".into()),
            crate::wire::ws::process_asks(Arc::default()),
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
taji = ">=0.1, <0.2"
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
        let seated = Registry::new(&wake).seat(of(&manifest), None, Some(&dir), Default::default());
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
taji = ">=0.1, <0.2"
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
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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

    /// A compiled-in plugin's `[ui]` holds pane kinds alone (`kind`, `label`):
    /// `add`, `admit` and `seat` take it with no `ui` on its row, and its
    /// kinds are the plugin's while it is enabled. An `icon`, `reads` or an
    /// item is refused, at boot and seated.
    #[test]
    fn a_compiled_in_plugins_panes_are_its_kinds() {
        let manifest = |extra: &str| {
            format!(
                "id = \"built\"\nname = \"Built\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\
                 [[ui.panes]]\nkind = \"built.page\"\nlabel = \"Page\"\n{extra}"
            )
        };
        let plain = manifest("");
        let (wake, _) = crate::data::wake_lanes();

        let mut added = Registry::new(&wake);
        added.add(of(&plain), &wake, None);
        let mut admitted = Registry::new(&wake);
        admitted
            .admit(of(&plain), &wake, Default::default())
            .expect("admitted");
        let seated = Registry::new(&wake);
        seated
            .seat(of(&plain), None, None, Default::default())
            .expect("seated");
        for registry in [&added, &admitted, &seated] {
            assert_eq!(rows_of(registry)[0].get("ui"), None);
            assert!(registry.ui("built").is_none(), "no package to serve");
            assert!(registry.pane_kind("built.page"));
            for kind in ["built.other", "other.page", "built", "page", ""] {
                assert!(!registry.pane_kind(kind), "{kind}");
            }
        }

        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake);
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
            let mut registry = Registry::new(&wake);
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
        let solo = windowed("solo", "").replace(">=0.1, <0.2", ">=0.2");
        let code = package(dir.path(), "solo", &solo, &["ui/index.js", "ui/levels.svg"]);
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake);
        assert_eq!(
            registry
                .seat(of(&solo), None, Some(&code), Default::default())
                .map(|_| ()),
            Err("its taji-plugin.toml asks for taji `>=0.2`; this kernel speaks 0.1.0".into())
        );
        assert!(registry.ui("solo").is_none());
    }

    #[test]
    fn a_ui_seated_at_run_time_carries_its_row_key_and_leaves_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let solo = windowed("solo", "");
        let code = package(dir.path(), "solo", &solo, &["ui/index.js", "ui/levels.svg"]);
        let (wake, lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake);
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
        let registry = Registry::new(&wake);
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
        let now = jiff::Timestamp::now().as_second();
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

        let manifest = "id = \"toy-live-store\"\nname = \"L\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\n[process]\nrun = [\"bin\"]\n\n[[sources]]\nid = \"toy-live-store\"\nreads = [{ class = \"index\", product = \"toy-live-store.levels\", span = \"live\", delay_s = 0 }]\n\n[[products]]\nname = \"levels\"\ndescription = \"L.\"\nshape = \"values\"\nstore = true\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }]\n";
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = package(root.path(), "toy-live-store", manifest, &["bin"]);
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (wake, _) = crate::data::wake_lanes();
        let registry = Registry::new(&wake);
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
        let now = jiff::Timestamp::now().as_second();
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

    #[test]
    fn a_venue_arm_is_still_refused_by_seat() {
        let (wake, lanes) = crate::data::wake_lanes();
        let registry = Registry::new(&wake);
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
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\n[process]\nrun = [\"bin\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }}]\n"
        );
        if with_sign_in {
            toml.push_str("\n[sign_in]\nkind = \"key\"\nhosts = [\"api.toy.example\"]\n");
        }
        if broken_script {
            toml.push_str("\n[[kernel.indicators]]\nname = \"bad\"\nsource = \"bad.ts\"\n");
            std::fs::write(dir.join("bad.ts"), "export default {").unwrap();
        }
        std::fs::write(dir.join("taji-plugin.toml"), toml).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        dir
    }

    #[test]
    fn sign_in_follows_host_seat_and_unseat() {
        use taji_brokerage::ProviderId;
        use taji_plugin::SignInKind;

        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (wake, _) = crate::data::wake_lanes();

        let host_dir = tempfile::tempdir().unwrap();
        sign_in_pkg(host_dir.path(), "toy-l13-23", true, false);
        let mut registry = Registry::new(&wake);
        registry.host(
            host_dir.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            || Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default()),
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
        let seated = Registry::new(&wake);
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
                HashMap::new,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
            )["data"]
                .clone()
        };
        let (own, other) = (data(&seated), data(&Registry::new(&wake)));
        seated.unseat("toy-l13-26");
        seated.unseat("toy-l13-27");
        for id in ["toy-l13-26", "toy-l13-27"] {
            assert!(own.get(id).is_some(), "{id}: {own}");
            assert!(other.get(id).is_none(), "{id}: {other}");
        }
    }
}
